use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use sysinfo::{Pid, Process, System};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProcessCategory {
    App,
    Dev,
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessEntry {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    pub app_name: String,
    pub bundle_path: Option<String>,
    pub category: ProcessCategory,
    /// Raw macOS-style CPU% (can exceed 100% across multiple cores).
    pub cpu_percent: f32,
    /// Normalized 0..100% CPU relative to total logical cores.
    pub cpu_normalized: f32,
    /// Resident memory in bytes.
    pub memory_bytes: u64,
    pub disk_read_bytes: u64,
    pub disk_written_bytes: u64,
    pub cmd: String,
    pub cwd: Option<String>,
    pub exe: Option<String>,
    pub run_time_secs: u64,
    pub status: String,
    pub frozen: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppGroup {
    pub id: String,
    pub name: String,
    pub bundle_path: Option<String>,
    pub category: ProcessCategory,
    pub main_pid: u32,
    pub process_count: usize,
    pub frozen_count: usize,
    pub is_frozen: bool,
    pub cpu_percent: f32,
    pub cpu_normalized: f32,
    pub memory_bytes: u64,
    pub disk_read_bytes: u64,
    pub disk_written_bytes: u64,
    pub pids: Vec<u32>,
    pub processes: Vec<ProcessEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessSnapshot {
    pub total_processes: usize,
    pub total_groups: usize,
    pub groups: Vec<AppGroup>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProcessSort {
    #[default]
    Cpu,
    Memory,
    Name,
    Count,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KillResult {
    pub pid: u32,
    pub success: bool,
    pub error: Option<String>,
}

const DEV_BINARIES: &[&str] = &[
    "node",
    "bun",
    "deno",
    "npm",
    "pnpm",
    "yarn",
    "tsx",
    "vite",
    "next",
    "esbuild",
    "turbo",
    "cargo",
    "rustc",
    "rust-analyzer",
    "rustfmt",
    "clippy-driver",
    "python",
    "python3",
    "uvicorn",
    "gunicorn",
    "pytest",
    "uv",
    "go",
    "gopls",
    "java",
    "gradle",
    "mvn",
    "ruby",
    "rails",
    "php",
    "swift",
    "swiftc",
    "sourcekit-lsp",
    "xcodebuild",
    "clang",
    "clangd",
    "lldb",
    "docker",
    "com.docker.backend",
    "colima",
    "orbstack",
    "limactl",
    "postgres",
    "mysqld",
    "redis-server",
    "mongod",
    "nginx",
    "caddy",
    "ollama",
    "git",
    "ssh",
    "tmux",
    "zsh",
    "bash",
    "fish",
    "nvim",
    "vim",
    "code",
    "cursor",
    "zed",
];

/// Extract the outermost `.app` bundle name and full bundle path from an executable path.
/// For example:
/// `/Applications/Google Chrome.app/Contents/Frameworks/.../Google Chrome Helper.app/...`
/// returns `Some(("Google Chrome", "/Applications/Google Chrome.app"))`.
pub fn extract_app_bundle(exe_path: &Path) -> Option<(String, String)> {
    let mut accumulated = std::path::PathBuf::new();
    for component in exe_path.components() {
        accumulated.push(component);
        if let Some(name) = component.as_os_str().to_str()
            && name.ends_with(".app")
            && name.len() > 4
        {
            let app_name = name.trim_end_matches(".app").to_string();
            let bundle_path = accumulated.to_string_lossy().to_string();
            return Some((app_name, bundle_path));
        }
    }
    None
}

fn classify_process(name: &str, bundle_path: Option<&str>, exe: Option<&str>) -> ProcessCategory {
    let lower = name.to_ascii_lowercase();
    if DEV_BINARIES.iter().any(|b| lower == *b || lower.starts_with(&format!("{b}-"))) {
        return ProcessCategory::Dev;
    }

    if let Some(bp) = bundle_path {
        if bp.starts_with("/System/") {
            return ProcessCategory::System;
        }
        let bp_lower = bp.to_ascii_lowercase();
        if bp_lower.contains("xcode")
            || bp_lower.contains("visual studio code")
            || bp_lower.contains("cursor")
            || bp_lower.contains("zed")
            || bp_lower.contains("iterm")
            || bp_lower.contains("warp")
            || bp_lower.contains("ghostty")
            || bp_lower.contains("docker")
            || bp_lower.contains("orbstack")
            || bp_lower.contains("intellij")
            || bp_lower.contains("rustrover")
            || bp_lower.contains("goland")
            || bp_lower.contains("pycharm")
            || bp_lower.contains("datagrip")
            || bp_lower.contains("tableplus")
            || bp_lower.contains("postman")
        {
            return ProcessCategory::Dev;
        }
        return ProcessCategory::App;
    }

    if let Some(exe_str) = exe {
        if exe_str.starts_with("/System/")
            || exe_str.starts_with("/usr/libexec/")
            || exe_str.starts_with("/usr/sbin/")
            || exe_str.starts_with("/sbin/")
        {
            return ProcessCategory::System;
        }
        if exe_str.contains("/.cargo/")
            || exe_str.contains("/node_modules/")
            || exe_str.contains("/.nvm/")
            || exe_str.contains("/.pyenv/")
            || exe_str.contains("/target/debug/")
            || exe_str.contains("/target/release/")
            || exe_str.contains("/opt/homebrew/")
        {
            return ProcessCategory::Dev;
        }
    }

    ProcessCategory::System
}

fn build_cmd_string(proc: &Process) -> String {
    let args = proc.cmd();
    if args.is_empty() {
        return proc.name().to_string_lossy().to_string();
    }
    args.iter()
        .map(|a| a.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Resolve the app bundle by checking the process's exe path, or walking up parents (max 5 hops).
fn resolve_bundle_for_pid(sys: &System, pid: Pid) -> Option<(String, String)> {
    let mut current = Some(pid);
    for _ in 0..6 {
        let p = current.and_then(|id| sys.process(id))?;
        if let Some(exe) = p.exe()
            && let Some(bundle) = extract_app_bundle(exe)
        {
            return Some(bundle);
        }
        current = p.parent();
    }
    None
}

/// Build an aggregated snapshot of all running processes grouped by macOS application / binary.
pub fn collect_process_snapshot(
    sys: &System,
    logical_cores: usize,
    sort: ProcessSort,
    filter: Option<&str>,
) -> ProcessSnapshot {
    let core_divisor = (logical_cores.max(1)) as f32;
    let filter_lower = filter
        .map(|f| f.trim().to_ascii_lowercase())
        .filter(|f| !f.is_empty());

    let mut grouped: HashMap<String, AppGroup> = HashMap::new();
    let mut total_processes = 0usize;

    for (pid, proc) in sys.processes() {
        total_processes += 1;

        let pid_u32 = pid.as_u32();
        let parent_pid = proc.parent().map(|p| p.as_u32());
        let name = proc.name().to_string_lossy().to_string();
        let exe_str = proc.exe().map(|p| p.to_string_lossy().to_string());
        let cwd_str = proc.cwd().map(|p| p.to_string_lossy().to_string());
        let cmd = build_cmd_string(proc);

        let bundle = proc
            .exe()
            .and_then(extract_app_bundle)
            .or_else(|| resolve_bundle_for_pid(sys, *pid));

        let (group_key, app_name, bundle_path) = match bundle {
            Some((app, path)) => (format!("bundle:{path}"), app, Some(path)),
            None => (format!("proc:{name}"), name.clone(), None),
        };

        let category = classify_process(&name, bundle_path.as_deref(), exe_str.as_deref());
        let cpu_percent = proc.cpu_usage();
        let cpu_normalized = cpu_percent / core_divisor;
        let memory_bytes = proc.memory();
        let disk = proc.disk_usage();

        let status_enum = proc.status();
        let frozen = matches!(status_enum, sysinfo::ProcessStatus::Stop);

        let entry = ProcessEntry {
            pid: pid_u32,
            parent_pid,
            name: name.clone(),
            app_name: app_name.clone(),
            bundle_path: bundle_path.clone(),
            category,
            cpu_percent,
            cpu_normalized,
            memory_bytes,
            disk_read_bytes: disk.read_bytes,
            disk_written_bytes: disk.written_bytes,
            cmd,
            cwd: cwd_str,
            exe: exe_str,
            run_time_secs: proc.run_time(),
            status: format!("{status_enum:?}"),
            frozen,
        };

        let group = grouped.entry(group_key.clone()).or_insert_with(|| AppGroup {
            id: group_key,
            name: app_name,
            bundle_path,
            category,
            main_pid: pid_u32,
            process_count: 0,
            frozen_count: 0,
            is_frozen: false,
            cpu_percent: 0.0,
            cpu_normalized: 0.0,
            memory_bytes: 0,
            disk_read_bytes: 0,
            disk_written_bytes: 0,
            pids: Vec::new(),
            processes: Vec::new(),
        });

        // Prefer the lowest PID whose name matches the app name as main_pid, else lowest PID.
        if entry.name == group.name && pid_u32 < group.main_pid || group.process_count == 0 {
            group.main_pid = pid_u32;
        } else if pid_u32 < group.main_pid && group.processes.iter().all(|p| p.name != group.name) {
            group.main_pid = pid_u32;
        }

        // Upgrade group category if any member is Dev/App.
        if group.category == ProcessCategory::System && category != ProcessCategory::System {
            group.category = category;
        }

        group.process_count += 1;
        if entry.frozen {
            group.frozen_count += 1;
        }
        group.is_frozen = group.frozen_count > 0 && group.frozen_count == group.process_count;
        group.cpu_percent += entry.cpu_percent;
        group.cpu_normalized += entry.cpu_normalized;
        group.memory_bytes = group.memory_bytes.saturating_add(entry.memory_bytes);
        group.disk_read_bytes = group.disk_read_bytes.saturating_add(entry.disk_read_bytes);
        group.disk_written_bytes = group
            .disk_written_bytes
            .saturating_add(entry.disk_written_bytes);
        group.pids.push(pid_u32);
        group.processes.push(entry);
    }

    let mut groups: Vec<AppGroup> = grouped
        .into_values()
        .filter(|g| match &filter_lower {
            None => true,
            Some(q) => {
                g.name.to_ascii_lowercase().contains(q)
                    || g.processes.iter().any(|p| {
                        p.name.to_ascii_lowercase().contains(q)
                            || p.cmd.to_ascii_lowercase().contains(q)
                            || p.pid.to_string().contains(q)
                    })
            }
        })
        .collect();

    for g in &mut groups {
        g.processes.sort_by(|a, b| {
            b.cpu_percent
                .partial_cmp(&a.cpu_percent)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.memory_bytes.cmp(&a.memory_bytes))
        });
    }

    groups.sort_by(|a, b| match sort {
        ProcessSort::Cpu => b
            .cpu_percent
            .partial_cmp(&a.cpu_percent)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.memory_bytes.cmp(&a.memory_bytes)),
        ProcessSort::Memory => b
            .memory_bytes
            .cmp(&a.memory_bytes)
            .then_with(|| {
                b.cpu_percent
                    .partial_cmp(&a.cpu_percent)
                    .unwrap_or(std::cmp::Ordering::Equal)
            }),
        ProcessSort::Name => a
            .name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase()),
        ProcessSort::Count => b
            .process_count
            .cmp(&a.process_count)
            .then_with(|| b.memory_bytes.cmp(&a.memory_bytes)),
    });

    let total_groups = groups.len();
    ProcessSnapshot {
        total_processes,
        total_groups,
        groups,
    }
}

/// Send SIGTERM (or SIGKILL if `force` is true) to a single process.
pub fn kill_pid(pid: u32, force: bool) -> KillResult {
    if pid <= 1 {
        return KillResult {
            pid,
            success: false,
            error: Some("Refusing to signal PID <= 1".to_string()),
        };
    }

    let sig = if force { libc::SIGKILL } else { libc::SIGTERM };
    // SAFETY: `libc::kill` is a standard POSIX syscall; pid > 1 was verified above.
    let rc = unsafe { libc::kill(pid as libc::pid_t, sig) };
    if rc == 0 {
        KillResult {
            pid,
            success: true,
            error: None,
        }
    } else {
        let err = std::io::Error::last_os_error();
        KillResult {
            pid,
            success: false,
            error: Some(err.to_string()),
        }
    }
}

/// Signal a list of PIDs (e.g., an entire app group).
pub fn kill_pids(pids: &[u32], force: bool) -> Vec<KillResult> {
    pids.iter().map(|&pid| kill_pid(pid, force)).collect()
}

/// Freeze (SIGSTOP) or Thaw (SIGCONT) a single process without losing its memory/UI state.
/// Refuses to freeze PID <= 1 or MacPulse's own process.
pub fn freeze_or_thaw_pid(pid: u32, freeze: bool) -> KillResult {
    if pid <= 1 {
        return KillResult {
            pid,
            success: false,
            error: Some("Refusing to freeze/thaw PID <= 1".to_string()),
        };
    }
    if freeze && pid == std::process::id() {
        return KillResult {
            pid,
            success: false,
            error: Some("Refusing to freeze MacPulse itself".to_string()),
        };
    }

    let sig = if freeze { libc::SIGSTOP } else { libc::SIGCONT };
    // SAFETY: Standard POSIX `kill(2)` with validated PID > 1.
    let rc = unsafe { libc::kill(pid as libc::pid_t, sig) };
    if rc == 0 {
        KillResult {
            pid,
            success: true,
            error: None,
        }
    } else {
        let err = std::io::Error::last_os_error();
        KillResult {
            pid,
            success: false,
            error: Some(err.to_string()),
        }
    }
}

/// Freeze (SIGSTOP) or Thaw (SIGCONT) a list of PIDs (e.g. an entire app process tree).
pub fn freeze_or_thaw_pids(pids: &[u32], freeze: bool) -> Vec<KillResult> {
    pids.iter()
        .map(|&pid| freeze_or_thaw_pid(pid, freeze))
        .collect()
}

const PROTECTED_FREEZE_NAMES: &[&str] = &[
    "kernel_task",
    "launchd",
    "windowserver",
    "loginwindow",
    "finder",
    "dock",
    "systemuiserver",
    "macpulse",
    "macpulse-app",
];

/// Returns true if freezing this process/app name could lock up the macOS desktop session.
pub fn is_protected_from_freeze(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    PROTECTED_FREEZE_NAMES.iter().any(|p| lower == *p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_outermost_app_bundle() {
        let p = Path::new(
            "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Helpers/Google Chrome Helper (Renderer).app/Contents/MacOS/Google Chrome Helper (Renderer)",
        );
        let res = extract_app_bundle(p);
        assert_eq!(
            res,
            Some((
                "Google Chrome".to_string(),
                "/Applications/Google Chrome.app".to_string()
            ))
        );
    }

    #[test]
    fn non_bundle_returns_none() {
        let p = Path::new("/opt/homebrew/bin/node");
        assert_eq!(extract_app_bundle(p), None);
    }
}
