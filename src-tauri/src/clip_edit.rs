use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use crate::recorder;
use crate::state::Shared;

const NO_WINDOW: u32 = 0x0800_0000;
const MAX_ANIMATED_SECONDS: f64 = 60.0;
const LOG_LINES: usize = 12;
const TRIES: usize = 4;

static BUSY: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);

#[derive(Deserialize, Clone, Copy)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Deserialize)]
pub struct Edit {
    pub start: f64,
    pub end: f64,
    pub crop: Option<Crop>,
    pub format: String,
    pub width: u32,
    pub fps: u32,
    pub audio: bool,
    #[serde(default)]
    pub source_width: u32,
    #[serde(default)]
    pub source_height: u32,
    #[serde(default)]
    pub blur: Option<Crop>,
    #[serde(default)]
    pub fit: Option<f64>,
    #[serde(default)]
    pub caption: Option<String>,
    #[serde(default)]
    pub max_mb: Option<f64>,
    #[serde(default)]
    pub caption_style: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Format {
    Mp4,
    Gif,
    Webp,
    Mp3,
}

impl Format {
    fn parse(name: &str) -> Result<Self, String> {
        match name {
            "mp4" => Ok(Self::Mp4),
            "gif" => Ok(Self::Gif),
            "webp" => Ok(Self::Webp),
            "mp3" => Ok(Self::Mp3),
            _ => Err(format!("unknown format {name}")),
        }
    }

    fn ext(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Gif => "gif",
            Self::Webp => "webp",
            Self::Mp3 => "mp3",
        }
    }

    fn animated(self) -> bool {
        matches!(self, Self::Gif | Self::Webp)
    }
}

#[derive(Clone, Copy, Debug)]
struct Plan {
    width: u32,
    fps: u32,
    video_kbps: Option<u32>,
    audio_kbps: u32,
    quality: u32,
}

struct Caption {
    path: PathBuf,
    width: u32,
    height: u32,
}

pub fn cancel() {
    CANCEL.store(true, Ordering::SeqCst);
}

fn even(n: u32) -> u32 {
    n & !1
}

fn output_for(input: &Path, ext: &str) -> PathBuf {
    let folder = input.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("clip");
    let stem = stem.split("-edit").next().unwrap_or(stem);
    (1..)
        .map(|n| folder.join(format!("{stem}-edit{n}.{ext}")))
        .find(|path| !path.exists())
        .unwrap()
}

fn blur_radius(width: u32, height: u32) -> u32 {
    (width.min(height) / 6).clamp(1, 40)
}

fn canvas(edit: &Edit, ratio: f64) -> (u32, u32) {
    let (w, h) = match edit.crop {
        Some(crop) => (crop.width, crop.height),
        None => (edit.source_width, edit.source_height),
    };
    let (w, h) = (w.max(16) as f64, h.max(16) as f64);
    let (cw, ch) = if ratio < w / h { (w, w / ratio) } else { (h * ratio, h) };
    (even(cw.round() as u32).max(16), even(ch.round() as u32).max(16))
}

struct Graph {
    steps: Vec<String>,
    chain: Vec<String>,
    last: String,
    count: usize,
}

impl Graph {
    fn label(&mut self) -> String {
        self.count += 1;
        format!("s{}", self.count)
    }

    fn close(&mut self, out: &str) {
        let body = if self.chain.is_empty() { "null".to_string() } else { self.chain.join(",") };
        self.steps.push(format!("[{}]{body}[{out}]", self.last));
        self.chain.clear();
        self.last = out.to_string();
    }

    fn split(&mut self, a: &str, b: &str) {
        self.chain.push(format!("split[{a}][{b}]"));
        let body = self.chain.join(",");
        self.steps.push(format!("[{}]{body}", self.last));
        self.chain.clear();
    }
}

fn graph(edit: &Edit, format: Format, plan: &Plan, caption: Option<&Caption>) -> String {
    let mut g = Graph { steps: Vec::new(), chain: Vec::new(), last: "0:v".into(), count: 0 };

    if let Some(zone) = edit.blur {
        let (base, piece, blurred, out) = (g.label(), g.label(), g.label(), g.label());
        g.split(&base, &piece);
        g.steps.push(format!(
            "[{piece}]crop={}:{}:{}:{},boxblur={}:4[{blurred}]",
            zone.width,
            zone.height,
            zone.x,
            zone.y,
            blur_radius(zone.width, zone.height)
        ));
        g.steps.push(format!("[{base}][{blurred}]overlay={}:{}[{out}]", zone.x, zone.y));
        g.last = out;
    }

    if let Some(crop) = edit.crop {
        let (width, height) = if format == Format::Mp4 { (even(crop.width), even(crop.height)) } else { (crop.width, crop.height) };
        g.chain.push(format!("crop={width}:{height}:{}:{}", crop.x, crop.y));
    }

    if let Some(ratio) = edit.fit.filter(|r| r.is_finite() && *r > 0.1 && *r < 10.0) {
        let (cw, ch) = canvas(edit, ratio);
        let (front, back, bg, fg, out) = (g.label(), g.label(), g.label(), g.label(), g.label());
        g.split(&front, &back);
        g.steps.push(format!(
            "[{back}]scale={cw}:{ch}:force_original_aspect_ratio=increase,crop={cw}:{ch},boxblur={}:4,eq=brightness=-0.12[{bg}]",
            blur_radius(cw, ch)
        ));
        g.steps.push(format!("[{front}]scale={cw}:{ch}:force_original_aspect_ratio=decrease[{fg}]"));
        g.steps.push(format!("[{bg}][{fg}]overlay=(W-w)/2:(H-h)/2[{out}]"));
        g.last = out;
    }

    if format.animated() {
        g.chain.push(format!("fps={}", plan.fps.clamp(5, 50)));
    }
    if plan.width > 0 {
        let height = if format == Format::Mp4 { -2 } else { -1 };
        g.chain.push(format!("scale='min({},iw)':{height}:flags=lanczos", plan.width.min(3840)));
    } else if format == Format::Mp4 {
        g.chain.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".into());
    }

    if let Some(caption) = caption {
        let (main, cap, out) = (g.label(), g.label(), g.label());
        g.close(&main);
        let scale = if plan.width > 0 && caption.width > 0 { plan.width as f64 / caption.width as f64 } else { 1.0 };
        if edit.caption_style == "banner" {
            let height = even((caption.height as f64 * scale).round() as u32).max(2);
            let padded = g.label();
            g.steps.push(format!("[1:v]scale=iw*{scale:.4}:{height}[{cap}]"));
            g.steps.push(format!("[{main}]pad=iw:ih+{height}:0:{height}:color=white[{padded}]"));
            g.steps.push(format!("[{padded}][{cap}]overlay=0:0[{out}]"));
        } else {
            let fit = if scale < 0.999 { format!("scale=iw*{scale:.4}:-1") } else { "null".into() };
            g.steps.push(format!("[1:v]{fit}[{cap}]"));
            g.steps.push(format!("[{main}][{cap}]overlay=(W-w)/2:H-h-H/24[{out}]"));
        }
        g.last = out;
    }

    if format == Format::Gif {
        let (a, b, palette) = (g.label(), g.label(), g.label());
        g.split(&a, &b);
        g.steps.push(format!("[{a}]palettegen=max_colors=256:stats_mode=diff[{palette}]"));
        g.steps.push(format!("[{b}][{palette}]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle[out]"));
    } else {
        g.close("out");
    }
    g.steps.join(";")
}

fn arguments(input: &Path, output: &Path, edit: &Edit, format: Format, plan: &Plan, caption: Option<&Caption>) -> Vec<String> {
    let length = edit.end - edit.start;
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-y".into(),
        "-ss".into(),
        format!("{:.3}", edit.start),
        "-i".into(),
        input.to_string_lossy().into_owned(),
    ];
    let caption = caption.filter(|_| format != Format::Mp3);
    if let Some(caption) = caption {
        args.extend(["-i".into(), caption.path.to_string_lossy().into_owned()]);
    }
    args.extend(["-t".into(), format!("{length:.3}")]);
    if format == Format::Mp3 {
        args.extend(["-map", "0:a:0", "-vn", "-c:a", "libmp3lame"].map(String::from));
        if edit.max_mb.is_some() {
            args.extend(["-b:a".into(), format!("{}k", plan.audio_kbps)]);
        } else {
            args.extend(["-q:a", "2"].map(String::from));
        }
    } else {
        args.extend(["-filter_complex".into(), graph(edit, format, plan, caption), "-map".into(), "[out]".into()]);
        match format {
            Format::Mp4 => {
                args.extend(["-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-movflags", "+faststart"].map(String::from));
                match plan.video_kbps {
                    Some(kbps) => args.extend([
                        "-b:v".into(),
                        format!("{kbps}k"),
                        "-maxrate".into(),
                        format!("{}k", kbps * 3 / 2),
                        "-bufsize".into(),
                        format!("{}k", kbps * 2),
                    ]),
                    None => args.extend(["-crf", "20"].map(String::from)),
                }
                if edit.audio {
                    args.extend(["-map".into(), "0:a:0?".into(), "-c:a".into(), "aac".into(), "-b:a".into(), format!("{}k", plan.audio_kbps)]);
                } else {
                    args.push("-an".into());
                }
            }
            Format::Gif => args.extend(["-loop", "0", "-an"].map(String::from)),
            _ => {
                args.extend(["-c:v".into(), "libwebp_anim".into(), "-quality".into(), plan.quality.to_string()]);
                args.extend(["-compression_level", "4", "-loop", "0", "-an"].map(String::from));
            }
        }
    }
    args.extend(["-progress", "pipe:1", "-nostats"].map(String::from));
    args.push(output.to_string_lossy().into_owned());
    args
}

fn first_plan(edit: &Edit, format: Format) -> Plan {
    let length = (edit.end - edit.start).max(0.2);
    let mut plan = Plan { width: edit.width, fps: edit.fps, video_kbps: None, audio_kbps: 160, quality: 75 };
    if let Some(mb) = edit.max_mb {
        let total = (mb * 8192.0 * 0.92 / length).max(64.0);
        match format {
            Format::Mp3 => plan.audio_kbps = (total as u32).clamp(48, 320),
            Format::Mp4 => {
                let audio = if edit.audio { (total * 0.12).clamp(64.0, 128.0) } else { 0.0 };
                plan.audio_kbps = audio.max(64.0) as u32;
                plan.video_kbps = Some((total - audio).max(120.0) as u32);
            }
            _ => {}
        }
    }
    plan
}

fn smaller(plan: Plan, format: Format, edit: &Edit) -> Plan {
    let base = if plan.width > 0 { plan.width } else { edit.crop.map(|c| c.width).unwrap_or(edit.source_width).max(320) };
    match format {
        Format::Mp4 => Plan { video_kbps: plan.video_kbps.map(|k| (k * 4 / 5).max(100)), ..plan },
        Format::Mp3 => Plan { audio_kbps: (plan.audio_kbps * 4 / 5).max(32), ..plan },
        _ => Plan {
            width: ((base as f64 * 0.8) as u32).max(160),
            fps: if plan.fps > 12 { plan.fps - 3 } else { plan.fps },
            quality: plan.quality.saturating_sub(10).max(40),
            ..plan
        },
    }
}

fn check(edit: &Edit, format: Format) -> Result<(), String> {
    if !edit.start.is_finite() || !edit.end.is_finite() || edit.start < 0.0 || edit.end - edit.start < 0.2 {
        return Err("the clip is too short".into());
    }
    if format.animated() && edit.end - edit.start > MAX_ANIMATED_SECONDS {
        return Err("GIF and WebP can be 60 seconds at most".into());
    }
    for zone in [edit.crop, edit.blur].into_iter().flatten() {
        if zone.width < 16 || zone.height < 16 {
            return Err("the crop is too small".into());
        }
    }
    if edit.max_mb.is_some_and(|mb| !mb.is_finite() || mb < 1.0) {
        return Err("that size limit is too small".into());
    }
    Ok(())
}

fn caption_png(edit: &Edit) -> Result<Option<(Vec<u8>, image::RgbaImage)>, String> {
    use base64::Engine as _;
    let Some(data) = edit.caption.as_deref().filter(|data| !data.is_empty()) else {
        return Ok(None);
    };
    let encoded = data.split_once("base64,").map(|(_, b)| b).unwrap_or(data);
    let broken = || "the caption image is broken".to_string();
    let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).map_err(|_| broken())?;
    let picture = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).map_err(|_| broken())?;
    Ok(Some((bytes, picture.to_rgba8())))
}

fn caption_file(edit: &Edit, format: Format) -> Result<Option<Caption>, String> {
    if format == Format::Mp3 {
        return Ok(None);
    }
    let Some((bytes, picture)) = caption_png(edit)? else { return Ok(None) };
    let path = std::env::temp_dir().join(format!("shiori-caption-{}.png", std::process::id()));
    std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    Ok(Some(Caption { path, width: picture.width(), height: picture.height() }))
}

pub fn export(shared: &Arc<Shared>, input: &Path, edit: &Edit) -> Result<(PathBuf, u64), String> {
    let format = Format::parse(&edit.format)?;
    check(edit, format)?;
    let exe = recorder::exe(shared).ok_or("the clip editor needs the HD recorder: download it in Settings → Screenshots")?;
    if !input.is_file() {
        return Err("that clip doesn't exist anymore".into());
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("a clip is already being exported".into());
    }
    CANCEL.store(false, Ordering::SeqCst);
    let output = output_for(input, format.ext());
    let result = caption_file(edit, format).and_then(|caption| {
        let limit = edit.max_mb.map(|mb| (mb * 1024.0 * 1024.0) as u64);
        let mut plan = first_plan(edit, format);
        let mut outcome = Err("export failed".to_string());
        for _ in 0..TRIES {
            outcome = run(shared, &exe, input, &output, &Job { edit, format, plan: &plan, caption: caption.as_ref() })
                .and_then(|()| std::fs::metadata(&output).map(|m| m.len()).map_err(|e| e.to_string()));
            match (&outcome, limit) {
                (Ok(bytes), Some(max)) if *bytes > max => plan = smaller(plan, format, edit),
                _ => break,
            }
        }
        if let Some(caption) = caption {
            let _ = std::fs::remove_file(caption.path);
        }
        outcome
    });
    BUSY.store(false, Ordering::SeqCst);
    if result.is_err() {
        let _ = std::fs::remove_file(&output);
    }
    result.map(|bytes| (output, bytes))
}

fn fit_size(width: u32, height: u32, ratio: f64) -> (u32, u32) {
    let (w, h) = (width.max(1) as f64, height.max(1) as f64);
    let (cw, ch) = if ratio < w / h { (w, w / ratio) } else { (h * ratio, h) };
    (cw.round().max(1.0) as u32, ch.round().max(1.0) as u32)
}

fn inside(zone: Crop, width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
    let x = zone.x.min(width.saturating_sub(1));
    let y = zone.y.min(height.saturating_sub(1));
    let w = zone.width.min(width - x);
    let h = zone.height.min(height - y);
    (w >= 2 && h >= 2).then_some((x, y, w, h))
}

fn blurred(picture: &image::RgbaImage, width: u32, height: u32) -> image::RgbaImage {
    image::imageops::fast_blur(picture, (width.min(height) as f32 / 12.0).clamp(2.0, 40.0))
}

pub fn edit_image(input: &Path, edit: &Edit) -> Result<(PathBuf, u64), String> {
    use image::imageops::{self, FilterType};
    let ext = match edit.format.as_str() {
        "png" => "png",
        "jpg" => "jpg",
        "webp" => "webp",
        "gif" => "gif",
        other => return Err(format!("unknown format {other}")),
    };
    let mut picture = image::ImageReader::open(input)
        .and_then(|reader| reader.with_guessed_format())
        .map_err(|e| format!("can't open the image: {e}"))?
        .decode()
        .map_err(|e| format!("can't open the image: {e}"))?
        .to_rgba8();

    if let Some((x, y, w, h)) = edit.blur.and_then(|zone| inside(zone, picture.width(), picture.height())) {
        let piece = imageops::crop_imm(&picture, x, y, w, h).to_image();
        imageops::replace(&mut picture, &blurred(&piece, w, h), x as i64, y as i64);
    }
    if let Some((x, y, w, h)) = edit.crop.and_then(|zone| inside(zone, picture.width(), picture.height())) {
        picture = imageops::crop_imm(&picture, x, y, w, h).to_image();
    }
    if let Some(ratio) = edit.fit.filter(|r| r.is_finite() && *r > 0.1 && *r < 10.0) {
        let (cw, ch) = fit_size(picture.width(), picture.height(), ratio);
        let source = image::DynamicImage::ImageRgba8(picture);
        let mut back = blurred(&source.resize_to_fill(cw, ch, FilterType::Triangle).to_rgba8(), cw, ch);
        imageops::colorops::brighten_in_place(&mut back, -30);
        let front = source.resize(cw, ch, FilterType::Lanczos3).to_rgba8();
        let (fx, fy) = ((cw - front.width()) / 2, (ch - front.height()) / 2);
        imageops::overlay(&mut back, &front, fx as i64, fy as i64);
        picture = back;
    }
    if edit.width > 0 && edit.width < picture.width() {
        let height = ((picture.height() as f64 * edit.width as f64 / picture.width() as f64).round() as u32).max(1);
        picture = imageops::resize(&picture, edit.width, height, FilterType::Lanczos3);
    }
    if let Some((_, mut caption)) = caption_png(edit)? {
        if caption.width() != picture.width() {
            let height = ((caption.height() as f64 * picture.width() as f64 / caption.width() as f64).round() as u32).max(1);
            caption = imageops::resize(&caption, picture.width(), height, FilterType::Lanczos3);
        }
        if edit.caption_style == "banner" {
            let mut framed = image::RgbaImage::from_pixel(picture.width(), picture.height() + caption.height(), image::Rgba([255, 255, 255, 255]));
            imageops::overlay(&mut framed, &caption, 0, 0);
            imageops::overlay(&mut framed, &picture, 0, caption.height() as i64);
            picture = framed;
        } else {
            let x = (picture.width() as i64 - caption.width() as i64) / 2;
            let y = picture.height() as i64 - caption.height() as i64 - picture.height() as i64 / 24;
            imageops::overlay(&mut picture, &caption, x, y);
        }
    }

    let output = output_for(input, ext);
    let saved = match ext {
        "jpg" => {
            let file = std::fs::File::create(&output).map_err(|e| e.to_string())?;
            image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(file), 92)
                .encode_image(&image::DynamicImage::ImageRgba8(picture).to_rgb8())
                .map_err(|e| e.to_string())
        }
        _ => picture.save(&output).map_err(|e| e.to_string()),
    };
    if let Err(error) = saved {
        let _ = std::fs::remove_file(&output);
        return Err(format!("couldn't save the image: {error}"));
    }
    let bytes = std::fs::metadata(&output).map(|m| m.len()).unwrap_or(0);
    Ok((output, bytes))
}

struct Job<'a> {
    edit: &'a Edit,
    format: Format,
    plan: &'a Plan,
    caption: Option<&'a Caption>,
}

fn run(shared: &Arc<Shared>, exe: &Path, input: &Path, output: &Path, job: &Job) -> Result<(), String> {
    let mut cmd = Command::new(exe);
    cmd.args(arguments(input, output, job.edit, job.format, job.plan, job.caption))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(NO_WINDOW);
        
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("couldn't start ffmpeg: {e}"))?;

    let length = (job.edit.end - job.edit.start).max(0.001);
    let stdout = child.stdout.take();
    let progress_shared = Arc::clone(shared);
    let reader = std::thread::spawn(move || {
        let Some(stdout) = stdout else { return };
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(micros) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok()) {
                let percent = (micros / 1_000_000.0 / length * 100.0).clamp(0.0, 99.0);
                progress_shared.emit("clip-export-progress", json!({ "percent": percent.round() }));
            }
        }
    });
    let log = Arc::new(Mutex::new(VecDeque::new()));
    let stderr = child.stderr.take();
    let log_writer = Arc::clone(&log);
    let errors = std::thread::spawn(move || {
        let Some(stderr) = stderr else { return };
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let mut log = log_writer.lock().unwrap();
            log.push_back(line);
            if log.len() > LOG_LINES {
                log.pop_front();
            }
        }
    });

    let status = loop {
        if CANCEL.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            let _ = errors.join();
            return Err("export cancelled".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let _ = reader.join();
    let _ = errors.join();
    if !status.success() {
        let last = log.lock().unwrap().iter().rev().find(|line| !line.trim().is_empty()).cloned().unwrap_or_default();
        return Err(format!("ffmpeg failed: {last}"));
    }
    shared.emit("clip-export-progress", json!({ "percent": 100 }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(format: &str, crop: Option<Crop>, width: u32) -> Edit {
        Edit {
            start: 1.0,
            end: 4.5,
            crop,
            format: format.into(),
            width,
            fps: 15,
            audio: true,
            source_width: 1920,
            source_height: 1080,
            blur: None,
            fit: None,
            caption: None,
            max_mb: None,
            caption_style: String::new(),
        }
    }

    fn caption_data(width: u32, height: u32) -> String {
        use base64::Engine as _;
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(width, height, image::Rgba([0, 0, 0, 255]))
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    #[test]
    fn a_banner_caption_pads_the_top() {
        let clip = Edit { caption_style: "banner".into(), ..edit("mp4", None, 0) };
        let caption = Caption { path: PathBuf::from("cap.png"), width: 1920, height: 141 };
        let graph = graph(&clip, Format::Mp4, &first_plan(&clip, Format::Mp4), Some(&caption));
        assert!(graph.contains("pad=iw:ih+140:0:140:color=white"));
        assert!(graph.contains("overlay=0:0["));
    }

    #[test]
    fn edits_a_picture_with_a_meme_banner() {
        let dir = std::env::temp_dir().join(format!("shiori-image-edit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("shot.png");
        image::RgbaImage::from_pixel(400, 300, image::Rgba([200, 30, 90, 255])).save(&input).unwrap();
        let picture = Edit {
            format: "jpg".into(),
            crop: Some(Crop { x: 0, y: 0, width: 300, height: 300 }),
            blur: Some(Crop { x: 10, y: 10, width: 60, height: 40 }),
            fit: Some(9.0 / 16.0),
            width: 270,
            caption: Some(caption_data(270, 60)),
            caption_style: "banner".into(),
            ..edit("jpg", None, 0)
        };
        let (output, bytes) = edit_image(&input, &picture).unwrap();
        assert!(bytes > 0);
        assert_eq!(output.file_name().unwrap(), "shot-edit1.jpg");
        let saved = image::open(&output).unwrap();
        assert_eq!((saved.width(), saved.height()), (270, 480 + 60));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saves_a_picture_as_a_gif_for_discord() {
        let dir = std::env::temp_dir().join(format!("shiori-image-gif-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("shot.png");
        image::RgbaImage::from_pixel(120, 80, image::Rgba([10, 120, 200, 255])).save(&input).unwrap();
        let (output, _) = edit_image(&input, &edit("gif", None, 0)).unwrap();
        assert_eq!(output.extension().unwrap(), "gif");
        assert_eq!(image::ImageFormat::from_path(&output).unwrap(), image::ImageFormat::Gif);
        assert_eq!(image::open(&output).unwrap().width(), 120);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn graph_of(edit: &Edit, format: Format) -> String {
        graph(edit, format, &first_plan(edit, format), None)
    }

    #[test]
    fn mp4_crops_to_even_sizes() {
        let crop = Some(Crop { x: 10, y: 20, width: 301, height: 199 });
        assert_eq!(graph_of(&edit("mp4", crop, 0), Format::Mp4), "[0:v]crop=300:198:10:20,scale=trunc(iw/2)*2:trunc(ih/2)*2[out]");
    }

    #[test]
    fn gif_uses_a_palette_and_fps() {
        let gif = edit("gif", None, 480);
        let graph = graph_of(&gif, Format::Gif);
        assert!(graph.starts_with("[0:v]fps=15,scale='min(480,iw)':-1:flags=lanczos,split"));
        assert!(graph.contains("paletteuse"));
        assert!(graph.ends_with("[out]"));
    }

    #[test]
    fn blurs_a_zone_before_cropping() {
        let mut clip = edit("mp4", Some(Crop { x: 0, y: 0, width: 800, height: 600 }), 0);
        clip.blur = Some(Crop { x: 100, y: 50, width: 120, height: 60 });
        let graph = graph_of(&clip, Format::Mp4);
        assert!(graph.starts_with("[0:v]split[s1][s2];[s2]crop=120:60:100:50,boxblur=10:4[s3];[s1][s3]overlay=100:50[s4];[s4]crop=800:600"));
    }

    #[test]
    fn fits_the_whole_picture_with_blurred_bars() {
        let mut clip = edit("mp4", None, 0);
        clip.fit = Some(9.0 / 16.0);
        assert_eq!(canvas(&clip, 9.0 / 16.0), (1920, 3412));
        let graph = graph_of(&clip, Format::Mp4);
        assert!(graph.contains("scale=1920:3412:force_original_aspect_ratio=increase,crop=1920:3412"));
        assert!(graph.contains("overlay=(W-w)/2:(H-h)/2"));
    }

    #[test]
    fn a_size_limit_sets_the_bitrate_and_shrinks_on_retry() {
        let mut clip = edit("mp4", None, 0);
        clip.max_mb = Some(10.0);
        let plan = first_plan(&clip, Format::Mp4);
        let total = plan.video_kbps.unwrap() + plan.audio_kbps;
        assert!(total * 35 / 10 <= 10 * 8192);
        assert!(smaller(plan, Format::Mp4, &clip).video_kbps < plan.video_kbps);
        let gif = edit("gif", None, 480);
        assert_eq!(smaller(first_plan(&gif, Format::Gif), Format::Gif, &gif).width, 384);
    }

    #[test]
    fn audio_keeps_only_the_sound() {
        let clip = edit("mp3", None, 0);
        let args = arguments(Path::new("a.mp4"), Path::new("a-edit1.mp3"), &clip, Format::Mp3, &first_plan(&clip, Format::Mp3), None);
        assert!(args.contains(&"-vn".to_string()));
        assert!(args.contains(&"libmp3lame".to_string()));
        assert!(!args.contains(&"-filter_complex".to_string()));
    }

    #[test]
    fn long_animations_are_refused() {
        let mut long = edit("webp", None, 0);
        long.end = 90.0;
        assert!(check(&long, Format::Webp).is_err());
        assert!(check(&edit("webp", None, 0), Format::Webp).is_ok());
        let mut short = edit("mp4", None, 0);
        short.end = 1.1;
        assert!(check(&short, Format::Mp4).is_err());
    }
}
