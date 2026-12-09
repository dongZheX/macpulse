use crate::disk::home_dir;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupScope {
    UserAgent,
    SystemAgent,
    SystemDaemon,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartupItem {
    pub id: String,
    pub label: String,
    pub name: String,
    pub plist_path: String,
    pub program: Option<String>,
    pub scope: StartupScope,
    pub run_at_load: bool,
    pub keep_alive: bool,
    pub disabled: bool,
    pub loaded: bool,
    pub pid: Option<u32>,
    /// True if the referenced executable no longer exists on disk (orphaned leftover agent!).
    pub is_orphan: bool,
    pub can_manage: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartupScanResult {
    pub items: Vec<StartupItem>,
    pub orphan_count: usize,
    pub running_count: usize,
    pub elapsed_ms: u64,
}

fn read_plist_xml(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    if bytes.starts_with(b"<?xml") || bytes.starts_with(b"<!DOCTYPE") {
        return String::from_utf8(bytes).ok();
    }
    let out = Command::new("/usr/bin/plutil")
        .args(["-convert", "xml1", "-o", "-"])
        .arg(path)
        .output()
        .ok()?;
    if out.status.success() {
        String::from_utf8(out.stdout).ok()
    } else {
        None
    }
}

fn plist_string(xml: &str, key: &str) -> Option<String> {
    let needle = format!("<key>{key}</key>");
    let start = xml.find(&needle)? + needle.len();
    let rest = &xml[start..];
    let str_open = rest.find("<string>")?;
    if let Some(next_key) = rest.find("<key>")
        && next_key < str_open
    {
        return None;
    }
    let val_start = str_open + "<string>".len();
    let val_end = rest[val_start..].find("</string>")?;
    let val = rest[val_start..val_start + val_end].trim();
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

fn plist_first_array_string(xml: &str, key: &str) -> Option<String> {
    let needle = format!("<key>{key}</key>");
    let start = xml.find(&needle)? + needle.len();
    let rest = &xml[start..];
    let arr_open = rest.find("<array>")?;
    if let Some(next_key) = rest.find("<key>")
        && next_key < arr_open
    {
        return None;
    }
    let inside = &rest[arr_open + "<array>".len()..];
    let arr_end = inside.find("</array>")?;
    let block = &inside[..arr_end];
    let str_open = block.find("<string>")?;
    let val_start = str_open + "<string>".len();
    let val_end = block[val_start..].find("</string>")?;
    let val = block[val_start..val_start + val_end].trim();
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

fn plist_bool(xml: &str, key: &str) -> Option<bool> {
    let needle = format!("<key>{key}</key>");
    let start = xml.find(&needle)? + needle.len();
    let rest = xml[start..].trim_start();
    if rest.starts_with("<true/>") {
        Some(true)
    } else if rest.starts_with("<false/>") {
        Some(false)
    } else {
        None
    }
}

/// Read `launchctl list` to map active service labels -> optional PID.
fn loaded_launchctl_services() -> HashMap<String, Option<u32>> {
    let mut map = HashMap::new();
    let Ok(out) = Command::new("/bin/launchctl").arg("list").output() else {
        return map;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines().skip(1) {
        let mut parts = line.split_whitespace();
        let Some(pid_col) = parts.next() else { continue };
        let Some(_status_col) = parts.next() else { continue };
        let Some(label) = parts.next() else { continue };
        let pid = pid_col.parse::<u32>().ok();
        map.insert(label.to_string(), pid);
    }
    map
}

fn friendly_name_from_label(label: &str) -> String {
    let stripped = label
        .trim_end_matches(".plist")
        .trim_start_matches("com.")
        .trim_start_matches("org.")
        .trim_start_matches("net.")
        .trim_start_matches("io.");
    stripped.to_string()
}

/// Scan user and system LaunchAgents / LaunchDaemons (excluding Apple `/System/Library`).
pub fn list_startup_items() -> StartupScanResult {
    let start = Instant::now();
    let home = home_dir();
    let loaded_map = loaded_launchctl_services();

    let dirs: [(StartupScope, PathBuf, bool); 3] = [
        (StartupScope::UserAgent, home.join("Library/LaunchAgents"), true),
        (StartupScope::SystemAgent, PathBuf::from("/Library/LaunchAgents"), false),
        (StartupScope::SystemDaemon, PathBuf::from("/Library/LaunchDaemons"), false),
    ];

    let mut items = Vec::new();
    for (scope, dir, can_manage) in dirs {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("plist") {
                continue;
            }
            let file_stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if file_stem.starts_with("com.apple.") {
                continue;
            }

            let xml = read_plist_xml(&p).unwrap_or_default();
            let label = plist_string(&xml, "Label").unwrap_or_else(|| file_stem.clone());
            let program = plist_string(&xml, "Program")
                .or_else(|| plist_first_array_string(&xml, "ProgramArguments"));
            let run_at_load = plist_bool(&xml, "RunAtLoad").unwrap_or(false);
            let keep_alive = plist_bool(&xml, "KeepAlive").unwrap_or(false);
            let disabled = plist_bool(&xml, "Disabled").unwrap_or(false);

            let (loaded, pid) = match loaded_map.get(&label) {
                Some(&p_opt) => (true, p_opt),
                None => (false, None),
            };

            let is_orphan = program
                .as_deref()
                .is_some_and(|prog| prog.starts_with('/') && !Path::new(prog).exists());

            let path_str = p.to_string_lossy().to_string();
            items.push(StartupItem {
                id: path_str.clone(),
                name: friendly_name_from_label(&label),
                label,
                plist_path: path_str,
                program,
                scope,
                run_at_load,
                keep_alive,
                disabled,
                loaded,
                pid,
                is_orphan,
                can_manage,
            });
        }
    }

    // Sort: orphans first, then running/loaded, then user agents before system daemons
    items.sort_by(|a, b| {
        b.is_orphan
            .cmp(&a.is_orphan)
            .then_with(|| b.pid.is_some().cmp(&a.pid.is_some()))
            .then_with(|| b.can_manage.cmp(&a.can_manage))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });

    let orphan_count = items.iter().filter(|i| i.is_orphan).count();
    let running_count = items.iter().filter(|i| i.pid.is_some()).count();

    StartupScanResult {
        items,
        orphan_count,
        running_count,
        elapsed_ms: start.elapsed().as_millis() as u64,
    }
}

fn validate_user_launch_agent(raw: &str) -> Result<PathBuf, String> {
    let canonical = fs::canonicalize(Path::new(raw))
        .map_err(|e| format!("找不到自启项 plist: {e}"))?;
    let expected_dir = fs::canonicalize(home_dir().join("Library/LaunchAgents"))
        .unwrap_or_else(|_| home_dir().join("Library/LaunchAgents"));
    if !canonical.starts_with(&expected_dir)
        || canonical.extension().and_then(|e| e.to_str()) != Some("plist")
    {
        return Err("为安全起见，仅支持直接管理 ~/Library/LaunchAgents 下的用户自启项".to_string());
    }
    Ok(canonical)
}

/// Enable or disable a user LaunchAgent cleanly via `launchctl` + plist `Disabled` flag.
pub fn set_user_startup_enabled(plist_path: &str, enable: bool) -> Result<(), String> {
    let canonical = validate_user_launch_agent(plist_path)?;
    // SAFETY: `libc::getuid` is always safe on POSIX.
    let uid = unsafe { libc::getuid() };
    let domain = format!("gui/{uid}");

    let disabled_val = if enable { "false" } else { "true" };
    let _ = Command::new("/usr/bin/plutil")
        .args(["-replace", "Disabled", "-bool", disabled_val])
        .arg(&canonical)
        .output();

    if enable {
        let _ = Command::new("/bin/launchctl")
            .args(["bootstrap", &domain])
            .arg(&canonical)
            .output();
    } else {
        let _ = Command::new("/bin/launchctl")
            .args(["bootout", &domain])
            .arg(&canonical)
            .output();
    }

    Ok(())
}

/// Unload and safely move a user LaunchAgent plist to macOS Trash.
pub fn trash_user_startup_item(plist_path: &str) -> Result<(), String> {
    let canonical = validate_user_launch_agent(plist_path)?;
    // SAFETY: `libc::getuid` is always safe on POSIX.
    let uid = unsafe { libc::getuid() };
    let domain = format!("gui/{uid}");
    let _ = Command::new("/bin/launchctl")
        .args(["bootout", &domain])
        .arg(&canonical)
        .output();

    let out = Command::new("/usr/bin/trash")
        .arg(&canonical)
        .output()
        .map_err(|e| format!("无法移入废纸篓: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_launch_agent_plist_fields() {
        let xml = r#"<?xml version="1.0"?>
        <plist><dict>
            <key>Label</key>
            <string>com.example.helper</string>
            <key>ProgramArguments</key>
            <array>
                <string>/Applications/Example.app/Contents/MacOS/helper</string>
                <string>--daemon</string>
            </array>
            <key>RunAtLoad</key>
            <true/>
            <key>Disabled</key>
            <false/>
        </dict></plist>"#;
        assert_eq!(plist_string(xml, "Label"), Some("com.example.helper".into()));
        assert_eq!(
            plist_first_array_string(xml, "ProgramArguments"),
            Some("/Applications/Example.app/Contents/MacOS/helper".into())
        );
        assert_eq!(plist_bool(xml, "RunAtLoad"), Some(true));
        assert_eq!(plist_bool(xml, "Disabled"), Some(false));
    }
}
