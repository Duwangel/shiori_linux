use std::fs;
use crate::engines::is_helper_exe;

#[derive(Debug, Clone, serde::Serialize)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub pid: u32,
    pub exe_path: String,
    pub class_name: String,
    pub area: i64,
}

impl WindowInfo {
    pub fn exe(&self) -> &str {
        self.exe_path.rsplit(['/', '\\']).next().unwrap_or("")
    }
}

// via /proc
fn read_nul_list(path: String) -> Vec<String> {
    fs::read(path)
        .map(|b| {
            b.split(|&c| c == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Value of an environment variable from a /proc/<pid>/environ list.
fn env_value<'a>(env: &'a [String], key: &str) -> Option<&'a str> {
    env.iter()
        .find_map(|entry| entry.strip_prefix(key)?.strip_prefix('='))
}

/// The process's Wine/Proton prefix (the folder containing `dosdevices`).
/// Proton: STEAM_COMPAT_DATA_PATH/pfx. Wine, Lutris, Bottles: WINEPREFIX.
/// Plain `wine` without WINEPREFIX uses the default ~/.wine.
fn wine_prefix(env: &[String]) -> Option<String> {
    if let Some(compat_data) = env_value(env, "STEAM_COMPAT_DATA_PATH") {
        return Some(format!("{compat_data}/pfx"));
    }
    if let Some(prefix) = env_value(env, "WINEPREFIX") {
        return Some(prefix.to_string());
    }
    env_value(env, "HOME").map(|home| format!("{home}/.wine"))
}

/// Wine/Proton path -> unix path. "Z:\home\…\game.exe" -> "/home/…/game.exe".
/// Other drive letters are resolved through the prefix's dosdevices symlinks.
fn normalize(wine_path: &str, env: &[String]) -> String {
    let path = wine_path.replace('\\', "/");

    let drive_letter = match path.as_bytes() {
        [letter, b':', ..] if letter.is_ascii_alphabetic() => letter.to_ascii_lowercase() as char,
        _ => return path, // not a drive path, nothing more to convert
    };
    // Everything after the drive letter, e.g.
    //   Z:/home/…/game.exe -> /home/…/game.exe
    //   S:/steamapps/common/Game/game.exe -> /steamapps/common/Game/game.exe
    let path_on_drive = &path[2..];

    // Z: always maps to /, so the path after it is already the real Linux path.
    if drive_letter == 'z' {
        return path_on_drive.to_string();
    }

    // Other drives: follow the prefix's dosdevices/<letter>: symlink to the real folder,
    // e.g. …/compatdata/<appid>/pfx/dosdevices/s: -> /mnt/…/SteamLibrary, giving /mnt/…/SteamLibrary/steamapps/common/Game/game.exe.
    let Some(prefix) = wine_prefix(env) else {
        return path;
    };
    match fs::canonicalize(format!("{prefix}/dosdevices/{drive_letter}:")) {
        Ok(drive_root) => format!("{}{}", drive_root.display(), path_on_drive),
        Err(_) => path, // can't resolve the drive, fallback to path
    }
}

/// Names that say nothing about the game: skipped when guessing a title.
const GENERIC_NAMES: &[&str] = &[
    "game", "data", "bin", "bin32", "bin64", "binaries", "win32", "win64", "x86", "x64",
    "release", "debug", "app", "application", "main", "start", "run", "play", "launch",
    "exe", "program", "system", "client", "engine",
    // engine runtimes that are often the exe name
    "nw", "krkr", "krkrz", "kirikiri", "bgi", "cs2", "ons", "onscripter", "reallive",
    "siglusengine", "renpy",
];

/// Folders that hold games rather than being one: the search for a title stops here.
const BOUNDARY_FOLDERS: &[&str] = &[
    "drive_c", "program files", "program files (x86)", "windows", "users", "steamapps",
    "common", "games", "home", "usr", "opt", "mnt", "media", "pfx", "dosdevices", "compatdata",
];

fn is_generic(name: &str) -> bool {
    let lower = name.trim().to_lowercase();
    lower.is_empty()
        || (lower.is_ascii() && lower.len() < 3)
        || GENERIC_NAMES.contains(&lower.as_str())
        || is_helper_exe(&format!("{lower}.exe"))
}

fn is_boundary(folder: &str) -> bool {
    // an unresolved drive ("c:") is a boundary too
    folder.ends_with(':') || BOUNDARY_FOLDERS.contains(&folder.to_lowercase().as_str())
}

/// Title for games without a Steam manifest. Starts with the exe name and, if that says
/// nothing ("game", "start", an engine runtime…), tries the folders above it, stopping at
/// folders that only hold games ("Games", "drive_c"…).
/// "/games/Tsukihime/Game/tsukihime.exe" -> "tsukihime"
/// "/games/Tsukihime/Game/Game.exe"      -> "Tsukihime"
/// If nothing useful is found it falls back to the exe name.
fn guess_title(exe_path: &str) -> String {
    let mut parts = exe_path.rsplit('/').filter(|part| !part.is_empty());
    let file_name = parts.next().unwrap_or("");
    let exe_name = match file_name.len().checked_sub(4).and_then(|at| file_name.get(at..)) {
        Some(ext) if ext.eq_ignore_ascii_case(".exe") => &file_name[..file_name.len() - 4],
        _ => file_name,
    };
    if !is_generic(exe_name) {
        return exe_name.to_string();
    }
    for folder in parts.take(5) {
        if is_boundary(folder) {
            break;
        }
        if !is_generic(folder) {
            return folder.to_string();
        }
    }
    exe_name.to_string()
}

fn steam_title(app_id: u32, exe_path: &str) -> Option<String> {
    let root = exe_path.split("/steamapps/").next()?;
    let manifest = format!("{root}/steamapps/appmanifest_{app_id}.acf");
    let text = fs::read_to_string(manifest).ok()?;
    text.lines().find_map(|line| {
        let parts: Vec<&str> = line.split('"').collect();
        (parts.len() >= 4 && parts[1] == "name").then(|| parts[3].to_string())
    })
}

pub struct RunningGame {
    pub pid: u32,
    pub app_id: Option<u32>, // None for games not launched through Steam
    pub title: String,
    pub exe_path: String,
}

/// Decide whether one process is a game, from its environment and command line.
fn game_from_process(pid: u32, env: &[String], cmd: &[String]) -> Option<RunningGame> {
    let first = cmd.first()?;

    // Real Steam app ids fit in a u32. Non-Steam shortcuts get a bigger id: treat those as plain Wine games.
    let app_id = env_value(env, "SteamGameId").and_then(|id| id.parse::<u32>().ok());
    let runs_under_wine = env_value(env, "STEAM_COMPAT_DATA_PATH").is_some()
        || env_value(env, "WINEPREFIX").is_some()
        || env_value(env, "WINELOADERNOEXEC").is_some(); // set by wine for the processes it starts

    // Wine's own processes (services.exe, winedevice.exe, explorer.exe, …) live in C:\windows.
    if first.to_lowercase().replace('\\', "/").starts_with("c:/windows/") {
        return None;
    }

    let path = normalize(first, env);
    let lower = path.to_lowercase();
    if lower.contains("crashhandler") || lower.contains("crashpad") || lower.contains("unitycrash") {
        return None;
    }
    // Proton/Steam helper processes
    if path.contains("/Proton") || path.contains("/SteamLinuxRuntime") || path.contains("/Steamworks Shared") {
        return None;
    }

    let is_steam_game = app_id.is_some() && path.contains("/steamapps/common/"); // native or Proton
    let is_wine_game = runs_under_wine && lower.ends_with(".exe");
    if !is_steam_game && !is_wine_game {
        return None;
    }

    let title = app_id
        .and_then(|id| steam_title(id, &path))
        .unwrap_or_else(|| guess_title(&path));
    Some(RunningGame { pid, app_id, title, exe_path: path })
}

pub fn running_games() -> Vec<RunningGame> {
    let Ok(dir) = fs::read_dir("/proc") else { return vec![] };
    let mut out = Vec::new();
    for entry in dir.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let env = read_nul_list(format!("/proc/{pid}/environ"));
        let cmd = read_nul_list(format!("/proc/{pid}/cmdline"));
        out.extend(game_from_process(pid, &env, &cmd));
    }
    out
}

fn game_for(h: isize) -> Option<RunningGame> {
    running_games().into_iter().find(|g| g.pid as isize == h)
}

pub fn window_title(h: isize) -> String {
    game_for(h).map(|g| g.title).unwrap_or_default()
}

pub fn window_pid(h: isize) -> u32 {
    h as u32
}

pub fn is_window_visible(h: isize) -> bool {
    h > 0 && fs::metadata(format!("/proc/{h}")).is_ok()
}

/// mo focus info on wayland, pretend the running steam game is focused.
pub fn foreground_window() -> isize {
    running_games().first().map(|g| g.pid as isize).unwrap_or(0)
}

pub fn window_exe(h: isize) -> String {
    game_for(h).map(|g| g.exe_path).unwrap_or_default()
}

pub fn is_fullscreen(_h: isize) -> bool { false }
pub fn content_window(h: isize) -> isize { h }

pub fn list_top_level_windows() -> Vec<WindowInfo> {
    running_games()
        .into_iter()
        .map(|g| WindowInfo {
            hwnd: g.pid as isize,
            title: g.title,
            pid: g.pid,
            exe_path: g.exe_path,
            class_name: String::new(),
            area: 0,
        })
        .collect()
}

pub fn handle_of<R: tauri::Runtime>(_window: &tauri::WebviewWindow<R>) -> Option<isize> {
    None
}

// overlay/stacking helpers, no-ops for now (not possible on wayland).
pub fn make_no_activate(_h: isize) {}
pub fn ensure_topmost(_h: isize) -> bool { false }
pub fn stack_above(_h: isize, _under: isize) {}
pub fn under_desktop(_h: isize) -> bool { false }
pub fn hide_from_taskbar(_h: isize) {}
pub fn screen_colors(_points: &[(i32, i32)]) -> Option<Vec<[u8; 3]>> { None }
pub fn cursor_pos() -> Option<(i32, i32)> { None }

// placeholder geometry (x, y, right, bottom)
pub fn work_area() -> (i32, i32, i32, i32) { (0, 0, 1920, 1080) }
pub fn work_area_at(_x: i32, _y: i32) -> (i32, i32, i32, i32) { work_area() }
pub fn virtual_screen() -> (i32, i32, i32, i32) { (0, 0, 1920, 1080) }

#[cfg(test)]
mod tests {
    use super::guess_title;

    #[test]
    fn guesses_a_title_from_the_exe_then_the_folders() {
        let cases = [
            ("/home/user/Games/Tsukihime/Game/tsukihime.exe", "tsukihime"),
            ("/home/user/Games/Tsukihime/Game/Game.exe", "Tsukihime"),
            ("/home/user/Games/Foo/bin/start.exe", "Foo"),
            ("/home/user/Games/Foo/bin64/Launcher.exe", "Foo"),
            ("/home/user/Games/Foo/nw.exe", "Foo"),
            ("/home/user/Games/Foo/Game/Release/GAME.EXE", "Foo"),
            ("/home/user/.wine/drive_c/Games/Foo/game.exe", "Foo"),
            ("C:/Games/Tsukihime/Game/Game.exe", "Tsukihime"),
            ("/home/user/Games/素晴らしき日々/start.exe", "素晴らしき日々"),
            ("/games/Foo/nine_kokoiro.exe", "nine_kokoiro"),
        ];
        for (path, want) in cases {
            assert_eq!(guess_title(path), want, "path: {path}");
        }
    }

    #[test]
    fn stops_at_folders_that_only_hold_games() {
        assert_eq!(guess_title("/home/user/Games/game.exe"), "game");
        assert_eq!(guess_title("/home/user/.wine/drive_c/Game.exe"), "Game");
        assert_eq!(guess_title("/Deep/bin/bin/bin/bin/bin/Game.exe"), "Game");
        assert_eq!(guess_title(""), "");
    }
}