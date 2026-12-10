use crate::disk::home_dir;
use crate::process::extract_app_bundle;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupScope {
    LoginItem,
    UserAgent,
    SystemAgent,
    SystemDaemon,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupKind {
    /// macOS GUI Login Item (launches app on user login).
    LoginApp,
    /// Background helper / updater tied to an `.app` bundle.
    AppHelper,
    /// Homebrew / CLI developer background service (postgres, redis, ollama, etc.).
    DevService,
    /// System-wide LaunchDaemon / privileged background service.
    SystemDaemon,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartupItem {
    pub id: String,
    pub label: String,
    pub name: String,
    pub app_name: Option<String>,
    pub plist_path: String,
    pub program: Option<String>,
    pub scope: StartupScope,
    pub kind: StartupKind,
    pub run_at_load: bool,
    pub keep_alive: bool,
    pub disabled: bool,
    pub loaded: bool,
    pub pid: Option<u32>,
    /// True if the referenced executable no longer exists on disk (orphaned leftover agent!).
    pub is_orphan: bool,
    pub can_manage: bool,
    pub requires_admin: bool,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartupScanResult {
    pub items: Vec<StartupItem>,
    pub app_count: usize,
    pub daemon_count: usize,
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
        .trim_start_matches("homebrew.mxcl.")
        .trim_start_matches("com.")
        .trim_start_matches("org.")
        .trim_start_matches("net.")
        .trim_start_matches("io.");
    stripped.to_string()
}

fn classify_launch_item(
    scope: StartupScope,
    label: &str,
    program: Option<&str>,
) -> (StartupKind, Option<String>, String) {
    let lower_label = label.to_ascii_lowercase();
    let lower_prog = program.unwrap_or("").to_ascii_lowercase();

    // 1) Linked to an `.app` bundle -> App Background Helper
    if let Some(prog) = program
        && let Some((app_name, _)) = extract_app_bundle(Path::new(prog))
    {
        let desc = match scope {
            StartupScope::SystemDaemon => {
                format!("「{app_name}」的系统级特权后台助手（修改需管理员密码）")
            }
            StartupScope::SystemAgent => {
                format!("「{app_name}」面向所有用户的后台助手/更新程序（修改需管理员密码）")
            }
            _ => format!("「{app_name}」的随开机启动后台助手/托盘服务，可随时安全开关"),
        };
        return (StartupKind::AppHelper, Some(app_name), desc);
    }

    // 2) Homebrew or known developer service
    if lower_label.starts_with("homebrew.")
        || lower_prog.contains("/opt/homebrew/")
        || lower_prog.contains("/usr/local/opt/")
        || lower_prog.contains("ollama")
        || lower_prog.contains("postgres")
        || lower_prog.contains("redis")
        || lower_prog.contains("nginx")
        || lower_prog.contains("mysql")
        || lower_prog.contains("mongo")
        || lower_prog.contains("caddy")
        || lower_prog.contains("colima")
    {
        return (
            StartupKind::DevService,
            None,
            "本地开发 / Homebrew 后台服务，不需要时可关闭以省电省内存".to_string(),
        );
    }

    // 3) System-wide LaunchDaemon
    if scope == StartupScope::SystemDaemon {
        return (
            StartupKind::SystemDaemon,
            None,
            "系统级后台守护进程（root 权限常驻），多为驱动、VPN、安全软件或系统插件，禁用前请确认用途"
                .to_string(),
        );
    }

    // 4) Other third-party agent
    if scope == StartupScope::SystemAgent {
        return (
            StartupKind::SystemDaemon,
            None,
            "全局用户级后台代理，通常随第三方软件安装（修改需管理员授权）".to_string(),
        );
    }

    (
        StartupKind::AppHelper,
        None,
        "当前用户的开机后台任务，可安全禁用或调整 RunAtLoad / KeepAlive".to_string(),
    )
}

/// Query macOS user Login Items via `osascript` (non-invasive, fails silently if Automation denied).
fn list_macos_login_items() -> Vec<StartupItem> {
    let script = r#"tell application "System Events"
        set outList to ""
        repeat with li in every login item
            set liName to name of li
            set liPath to path of li
            set liHidden to hidden of li
            set outList to outList & liName & "|||" & liPath & "|||" & (liHidden as text) & linefeed
        end repeat
        return outList
    end tell"#;

    let Ok(out) = Command::new("/usr/bin/osascript")
        .args(["-e", script])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }

    let text = String::from_utf8_lossy(&out.stdout);
    let mut items = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parts: Vec<&str> = trimmed.split("|||").collect();
        if parts.len() < 2 {
            continue;
        }
        let name = parts[0].trim().to_string();
        let path = parts[1].trim().to_string();
        if name.is_empty() {
            continue;
        }
        let is_orphan = !path.is_empty() && !Path::new(&path).exists();
        items.push(StartupItem {
            id: format!("login-item:{name}"),
            label: format!("loginitem.{name}"),
            name: name.clone(),
            app_name: Some(name.clone()),
            plist_path: path.clone(),
            program: if path.is_empty() { None } else { Some(path) },
            scope: StartupScope::LoginItem,
            kind: StartupKind::LoginApp,
            run_at_load: true,
            keep_alive: false,
            disabled: false,
            loaded: true,
            pid: None,
            is_orphan,
            can_manage: true,
            requires_admin: false,
            description: "macOS 登录自启应用（系统设置 → 通用 → 登录项），登录桌面后自动打开".to_string(),
        });
    }
    items
}

/// Scan user Login Items + LaunchAgents / LaunchDaemons (excluding Apple `/System/Library`).
pub fn list_startup_items() -> StartupScanResult {
    let start = Instant::now();
    let home = home_dir();
    let loaded_map = loaded_launchctl_services();

    let mut items = list_macos_login_items();

    let dirs: [(StartupScope, PathBuf, bool); 3] = [
        (StartupScope::UserAgent, home.join("Library/LaunchAgents"), false),
        (StartupScope::SystemAgent, PathBuf::from("/Library/LaunchAgents"), true),
        (StartupScope::SystemDaemon, PathBuf::from("/Library/LaunchDaemons"), true),
    ];

    for (scope, dir, requires_admin) in dirs {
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

            let (kind, app_name, description) =
                classify_launch_item(scope, &label, program.as_deref());

            let display_name = match &app_name {
                Some(app) => format!("{app} ({})", friendly_name_from_label(&label)),
                None => friendly_name_from_label(&label),
            };

            let path_str = p.to_string_lossy().to_string();
            items.push(StartupItem {
                id: path_str.clone(),
                name: display_name,
                app_name,
                label,
                plist_path: path_str,
                program,
                scope,
                kind,
                run_at_load,
                keep_alive,
                disabled,
                loaded,
                pid,
                is_orphan,
                can_manage: true,
                requires_admin,
                description,
            });
        }
    }

    // Sort: orphans first, then login apps & running items, then alphabetical
    items.sort_by(|a, b| {
        b.is_orphan
            .cmp(&a.is_orphan)
            .then_with(|| (a.kind == StartupKind::LoginApp).cmp(&(b.kind == StartupKind::LoginApp)).reverse())
            .then_with(|| b.pid.is_some().cmp(&a.pid.is_some()))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });

    let app_count = items
        .iter()
        .filter(|i| matches!(i.kind, StartupKind::LoginApp | StartupKind::AppHelper))
        .count();
    let daemon_count = items
        .iter()
        .filter(|i| matches!(i.kind, StartupKind::SystemDaemon | StartupKind::DevService))
        .count();
    let orphan_count = items.iter().filter(|i| i.is_orphan).count();
    let running_count = items.iter().filter(|i| i.pid.is_some()).count();

    StartupScanResult {
        items,
        app_count,
        daemon_count,
        orphan_count,
        running_count,
        elapsed_ms: start.elapsed().as_millis() as u64,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValidatedScope {
    UserAgent,
    SystemAgent,
    SystemDaemon,
}

fn validate_plist_target(raw: &str) -> Result<(PathBuf, ValidatedScope), String> {
    let canonical = fs::canonicalize(Path::new(raw))
        .map_err(|e| format!("找不到自启项 plist: {e}"))?;
    if canonical.extension().and_then(|e| e.to_str()) != Some("plist") {
        return Err("仅支持管理 .plist 启动配置文件".to_string());
    }
    if canonical
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("com.apple."))
    {
        return Err("为防止系统异常，已拒绝修改 Apple 原生 com.apple.* 启动项".to_string());
    }
    if canonical.starts_with("/System") {
        return Err("禁止修改 /System 受保护启动项".to_string());
    }

    let user_dir = fs::canonicalize(home_dir().join("Library/LaunchAgents"))
        .unwrap_or_else(|_| home_dir().join("Library/LaunchAgents"));
    let sys_agents = fs::canonicalize("/Library/LaunchAgents")
        .unwrap_or_else(|_| PathBuf::from("/Library/LaunchAgents"));
    let sys_daemons = fs::canonicalize("/Library/LaunchDaemons")
        .unwrap_or_else(|_| PathBuf::from("/Library/LaunchDaemons"));

    if canonical.starts_with(&user_dir) {
        Ok((canonical, ValidatedScope::UserAgent))
    } else if canonical.starts_with(&sys_agents) {
        Ok((canonical, ValidatedScope::SystemAgent))
    } else if canonical.starts_with(&sys_daemons) {
        Ok((canonical, ValidatedScope::SystemDaemon))
    } else {
        Err("仅支持管理 ~/Library/LaunchAgents 或 /Library/LaunchAgents|LaunchDaemons 下的第三方启动项".to_string())
    }
}

fn shell_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn run_admin_shell(shell_cmd: &str) -> Result<(), String> {
    let escaped = shell_cmd.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!("do shell script \"{escaped}\" with administrator privileges");
    let out = Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .output()
        .map_err(|e| format!("无法拉起管理员授权框: {e}"))?;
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

/// Enable or disable a user or system LaunchAgent/LaunchDaemon cleanly via `plutil` + `launchctl`.
pub fn set_user_startup_enabled(plist_path: &str, enable: bool) -> Result<(), String> {
    let (canonical, scope) = validate_plist_target(plist_path)?;
    // SAFETY: `libc::getuid` is always safe on POSIX.
    let uid = unsafe { libc::getuid() };
    let disabled_val = if enable { "false" } else { "true" };

    match scope {
        ValidatedScope::UserAgent => {
            let domain = format!("gui/{uid}");
            let _ = Command::new("/usr/bin/plutil")
                .args(["-replace", "Disabled", "-bool", disabled_val])
                .arg(&canonical)
                .output();
            let sub = if enable { "bootstrap" } else { "bootout" };
            let _ = Command::new("/bin/launchctl")
                .args([sub, &domain])
                .arg(&canonical)
                .output();
            Ok(())
        }
        ValidatedScope::SystemAgent | ValidatedScope::SystemDaemon => {
            let domain = if scope == ValidatedScope::SystemDaemon {
                "system".to_string()
            } else {
                format!("gui/{uid}")
            };
            let sub = if enable { "bootstrap" } else { "bootout" };
            let qpath = shell_single_quote(&canonical.to_string_lossy());
            let cmd = format!(
                "/usr/bin/plutil -replace Disabled -bool {disabled_val} {qpath} && (/bin/launchctl {sub} {domain} {qpath} || true)"
            );
            run_admin_shell(&cmd)
        }
    }
}

/// Edit `RunAtLoad` and `KeepAlive` boolean properties of a third-party LaunchAgent/Daemon plist.
pub fn update_startup_options(
    plist_path: &str,
    run_at_load: bool,
    keep_alive: bool,
) -> Result<(), String> {
    let (canonical, scope) = validate_plist_target(plist_path)?;
    let ral = if run_at_load { "true" } else { "false" };
    let ka = if keep_alive { "true" } else { "false" };

    match scope {
        ValidatedScope::UserAgent => {
            let s1 = Command::new("/usr/bin/plutil")
                .args(["-replace", "RunAtLoad", "-bool", ral])
                .arg(&canonical)
                .output()
                .map_err(|e| format!("修改 RunAtLoad 失败: {e}"))?;
            if !s1.status.success() {
                return Err(String::from_utf8_lossy(&s1.stderr).trim().to_string());
            }
            let s2 = Command::new("/usr/bin/plutil")
                .args(["-replace", "KeepAlive", "-bool", ka])
                .arg(&canonical)
                .output()
                .map_err(|e| format!("修改 KeepAlive 失败: {e}"))?;
            if !s2.status.success() {
                return Err(String::from_utf8_lossy(&s2.stderr).trim().to_string());
            }
            Ok(())
        }
        ValidatedScope::SystemAgent | ValidatedScope::SystemDaemon => {
            let qpath = shell_single_quote(&canonical.to_string_lossy());
            let cmd = format!(
                "/usr/bin/plutil -replace RunAtLoad -bool {ral} {qpath} && /usr/bin/plutil -replace KeepAlive -bool {ka} {qpath}"
            );
            run_admin_shell(&cmd)
        }
    }
}

/// Remove a macOS GUI Login Item by name via `System Events`.
pub fn remove_login_item(app_name: &str) -> Result<(), String> {
    let clean = app_name.trim();
    if clean.is_empty() || clean.contains('"') || clean.contains('\\') || clean.contains('\n') {
        return Err("无效的登录项名称".to_string());
    }
    let script = format!(
        "tell application \"System Events\" to delete login item \"{clean}\""
    );
    let out = Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .output()
        .map_err(|e| format!("移除登录项失败: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            "无法移除该登录项（请确认已授予自动化权限或前往系统设置 → 登录项管理）".to_string()
        } else {
            stderr
        })
    }
}

/// Unload and safely move a user or system LaunchAgent/Daemon plist to macOS Trash.
pub fn trash_user_startup_item(plist_path: &str) -> Result<(), String> {
    let (canonical, scope) = validate_plist_target(plist_path)?;
    // SAFETY: `libc::getuid` is always safe on POSIX.
    let uid = unsafe { libc::getuid() };

    match scope {
        ValidatedScope::UserAgent => {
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
        ValidatedScope::SystemAgent | ValidatedScope::SystemDaemon => {
            let domain = if scope == ValidatedScope::SystemDaemon {
                "system".to_string()
            } else {
                format!("gui/{uid}")
            };
            let qpath = shell_single_quote(&canonical.to_string_lossy());
            let cmd = format!(
                "(/bin/launchctl bootout {domain} {qpath} || true) && /usr/bin/trash {qpath}"
            );
            run_admin_shell(&cmd)
        }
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

    #[test]
    fn classifies_app_helper_vs_system_daemon() {
        let (k1, app1, _) = classify_launch_item(
            StartupScope::UserAgent,
            "com.docker.helper",
            Some("/Applications/Docker.app/Contents/MacOS/Docker"),
        );
        assert_eq!(k1, StartupKind::AppHelper);
        assert_eq!(app1.as_deref(), Some("Docker"));

        let (k2, _, _) = classify_launch_item(
            StartupScope::UserAgent,
            "homebrew.mxcl.redis",
            Some("/opt/homebrew/opt/redis/bin/redis-server"),
        );
        assert_eq!(k2, StartupKind::DevService);

        let (k3, _, _) = classify_launch_item(
            StartupScope::SystemDaemon,
            "com.vendor.vpn.daemon",
            Some("/Library/PrivilegedHelperTools/com.vendor.vpn"),
        );
        assert_eq!(k3, StartupKind::SystemDaemon);
    }
}
