use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Shortcut<'a> {
    pub target: &'a Path,
    pub arguments: &'a str,
    pub icon: &'a Path,
    pub description: &'a str,
}

pub fn set_app_id() {}

pub fn open(target: &str) -> Result<(), String> {
    Command::new("xdg-open").arg(target).spawn().map(|_| ()).map_err(|e| e.to_string())
}

pub fn start_program(program: &Path, params: &str, cwd: &Path) -> Result<(), String> {
    Command::new(program)
        .args(params.split_whitespace())
        .current_dir(cwd)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn show_in_folder(path: &Path) -> Result<(), String> {
    open(&path.parent().unwrap_or(path).to_string_lossy())
}

pub fn send_to_recycle_bin(path: &Path) -> Result<(), String> {
    let ok = Command::new("gio").arg("trash").arg(path).status().map_err(|e| e.to_string())?.success();
    if ok { Ok(()) } else { Err("gio trash failed".into()) }
}

fn home() -> PathBuf { PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into())) }
pub fn pictures_folder() -> PathBuf { home().join("Pictures") }
pub fn desktop_folder() -> PathBuf { home().join("Desktop") }

pub fn create_shortcut(_dest: &Path, _shortcut: &Shortcut) -> Result<(), String> {
    Err("shortcuts not supported on Linux yet".into())
}