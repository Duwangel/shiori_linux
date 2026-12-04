use std::fs;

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

/// "Z:\home\me\.local\share\Steam\steamapps\common\Game\game.exe" -> unix path
fn normalize(p: &str) -> String {
    let p = p.replace('\\', "/");
    p.strip_prefix("Z:").or_else(|| p.strip_prefix("z:")).unwrap_or(&p).to_string()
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

pub struct SteamGame {
    pub pid: u32,
    pub app_id: u32,
    pub title: String,
    pub exe_path: String,
}

pub fn steam_games() -> Vec<SteamGame> {
    let Ok(dir) = fs::read_dir("/proc") else { return vec![] };
    let mut out = Vec::new();
    for entry in dir.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let env = read_nul_list(format!("/proc/{pid}/environ"));
        let Some(app_id) = env.iter().find_map(|v| v.strip_prefix("SteamGameId=")?.parse::<u32>().ok()) else { continue };
        let cmd = read_nul_list(format!("/proc/{pid}/cmdline"));
        let Some(first) = cmd.first() else { continue };
        let path = normalize(first);
        let lower = path.to_lowercase();
        if lower.contains("crashhandler") || lower.contains("crashpad") || lower.contains("unitycrash") {
            continue;
        }
        // only real game executables, not proton/wine helper processes
        if !path.contains("/steamapps/common/")
            || path.contains("/Proton")
            || path.contains("/SteamLinuxRuntime")
            || path.contains("/Steamworks Shared")
        {
            continue;
        }
        let title = steam_title(app_id, &path).unwrap_or_else(|| path.rsplit('/').next().unwrap_or("").to_string());
        out.push(SteamGame { pid, app_id, title, exe_path: path });
    }
    out
}

fn game_for(h: isize) -> Option<SteamGame> {
    steam_games().into_iter().find(|g| g.pid as isize == h)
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
    steam_games().first().map(|g| g.pid as isize).unwrap_or(0)
}

pub fn window_exe(h: isize) -> String {
    game_for(h).map(|g| g.exe_path).unwrap_or_default()
}

pub fn is_fullscreen(_h: isize) -> bool { false }
pub fn content_window(h: isize) -> isize { h }

pub fn list_top_level_windows() -> Vec<WindowInfo> {
    steam_games()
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