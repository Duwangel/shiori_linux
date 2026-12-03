use image::RgbImage;

#[derive(Default, Debug, Clone, Copy)]
pub struct ScreenRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

pub fn client_rect_on_screen(_handle: isize) -> ScreenRect {
    ScreenRect::default()
}

pub fn capture_window(_handle: isize) -> Result<RgbImage, String> {
    Err("window capture not supported on Linux yet".into())
}