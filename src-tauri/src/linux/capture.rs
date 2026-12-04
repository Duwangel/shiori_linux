use image::RgbImage;
use std::process::{Command, Stdio};

#[derive(Default, Debug, Clone, Copy)]
pub struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

pub fn capture_window(_handle: isize) -> Result<RgbImage, String> {
    let file = std::env::temp_dir().join(format!("shiori-shot-{}.png", std::process::id()));
    let path = file.to_string_lossy().to_string();
    let tools: Vec<(&str, Vec<String>)> = vec![
        ("spectacle", vec!["-a".into(), "-b".into(), "-n".into(), "-o".into(), path.clone()]),
        ("gnome-screenshot", vec!["-f".into(), path.clone()]),
        ("maim", vec![path.clone()])
    ];

    let mut last = String::from(
        "no screenshot tool found: install grim (sway/Hyprland), spectacle (KDE) or gnome-screenshot (GNOME)",
    );
    for (program, args) in tools {
        let _ = std::fs::remove_file(&file);
        let status = Command::new(program)
            .args(&args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        match status {
            Ok(s) if s.success() && file.exists() => {
                let img = image::open(&file).map_err(|e| e.to_string());
                let _ = std::fs::remove_file(&file);
                return img.map(|i| i.to_rgb8());
            }
            Ok(_) => last = format!("{program} failed"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => last = format!("{program}: {e}"),
        }
    }
    Err(last)
}

pub fn client_rect_on_screen(_handle: isize) -> ScreenRect {
    ScreenRect::default()
}