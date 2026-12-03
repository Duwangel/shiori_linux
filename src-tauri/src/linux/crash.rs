use std::path::PathBuf;

pub fn note(text: impl AsRef<str>) { eprintln!("[note] {}", text.as_ref()); }
pub fn event(text: impl AsRef<str>) { eprintln!("[event] {}", text.as_ref()); }
pub fn started() {}
pub fn install(_dir: PathBuf, _version: String) {}