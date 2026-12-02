use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, RgbImage};

fn short_hash(data: &[u8], len: usize) -> String {
    sha1_smol::Sha1::from(data).digest().to_string()[..len].to_string()
}

fn open(path: &Path) -> Result<DynamicImage, String> {
    image::ImageReader::open(path)
        .and_then(|reader| reader.with_guessed_format())
        .map_err(|e| format!("can't open the image: {e}"))?
        .decode()
        .map_err(|e| format!("can't open the image: {e}"))
}

pub fn cover_fit(img: &DynamicImage, w: u32, h: u32, filter: FilterType) -> RgbImage {
    img.resize_to_fill(w, h, filter).to_rgb8()
}

pub fn store_download(downloads_dir: &Path, url: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let format = image::guess_format(bytes).map_err(|_| "that link isn't an image".to_string())?;
    let ext = format.extensions_str().first().copied().unwrap_or("img");

    let dest = downloads_dir.join(format!("{}.{ext}", short_hash(url.as_bytes(), 16)));
    fs::create_dir_all(downloads_dir).map_err(|e| e.to_string())?;
    fs::write(&dest, bytes).map_err(|e| e.to_string())?;
    Ok(dest)
}

pub fn thumbnail(thumbs_dir: &Path, path: &Path, w: u32, h: u32) -> Result<PathBuf, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    let stamp = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    let tag = format!("{}|{stamp}|{}|{w}x{h}", path.display(), meta.len());
    let cached = thumbs_dir.join(format!("{}.jpg", short_hash(tag.as_bytes(), 24)));
    if cached.exists() {
        return Ok(cached);
    }

    let thumb = cover_fit(&open(path)?, w, h, FilterType::Triangle);
    fs::create_dir_all(thumbs_dir).map_err(|e| e.to_string())?;
    let file = fs::File::create(&cached).map_err(|e| e.to_string())?;
    JpegEncoder::new_with_quality(file, 88)
        .encode_image(&thumb)
        .map_err(|e| e.to_string())?;
    Ok(cached)
}

pub fn data_url(thumbs_dir: &Path, path: &Path, w: u32, h: u32) -> Result<String, String> {
    let jpeg = fs::read(thumbnail(thumbs_dir, path, w, h)?).map_err(|e| e.to_string())?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(jpeg);
    Ok(format!("data:image/jpeg;base64,{encoded}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_image_whose_extension_lies() {
        let dir = std::env::temp_dir().join(format!("shiori-images-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cover.jpg");
        RgbImage::from_pixel(40, 60, image::Rgb([200, 40, 90])).save_with_format(&path, image::ImageFormat::Png).unwrap();
        let thumb = thumbnail(&dir.join("thumbs"), &path, 20, 30).unwrap();
        assert!(thumb.is_file());
        let _ = fs::remove_dir_all(&dir);
    }
}
