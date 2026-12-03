#[cfg(windows)]
mod imp {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
    use winreg::RegKey;

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE_NAME: &str = "Shiori RPC";
    const VALUE_NAME_BEFORE_RENAME: &str = "VisualNovelRPC";

    pub fn is_enabled() -> bool {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(RUN_KEY, KEY_READ)
            .and_then(|key| key.get_value::<String, _>(VALUE_NAME))
            .is_ok()
    }
    
    fn wanted_command() -> Option<String> {
        let exe = std::env::current_exe().ok()?;
        Some(format!("\"{}\" --minimized", exe.display()))
    }
    
    fn carry_over_old_value() {
        let Ok(key) = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(RUN_KEY, KEY_READ | KEY_SET_VALUE)
        else {
            return;
        };
        if key.get_value::<String, _>(VALUE_NAME_BEFORE_RENAME).is_ok() {
            let _ = key.delete_value(VALUE_NAME_BEFORE_RENAME);
            let _ = set_enabled(true);
        }
    }
    
    pub fn refresh() {
        carry_over_old_value();
        let saved = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(RUN_KEY, KEY_READ)
            .and_then(|key| key.get_value::<String, _>(VALUE_NAME));
        if let (Ok(saved), Some(wanted)) = (saved, wanted_command()) {
            if saved != wanted {
                let _ = set_enabled(true);
            }
        }
    }

    pub fn set_enabled(enabled: bool) -> Result<(), String> {
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE)
            .map_err(|e| e.to_string())?;
    
        if enabled {
            let command = wanted_command().ok_or("can't find the app's location")?;
            return key
                .set_value(VALUE_NAME, &command)
                .map_err(|e| e.to_string());
        }
    
        match key.delete_value(VALUE_NAME) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::PathBuf;

    fn desktop_file() -> Option<PathBuf> {
        let base = std::env::var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|_| std::env::var("HOME").map(|h| PathBuf::from(h).join(".config")))
            .ok()?;
        Some(base.join("autostart").join("shiori-rpc.desktop"))
    }

    pub fn is_enabled() -> bool {
        desktop_file().is_some_and(|p| p.is_file())
    }

    pub fn refresh() {
        // re-write the entry if the app was moved, so autostart keeps pointing at the right exe
        if is_enabled() {
            let _ = set_enabled(true);
        }
    }

    pub fn set_enabled(enabled: bool) -> Result<(), String> {
        let path = desktop_file().ok_or("can't find the config folder")?;
        if !enabled {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Shiori RPC\nExec=\"{}\" --minimized\nX-GNOME-Autostart-enabled=true\n",
            exe.display()
        );
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(path, entry).map_err(|e| e.to_string())
    }
}

pub use imp::{is_enabled, refresh, set_enabled};