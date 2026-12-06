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
    let mut command = Command::new("xdg-open");
    command.arg(target);
    if let Some(appdir) = std::env::var_os("APPDIR") {
        remove_appdir_from_env(&mut command, Path::new(&appdir));
    }
    command.spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn remove_appdir_from_env(command: &mut Command, appdir: &Path) {
    let appdir_text = appdir.to_string_lossy();
    for (name, value) in std::env::vars_os() {
        if !value.to_string_lossy().contains(appdir_text.as_ref()) {
            continue;
        }
        // Drop the AppImage's folders, and keep only the last copy of any repeated
        // folder: the AppImage puts an extra /usr/share in front, which changes
        // which .desktop file xdg-open finds first.
        let mut kept: Vec<PathBuf> = Vec::new();
        for path in std::env::split_paths(&value).filter(|path| !path.starts_with(appdir)) {
            kept.retain(|earlier| *earlier != path);
            kept.push(path);
        }
        match std::env::join_paths(kept) {
            Ok(joined) if !joined.is_empty() => command.env(&name, joined),
            _ => command.env_remove(&name),
        };
    }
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