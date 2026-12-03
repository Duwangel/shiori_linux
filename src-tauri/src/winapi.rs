use std::ffi::c_void;

use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetDC, GetPixel, ReleaseDC, CLR_INVALID,
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetClientRect, GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindow,
    GetWindowRect,
    GetWindowLongW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindow,
    IsWindowVisible, SetWindowLongW, SystemParametersInfoW, GWL_EXSTYLE, GWL_STYLE, GW_OWNER, WS_CAPTION,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SPI_GETWORKAREA,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, SetWindowPos, GW_HWNDPREV, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, WS_EX_TOPMOST,
};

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
        self.exe_path.rsplit('\\').next().unwrap_or("")
    }
}

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut c_void)
}

pub fn handle_of<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) -> Option<isize> {
    window.hwnd().ok().map(|h| h.0 as isize)
}

pub fn window_title(h: isize) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd(h));
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(hwnd(h), &mut buf);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

fn class_name(h: isize) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(hwnd(h), &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

pub fn window_pid(h: isize) -> u32 {
    if h == 0 {
        return 0;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd(h), Some(&mut pid)) };
    pid
}

fn process_image_path(pid: u32) -> String {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = vec![0u16; 32768];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok {
            String::from_utf16_lossy(&buf[..size as usize])
        } else {
            String::new()
        }
    }
}

pub fn is_window_visible(h: isize) -> bool {
    unsafe { IsWindow(Some(hwnd(h))).as_bool() && IsWindowVisible(hwnd(h)).as_bool() }
}

pub fn foreground_window() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

pub fn window_exe(h: isize) -> String {
    match window_pid(h) {
        0 => String::new(),
        pid => process_image_path(pid),
    }
}

pub fn is_fullscreen(h: isize) -> bool {
    if h == 0 || matches!(class_name(h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
        return false;
    }
    let style = unsafe { GetWindowLongW(hwnd(h), GWL_STYLE) } as u32;
    if style & WS_CAPTION.0 == WS_CAPTION.0 {
        return false;
    }
    let mut rect = RECT::default();
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let found = unsafe {
        GetWindowRect(hwnd(h), &mut rect).is_ok()
            && GetMonitorInfoW(MonitorFromWindow(hwnd(h), MONITOR_DEFAULTTONEAREST), &mut info).as_bool()
    };
    let screen = info.rcMonitor;
    found
        && rect.left <= screen.left
        && rect.top <= screen.top
        && rect.right >= screen.right
        && rect.bottom >= screen.bottom
}

unsafe fn stands_alone(owner: HWND) -> bool {
    let mut rect = RECT::default();
    let sized = GetWindowRect(owner, &mut rect).is_ok() && rect.right - rect.left > 1 && rect.bottom - rect.top > 1;
    IsWindowVisible(owner).as_bool() && sized && GetWindowLongW(owner, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0
}

unsafe extern "system" fn collect(h: HWND, lparam: LPARAM) -> BOOL {
    let out = &mut *(lparam.0 as *mut Vec<isize>);
    if !IsWindowVisible(h).as_bool() {
        return true.into();
    }
    if GetWindow(h, GW_OWNER).is_ok_and(|o| !o.0.is_null() && stands_alone(o)) {
        return true.into();
    }
    if GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
        return true.into();
    }
    out.push(h.0 as isize);
    true.into()
}

unsafe extern "system" fn collect_visible(h: HWND, lparam: LPARAM) -> BOOL {
    let out = &mut *(lparam.0 as *mut Vec<isize>);
    if IsWindowVisible(h).as_bool() {
        out.push(h.0 as isize);
    }
    true.into()
}

pub fn content_window(h: isize) -> isize {
    if client_area(h) >= 64 * 64 {
        return h;
    }
    let pid = window_pid(h);
    let mut handles: Vec<isize> = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(collect_visible),
            LPARAM(&mut handles as *mut Vec<isize> as isize),
        );
    }
    handles
        .into_iter()
        .filter(|&w| window_pid(w) == pid)
        .max_by_key(|&w| client_area(w))
        .filter(|&w| client_area(w) > client_area(h))
        .unwrap_or(h)
}

fn client_area(h: isize) -> i64 {
    let mut rect = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd(h), &mut rect);
    }
    i64::from(rect.right - rect.left).max(0) * i64::from(rect.bottom - rect.top).max(0)
}

pub fn list_top_level_windows() -> Vec<WindowInfo> {
    let mut handles: Vec<isize> = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(collect),
            LPARAM(&mut handles as *mut Vec<isize> as isize),
        );
    }
    let own_pid = std::process::id();
    let mut out = Vec::new();
    for h in handles {
        let pid = window_pid(h);
        if pid == own_pid {
            continue;
        }

        let title = window_title(h);
        if title.trim().is_empty() {
            continue;
        }
        out.push(WindowInfo {
            hwnd: h,
            title,
            pid,
            exe_path: process_image_path(pid),
            class_name: class_name(h),
            area: client_area(h),
        });
    }
    out
}

fn change_ex_style(h: isize, add: u32) {
    unsafe {
        let style = GetWindowLongW(hwnd(h), GWL_EXSTYLE) as u32;
        let style = (style & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0 | add;
        SetWindowLongW(hwnd(h), GWL_EXSTYLE, style as i32);
    }
}

pub fn make_no_activate(h: isize) {
    change_ex_style(h, WS_EX_NOACTIVATE.0);
}

fn is_topmost(h: HWND) -> bool {
    unsafe { GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 }
}

fn put_after(h: HWND, after: HWND) {
    unsafe {
        let _ = SetWindowPos(h, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    }
}

pub fn ensure_topmost(h: isize) -> bool {
    let window = HWND(h as *mut c_void);
    if is_topmost(window) {
        return false;
    }
    put_after(window, HWND_TOPMOST);
    true
}

pub fn stack_above(h: isize, under: isize) {
    let (window, under) = (HWND(h as *mut c_void), HWND(under as *mut c_void));
    if is_topmost(under) {
        put_after(window, HWND_TOPMOST);
        return;
    }
    if is_topmost(window) {
        put_after(window, HWND_NOTOPMOST);
    }
    let above = unsafe { GetWindow(under, GW_HWNDPREV) };
    match above {
        Ok(above) if above == window => {}
        Ok(above) if !above.0.is_null() && !is_topmost(above) => put_after(window, above),
        _ => put_after(window, HWND_TOP),
    }
}

fn is_desktop(h: isize) -> bool {
    match class_name(h).as_str() {
        "Progman" => true,
        "WorkerW" => unsafe { FindWindowExW(Some(hwnd(h)), None, windows::core::w!("SHELLDLL_DefView"), None) }
            .is_ok_and(|child| !child.0.is_null()),
        _ => false,
    }
}

pub fn under_desktop(h: isize) -> bool {
    let mut current = hwnd(h);
    for _ in 0..2000 {
        match unsafe { GetWindow(current, GW_HWNDPREV) } {
            Ok(above) if !above.0.is_null() => {
                if unsafe { IsWindowVisible(above) }.as_bool() && is_desktop(above.0 as isize) {
                    return true;
                }
                current = above;
            }
            _ => return false,
        }
    }
    false
}

pub fn screen_colors(points: &[(i32, i32)]) -> Option<Vec<[u8; 3]>> {
    unsafe {
        let dc = GetDC(None);
        if dc.is_invalid() {
            return None;
        }
        let mut out = Vec::with_capacity(points.len());
        for &(x, y) in points {
            let color = GetPixel(dc, x, y);
            if color.0 == CLR_INVALID {
                ReleaseDC(None, dc);
                return None;
            }
            out.push([(color.0 & 0xff) as u8, ((color.0 >> 8) & 0xff) as u8, ((color.0 >> 16) & 0xff) as u8]);
        }
        ReleaseDC(None, dc);
        Some(out)
    }
}

pub fn hide_from_taskbar(h: isize) {
    change_ex_style(h, 0);
}

pub fn work_area() -> (i32, i32, i32, i32) {
    let mut rect = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut rect as *mut RECT as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    (rect.left, rect.top, rect.right, rect.bottom)
}

pub fn work_area_at(x: i32, y: i32) -> (i32, i32, i32, i32) {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let found = unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info).as_bool()
    };
    if !found {
        return work_area();
    }
    let rect = info.rcWork;
    (rect.left, rect.top, rect.right, rect.bottom)
}

pub fn virtual_screen() -> (i32, i32, i32, i32) {
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

pub fn cursor_pos() -> Option<(i32, i32)> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point).ok()? };
    Some((point.x, point.y))
}
