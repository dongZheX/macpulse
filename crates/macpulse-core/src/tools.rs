use serde::{Deserialize, Serialize};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolboxState {
    /// True if `pmset -g` reports `SleepDisabled 1` (stays awake even with lid closed).
    pub lid_sleep_disabled: bool,
    /// True if Finder shows hidden dotfiles (`AppleShowAllFiles`).
    pub show_hidden_files: bool,
    /// True if Desktop icons are currently visible (`CreateDesktop`, defaults to true).
    pub show_desktop_icons: bool,
    /// Current macOS screenshot format (`png`, `jpg`, `webp`, etc.).
    pub screenshot_format: String,
    /// True if window screenshot drop-shadows are disabled (`disable-shadow`).
    pub screenshot_no_shadow: bool,
}

/// Read `pmset -g` to check whether `SleepDisabled` is currently `1` (no admin needed).
pub fn is_lid_sleep_disabled() -> bool {
    let Ok(out) = Command::new("/usr/bin/pmset").arg("-g").output() else {
        return false;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("SleepDisabled") {
            return rest.trim().starts_with('1');
        }
    }
    false
}

fn read_defaults_bool(domain: &str, key: &str, default_val: bool) -> bool {
    let Ok(out) = Command::new("/usr/bin/defaults")
        .args(["read", domain, key])
        .output()
    else {
        return default_val;
    };
    if !out.status.success() {
        return default_val;
    }
    let val = String::from_utf8_lossy(&out.stdout).trim().to_ascii_lowercase();
    match val.as_str() {
        "1" | "true" | "yes" => true,
        "0" | "false" | "no" => false,
        _ => default_val,
    }
}

fn read_defaults_string(domain: &str, key: &str, default_val: &str) -> String {
    let Ok(out) = Command::new("/usr/bin/defaults")
        .args(["read", domain, key])
        .output()
    else {
        return default_val.to_string();
    };
    if !out.status.success() {
        return default_val.to_string();
    }
    let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if val.is_empty() {
        default_val.to_string()
    } else {
        val.to_ascii_lowercase()
    }
}

pub fn get_toolbox_state() -> ToolboxState {
    ToolboxState {
        lid_sleep_disabled: is_lid_sleep_disabled(),
        show_hidden_files: read_defaults_bool("com.apple.finder", "AppleShowAllFiles", false),
        show_desktop_icons: read_defaults_bool("com.apple.finder", "CreateDesktop", true),
        screenshot_format: read_defaults_string("com.apple.screencapture", "type", "png"),
        screenshot_no_shadow: read_defaults_bool(
            "com.apple.screencapture",
            "disable-shadow",
            false,
        ),
    }
}

/// Run a privileged macOS command using the official native macOS authorization dialog (Touch ID / password).
fn run_with_macos_admin_prompt(shell_cmd: &str) -> Result<(), String> {
    let script = format!("do shell script \"{shell_cmd}\" with administrator privileges");
    let out = Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .output()
        .map_err(|e| format!("无法拉起 macOS 管理员授权框: {e}"))?;

    if out.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if stderr.contains("-128") || stderr.to_ascii_lowercase().contains("cancel") {
            Err("已取消管理员授权".to_string())
        } else {
            Err(if stderr.is_empty() {
                "管理员命令执行失败".to_string()
            } else {
                stderr
            })
        }
    }
}

/// Enable or disable Closed-Lid Awake (`pmset -a disablesleep 1|0`) via native macOS Touch ID/admin prompt.
pub fn set_lid_sleep_disabled(disable_sleep: bool) -> Result<bool, String> {
    let flag = if disable_sleep { "1" } else { "0" };
    run_with_macos_admin_prompt(&format!("/usr/bin/pmset -a disablesleep {flag}"))?;
    Ok(is_lid_sleep_disabled())
}

/// Immediately put the display to sleep while keeping the Mac & background jobs running.
pub fn sleep_display_now() -> Result<(), String> {
    let out = Command::new("/usr/bin/pmset")
        .arg("displaysleepnow")
        .output()
        .map_err(|e| format!("息屏失败: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Toggle Finder hidden dotfiles visibility and restart Finder.
pub fn set_show_hidden_files(show: bool) -> Result<bool, String> {
    let val = if show { "true" } else { "false" };
    let st = Command::new("/usr/bin/defaults")
        .args(["write", "com.apple.finder", "AppleShowAllFiles", "-bool", val])
        .status()
        .map_err(|e| format!("修改 Finder 设置失败: {e}"))?;
    if !st.success() {
        return Err("写入 AppleShowAllFiles 失败".to_string());
    }
    let _ = Command::new("/usr/bin/killall").arg("Finder").status();
    Ok(show)
}

/// Toggle Desktop icon visibility (Presentation / Clean Desktop mode) and restart Finder.
pub fn set_show_desktop_icons(show: bool) -> Result<bool, String> {
    let val = if show { "true" } else { "false" };
    let st = Command::new("/usr/bin/defaults")
        .args(["write", "com.apple.finder", "CreateDesktop", "-bool", val])
        .status()
        .map_err(|e| format!("修改桌面设置失败: {e}"))?;
    if !st.success() {
        return Err("写入 CreateDesktop 失败".to_string());
    }
    let _ = Command::new("/usr/bin/killall").arg("Finder").status();
    Ok(show)
}

/// Set macOS screenshot image format (`png`, `jpg`, `webp`).
pub fn set_screenshot_format(fmt: &str) -> Result<String, String> {
    let clean = match fmt.to_ascii_lowercase().as_str() {
        "png" => "png",
        "jpg" | "jpeg" => "jpg",
        "webp" => "webp",
        _ => return Err("仅支持 png / jpg / webp 格式".to_string()),
    };
    let st = Command::new("/usr/bin/defaults")
        .args(["write", "com.apple.screencapture", "type", clean])
        .status()
        .map_err(|e| format!("修改截图格式失败: {e}"))?;
    if !st.success() {
        return Err("写入截图格式失败".to_string());
    }
    let _ = Command::new("/usr/bin/killall").arg("SystemUIServer").status();
    Ok(clean.to_string())
}

/// Toggle window screenshot drop-shadow removal (`disable-shadow`).
pub fn set_screenshot_no_shadow(disable_shadow: bool) -> Result<bool, String> {
    let val = if disable_shadow { "true" } else { "false" };
    let st = Command::new("/usr/bin/defaults")
        .args([
            "write",
            "com.apple.screencapture",
            "disable-shadow",
            "-bool",
            val,
        ])
        .status()
        .map_err(|e| format!("修改截图阴影失败: {e}"))?;
    if !st.success() {
        return Err("写入截图阴影设置失败".to_string());
    }
    let _ = Command::new("/usr/bin/killall").arg("SystemUIServer").status();
    Ok(disable_shadow)
}

/// Clear the macOS pasteboard immediately (privacy wipe).
pub fn clear_clipboard() -> Result<(), String> {
    let mut child = Command::new("/usr/bin/pbcopy")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("清空剪贴板失败: {e}"))?;
    drop(child.stdin.take());
    let st = child.wait().map_err(|e| format!("清空剪贴板失败: {e}"))?;
    if st.success() {
        Ok(())
    } else {
        Err("pbcopy 返回非零状态".to_string())
    }
}

/// Flush macOS DNS cache (`dscacheutil -flushcache` + `mDNSResponder` reload via native admin prompt).
pub fn flush_dns_cache() -> Result<(), String> {
    run_with_macos_admin_prompt(
        "/usr/bin/dscacheutil -flushcache && /usr/bin/killall -HUP mDNSResponder",
    )
}
