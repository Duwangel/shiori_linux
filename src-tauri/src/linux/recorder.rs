use std::path::{Path, PathBuf};
use crate::state::Shared;

pub struct Size {
    pub width: u32,
    pub height: u32,
}

pub enum Target {
    File(PathBuf),
    Segments { folder: PathBuf, keep: u64 },
}

pub struct Options<'a> {
    pub exe: &'a Path,
    pub view: isize,
    pub size: Size,
    pub fps: u32,
    pub level: u8,
    pub audio: bool,
    pub target: Target,
}

pub struct Feed;
impl Feed {
    pub fn hear(&self, _fresh: &[u8]) {}
}

pub struct Capture;
impl Capture {
    pub fn start(_options: &Options) -> Result<Capture, String> {
        Err("recording not supported on Linux yet".into())
    }
    pub fn feed(&self) -> Option<std::sync::Arc<Feed>> { None }
    pub fn closed(&self) -> bool { true }
    pub fn finish(self) -> Result<(), String> { Ok(()) }
}

pub fn replay_root(_shared: &Shared) -> PathBuf { std::env::temp_dir().join("replay") }
pub fn exe(_shared: &Shared) -> Option<PathBuf> { None }
pub fn status(_shared: &Shared) -> serde_json::Value { serde_json::json!({}) }
pub fn cancel() {}
pub fn remove(_shared: &Shared) -> Result<(), String> { Ok(()) }
pub fn clean_unfinished(_shared: &Shared) {}
pub fn download(_shared: &Shared) -> Result<bool, String> { Ok(false) }
pub fn save_replay(_exe: &Path, _folder: &Path, _keep: u64, _work: &Path, _output: &Path) -> Result<u64, String> {
    Err("not supported on Linux yet".into())
}