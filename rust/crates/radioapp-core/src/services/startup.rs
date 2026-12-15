//! Cross-platform OS auto-start on login:
//! - Windows 11: HKCU\Software\Microsoft\Windows\CurrentVersion\Run\RadioAppStudio
//! - Linux Debian: ~/.config/autostart/radioapp-studio.desktop

pub fn is_auto_start_enabled() -> bool {
    #[cfg(windows)]
    {
        windows_impl::is_enabled()
    }
    #[cfg(not(windows))]
    {
        linux_impl::is_enabled()
    }
}

pub fn set_auto_start_enabled(enable: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows_impl::set_enabled(enable)
    }
    #[cfg(not(windows))]
    {
        linux_impl::set_enabled(enable)
    }
}

#[cfg(not(windows))]
mod linux_impl {
    use std::fs;
    use std::path::PathBuf;

    fn desktop_path() -> Option<PathBuf> {
        dirs::config_dir().map(|c| c.join("autostart").join("radioapp-studio.desktop"))
    }

    pub fn is_enabled() -> bool {
        desktop_path().map(|p| p.exists()).unwrap_or(false)
    }

    pub fn set_enabled(enable: bool) -> Result<(), String> {
        let Some(path) = desktop_path() else {
            return Err("Could not locate ~/.config/autostart".to_string());
        };
        if enable {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("Failed creating autostart dir: {e}"))?;
            }
            let exe = std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| "/usr/bin/radioapp-studio".to_string());
            let content = format!(
                "[Desktop Entry]\nType=Application\nName=RadioApp Studio\nExec=\"{exe}\"\nX-GNOME-Autostart-enabled=true\n"
            );
            fs::write(&path, content).map_err(|e| format!("Failed writing autostart entry: {e}"))?;
        } else if path.exists() {
            let _ = fs::remove_file(&path);
        }
        Ok(())
    }
}

#[cfg(windows)]
mod windows_impl {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const VALUE_NAME: &str = "RadioAppStudio";

    pub fn is_enabled() -> bool {
        let key_w = to_wide(RUN_KEY);
        let val_w = to_wide(VALUE_NAME);
        let mut hkey: HKEY = ptr::null_mut();
        let status = unsafe {
            RegOpenKeyExW(HKEY_CURRENT_USER, key_w.as_ptr(), 0, KEY_READ, &mut hkey)
        };
        if status != 0 {
            return false;
        }
        let mut size: u32 = 0;
        let q = unsafe {
            RegQueryValueExW(
                hkey,
                val_w.as_ptr(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                &mut size,
            )
        };
        unsafe { RegCloseKey(hkey) };
        q == 0 && size > 2
    }

    pub fn set_enabled(enable: bool) -> Result<(), String> {
        let key_w = to_wide(RUN_KEY);
        let val_w = to_wide(VALUE_NAME);
        let mut hkey: HKEY = ptr::null_mut();
        let status = unsafe {
            RegOpenKeyExW(HKEY_CURRENT_USER, key_w.as_ptr(), 0, KEY_WRITE, &mut hkey)
        };
        if status != 0 {
            return Err(format!("Failed opening HKCU Run key (code {status})."));
        }
        let res = if enable {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Cannot resolve current exe: {e}"))?;
            let cmd = format!("\"{}\"", exe.display());
            let wide = to_wide(&cmd);
            let bytes = (wide.len() * 2) as u32;
            let s = unsafe {
                RegSetValueExW(
                    hkey,
                    val_w.as_ptr(),
                    0,
                    REG_SZ,
                    wide.as_ptr() as *const u8,
                    bytes,
                )
            };
            if s == 0 { Ok(()) } else { Err(format!("RegSetValueExW failed ({s})")) }
        } else {
            let _ = unsafe { RegDeleteValueW(hkey, val_w.as_ptr()) };
            Ok(())
        };
        unsafe { RegCloseKey(hkey) };
        res
    }
}
