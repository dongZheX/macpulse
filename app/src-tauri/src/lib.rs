use macpulse_core::{
    MacPulseEngine,
    apps::{
        AppUninstallPlan, InstalledAppsResult, OrphanScanResult, UninstallItemResult,
        inspect_app_uninstall, list_installed_apps, scan_orphaned_leftovers,
        uninstall_paths_with_progress,
    },
    disk::{
        CleanScanResult, DiskInsightsResult, DiskScanResult, DuplicateScanResult,
        FragmentedDirsResult, InspectedChild, LargeFilesResult, TrashItemResult,
        empty_user_trash_with_progress, expand_tilde, find_duplicate_files, has_full_disk_access,
        home_dir, inspect_dir_children, permanent_delete_paths_with_progress, scan_cleanable,
        scan_directory, scan_disk_insights, scan_fragmented_dirs, scan_large_files,
        trash_paths_with_progress, trash_size_bytes,
    },
    ports::{OutboundConn, PortEntry},
    power::{SleepAuditReport, SleepGuardStatus, audit_sleep},
    process::{KillResult, ProcessSnapshot, ProcessSort, is_protected_from_freeze},
    radar::{DevAiRadarResult, scan_dev_ai_radar},
    startup::{
        StartupScanResult, list_startup_items, remove_login_item, set_user_startup_enabled,
        trash_user_startup_item, update_startup_options,
    },
    system::SystemSnapshot,
    tools::{
        ToolboxState, clear_clipboard, flush_dns_cache, get_toolbox_state, is_lid_sleep_disabled,
        set_lid_sleep_disabled, set_screenshot_format, set_screenshot_no_shadow,
        set_show_desktop_icons, set_show_hidden_files, sleep_display_now,
    },
    xray::{
        SnapshotActionResult, SystemDataXrayResult, delete_tm_snapshot, scan_system_data_xray,
        thin_local_snapshots,
    },
};
use serde::{Deserialize, Serialize};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{
    AppHandle, Emitter, Manager, State, WindowEvent,
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MenuBarConfig {
    /// "cat" | "dog" | "rabbit" | "pulse"
    pub pet: String,
    pub show_cpu_mem: bool,
    pub show_disk_health: bool,
    pub show_battery: bool,
}

impl Default for MenuBarConfig {
    fn default() -> Self {
        Self {
            pet: "cat".to_string(),
            show_cpu_mem: true,
            show_disk_health: true,
            show_battery: false,
        }
    }
}

fn menubar_config_path() -> std::path::PathBuf {
    home_dir().join("Library/Application Support/dev.macpulse.desktop/menubar_config.json")
}

fn load_menubar_config() -> MenuBarConfig {
    std::fs::read_to_string(menubar_config_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_menubar_config(cfg: &MenuBarConfig) {
    let p = menubar_config_path();
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let _ = std::fs::write(p, json);
    }
}

struct EngineState {
    engine: Mutex<MacPulseEngine>,
    menubar_cfg: Mutex<MenuBarConfig>,
}

#[tauri::command]
fn get_menubar_config_cmd(state: State<'_, EngineState>) -> Result<MenuBarConfig, String> {
    state
        .menubar_cfg
        .lock()
        .map(|g| g.clone())
        .map_err(|_| "MenuBar config lock poisoned".to_string())
}

#[tauri::command]
fn set_menubar_config_cmd(
    state: State<'_, EngineState>,
    config: MenuBarConfig,
) -> Result<MenuBarConfig, String> {
    let normalized = MenuBarConfig {
        pet: match config.pet.as_str() {
            "cat" | "dog" | "rabbit" | "pulse" => config.pet,
            _ => "cat".to_string(),
        },
        show_cpu_mem: config.show_cpu_mem,
        show_disk_health: config.show_disk_health,
        show_battery: config.show_battery,
    };
    save_menubar_config(&normalized);
    let mut guard = state
        .menubar_cfg
        .lock()
        .map_err(|_| "MenuBar config lock poisoned".to_string())?;
    *guard = normalized.clone();
    Ok(normalized)
}

#[tauri::command]
fn get_system_snapshot(state: State<'_, EngineState>) -> Result<SystemSnapshot, String> {
    let mut eng = state
        .engine
        .lock()
        .map_err(|_| "Engine lock poisoned".to_string())?;
    Ok(eng.system_snapshot())
}

#[tauri::command]
fn get_process_snapshot(
    state: State<'_, EngineState>,
    sort: Option<String>,
    filter: Option<String>,
) -> Result<ProcessSnapshot, String> {
    let sort_mode = match sort.as_deref() {
        Some("memory") | Some("mem") => ProcessSort::Memory,
        Some("name") => ProcessSort::Name,
        Some("count") => ProcessSort::Count,
        _ => ProcessSort::Cpu,
    };
    let mut eng = state
        .engine
        .lock()
        .map_err(|_| "Engine lock poisoned".to_string())?;
    Ok(eng.process_snapshot(sort_mode, filter.as_deref()))
}

#[tauri::command]
fn get_listening_ports(
    state: State<'_, EngineState>,
    filter: Option<String>,
) -> Result<Vec<PortEntry>, String> {
    let mut eng = state
        .engine
        .lock()
        .map_err(|_| "Engine lock poisoned".to_string())?;
    eng.listening_ports(filter.as_deref())
}

#[tauri::command]
fn get_outbound_connections(
    state: State<'_, EngineState>,
    filter: Option<String>,
) -> Result<Vec<OutboundConn>, String> {
    let mut eng = state
        .engine
        .lock()
        .map_err(|_| "Engine lock poisoned".to_string())?;
    eng.outbound_connections(filter.as_deref())
}

#[tauri::command]
fn kill_pid(state: State<'_, EngineState>, pid: u32, force: bool) -> Result<KillResult, String> {
    let eng = state
        .engine
        .lock()
        .map_err(|_| "Engine lock poisoned".to_string())?;
    Ok(eng.kill_pid(pid, force))
}

#[tauri::command]
fn kill_pids(
    state: State<'_, EngineState>,
    pids: Vec<u32>,
    force: bool,
) -> Result<Vec<KillResult>, String> {
    let eng = state
        .engine
        .lock()
        .map_err(|_| "Engine lock poisoned".to_string())?;
    Ok(eng.kill_pids(&pids, force))
}

#[tauri::command]
fn freeze_or_thaw_pid_cmd(
    state: State<'_, EngineState>,
    pid: u32,
    freeze: bool,
    process_name: Option<String>,
) -> Result<KillResult, String> {
    if freeze
        && let Some(name) = process_name.as_deref()
        && is_protected_from_freeze(name)
    {
        return Err(format!("为防止系统桌面无响应，已拒绝冻结核心系统进程 `{name}`"));
    }
    let eng = state
        .engine
        .lock()
        .map_err(|_| "Engine lock poisoned".to_string())?;
    Ok(if freeze {
        eng.freeze_pid(pid)
    } else {
        eng.thaw_pid(pid)
    })
}

#[tauri::command]
fn freeze_or_thaw_pids_cmd(
    state: State<'_, EngineState>,
    pids: Vec<u32>,
    freeze: bool,
    group_name: Option<String>,
) -> Result<Vec<KillResult>, String> {
    if freeze
        && let Some(name) = group_name.as_deref()
        && is_protected_from_freeze(name)
    {
        return Err(format!("为防止系统桌面无响应，已拒绝冻结核心系统进程 `{name}`"));
    }
    let eng = state
        .engine
        .lock()
        .map_err(|_| "Engine lock poisoned".to_string())?;
    Ok(if freeze {
        eng.freeze_pids(&pids)
    } else {
        eng.thaw_pids(&pids)
    })
}

#[tauri::command]
async fn audit_sleep_cmd(max_events: Option<usize>) -> Result<SleepAuditReport, String> {
    let max_ev = max_events.unwrap_or(50);
    tauri::async_runtime::spawn_blocking(move || audit_sleep(max_ev))
        .await
        .map_err(|e| format!("Sleep audit failed: {e}"))
}

#[tauri::command]
async fn scan_system_data_xray_cmd(min_mb: Option<u64>) -> Result<SystemDataXrayResult, String> {
    let min_bytes = min_mb.unwrap_or(30) * 1024 * 1024;
    tauri::async_runtime::spawn_blocking(move || scan_system_data_xray(min_bytes))
        .await
        .map_err(|e| format!("System Data X-Ray failed: {e}"))
}

#[tauri::command]
async fn thin_local_snapshots_cmd() -> Result<SnapshotActionResult, String> {
    tauri::async_runtime::spawn_blocking(thin_local_snapshots)
        .await
        .map_err(|e| format!("Snapshot thin failed: {e}"))
}

#[tauri::command]
async fn delete_tm_snapshot_cmd(date_tag: String) -> Result<SnapshotActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || delete_tm_snapshot(&date_tag))
        .await
        .map_err(|e| format!("Snapshot delete failed: {e}"))
}

#[tauri::command]
async fn scan_dev_ai_radar_cmd(
    path: Option<String>,
    stale_days: Option<u64>,
    min_mb: Option<u64>,
) -> Result<DevAiRadarResult, String> {
    let days = stale_days.unwrap_or(14);
    let min_bytes = min_mb.unwrap_or(20) * 1024 * 1024;
    tauri::async_runtime::spawn_blocking(move || {
        scan_dev_ai_radar(path.as_deref(), days, min_bytes)
    })
    .await
    .map_err(|e| format!("AI & Zombie Build radar failed: {e}"))
}

#[tauri::command]
fn kill_port(
    state: State<'_, EngineState>,
    port: u16,
    force: bool,
) -> Result<Vec<KillResult>, String> {
    let mut eng = state
        .engine
        .lock()
        .map_err(|_| "Engine lock poisoned".to_string())?;
    eng.kill_port(port, force)
}

#[tauri::command]
fn get_sleep_guard_status(state: State<'_, EngineState>) -> Result<SleepGuardStatus, String> {
    let mut eng = state
        .engine
        .lock()
        .map_err(|_| "Engine lock poisoned".to_string())?;
    Ok(eng.sleep_guard_status())
}

#[tauri::command]
fn toggle_sleep_guard(
    state: State<'_, EngineState>,
    duration_secs: Option<u64>,
) -> Result<SleepGuardStatus, String> {
    let mut eng = state
        .engine
        .lock()
        .map_err(|_| "Engine lock poisoned".to_string())?;
    eng.toggle_sleep_guard(duration_secs)
}

#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("Only http/https URLs are allowed".to_string());
    }
    Command::new("/usr/bin/open")
        .arg(&url)
        .spawn()
        .map_err(|e| format!("Failed to open URL: {e}"))?;
    Ok(())
}

#[tauri::command]
fn reveal_in_finder(path: String) -> Result<(), String> {
    let expanded = expand_tilde(&path);
    Command::new("/usr/bin/open")
        .arg("-R")
        .arg(&expanded)
        .spawn()
        .map_err(|e| format!("Failed to reveal path: {e}"))?;
    Ok(())
}

#[tauri::command]
async fn scan_disk_cmd(
    path: String,
    max_depth: Option<usize>,
    max_children: Option<usize>,
) -> Result<DiskScanResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let expanded = expand_tilde(&path);
        scan_directory(&expanded, max_depth.unwrap_or(3), max_children.unwrap_or(30))
    })
    .await
    .map_err(|e| format!("Disk scan task failed: {e}"))?
}

#[tauri::command]
async fn scan_cleanable_cmd(min_mb: Option<u64>) -> Result<CleanScanResult, String> {
    let min_bytes = min_mb.unwrap_or(10) * 1024 * 1024;
    tauri::async_runtime::spawn_blocking(move || scan_cleanable(min_bytes))
        .await
        .map_err(|e| format!("Cleaner scan task failed: {e}"))
}

#[tauri::command]
async fn trash_paths_cmd(
    app: AppHandle,
    paths: Vec<String>,
    permanent: Option<bool>,
) -> Result<Vec<TrashItemResult>, String> {
    let perm = permanent.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let emit_cb = |ev: macpulse_core::disk::DeleteProgressEvent| {
            let _ = app.emit("macpulse-delete-progress", ev);
        };
        if perm {
            permanent_delete_paths_with_progress(&paths, emit_cb)
        } else {
            trash_paths_with_progress(&paths, emit_cb)
        }
    })
    .await
    .map_err(|e| format!("Clean task failed: {e}"))
}

#[tauri::command]
async fn get_trash_size_cmd() -> Result<u64, String> {
    tauri::async_runtime::spawn_blocking(trash_size_bytes)
        .await
        .map_err(|e| format!("Trash size failed: {e}"))
}

#[tauri::command]
async fn empty_trash_cmd(app: AppHandle) -> Result<u64, String> {
    tauri::async_runtime::spawn_blocking(move || {
        empty_user_trash_with_progress(|ev| {
            let _ = app.emit("macpulse-delete-progress", ev);
        })
    })
    .await
    .map_err(|e| format!("Empty trash failed: {e}"))?
}

#[tauri::command]
async fn scan_large_files_cmd(
    path: String,
    min_mb: Option<u64>,
    older_days: Option<u64>,
    include_library: Option<bool>,
) -> Result<LargeFilesResult, String> {
    let min_bytes = min_mb.unwrap_or(50) * 1024 * 1024;
    let inc_lib = include_library.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let expanded = expand_tilde(&path);
        scan_large_files(&expanded, min_bytes, older_days, 120, inc_lib)
    })
    .await
    .map_err(|e| format!("Large files scan failed: {e}"))?
}

#[tauri::command]
async fn scan_fragmented_dirs_cmd(
    path: String,
    min_files: Option<u64>,
    max_kb: Option<u64>,
    include_library: Option<bool>,
) -> Result<FragmentedDirsResult, String> {
    let min_f = min_files.unwrap_or(300);
    let max_b = max_kb.unwrap_or(64) * 1024;
    let inc_lib = include_library.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let expanded = expand_tilde(&path);
        scan_fragmented_dirs(&expanded, min_f, max_b, 80, inc_lib)
    })
    .await
    .map_err(|e| format!("Fragmented dirs scan failed: {e}"))?
}

#[tauri::command]
async fn inspect_dir_children_cmd(
    path: String,
    limit: Option<usize>,
) -> Result<Vec<InspectedChild>, String> {
    let lim = limit.unwrap_or(20);
    tauri::async_runtime::spawn_blocking(move || {
        let expanded = expand_tilde(&path);
        inspect_dir_children(&expanded, lim)
    })
    .await
    .map_err(|e| format!("Inspect dir failed: {e}"))?
}

#[tauri::command]
fn check_full_disk_access_cmd() -> bool {
    has_full_disk_access()
}

#[tauri::command]
fn open_full_disk_access_settings() -> Result<(), String> {
    Command::new("/usr/bin/open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")
        .spawn()
        .map_err(|e| format!("Failed to open System Settings: {e}"))?;
    Ok(())
}

#[tauri::command]
fn get_self_bundle_path() -> String {
    if let Ok(exe) = std::env::current_exe() {
        // Walk up from `.../MacPulse.app/Contents/MacOS/macpulse-app` to `.../MacPulse.app`
        for anc in exe.ancestors() {
            if anc
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".app"))
            {
                return anc.to_string_lossy().into_owned();
            }
        }
    }
    "/Applications/MacPulse.app".to_string()
}

#[tauri::command]
fn restart_app_cmd(app: AppHandle) {
    app.restart();
}

#[tauri::command]
async fn get_toolbox_state_cmd() -> Result<ToolboxState, String> {
    tauri::async_runtime::spawn_blocking(get_toolbox_state)
        .await
        .map_err(|e| format!("Failed to read toolbox state: {e}"))
}

#[tauri::command]
async fn set_lid_sleep_disabled_cmd(disable_sleep: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || set_lid_sleep_disabled(disable_sleep))
        .await
        .map_err(|e| format!("Failed to toggle closed-lid awake: {e}"))?
}

#[tauri::command]
async fn sleep_display_now_cmd() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(sleep_display_now)
        .await
        .map_err(|e| format!("Failed to sleep display: {e}"))?
}

#[tauri::command]
async fn set_show_hidden_files_cmd(show: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || set_show_hidden_files(show))
        .await
        .map_err(|e| format!("Failed to toggle hidden files: {e}"))?
}

#[tauri::command]
async fn set_show_desktop_icons_cmd(show: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || set_show_desktop_icons(show))
        .await
        .map_err(|e| format!("Failed to toggle desktop icons: {e}"))?
}

#[tauri::command]
async fn set_screenshot_format_cmd(format: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || set_screenshot_format(&format))
        .await
        .map_err(|e| format!("Failed to set screenshot format: {e}"))?
}

#[tauri::command]
async fn set_screenshot_no_shadow_cmd(disable_shadow: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || set_screenshot_no_shadow(disable_shadow))
        .await
        .map_err(|e| format!("Failed to toggle screenshot shadow: {e}"))?
}

#[tauri::command]
async fn clear_clipboard_cmd() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(clear_clipboard)
        .await
        .map_err(|e| format!("Failed to clear clipboard: {e}"))?
}

#[tauri::command]
async fn flush_dns_cache_cmd() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(flush_dns_cache)
        .await
        .map_err(|e| format!("Failed to flush DNS: {e}"))?
}

#[tauri::command]
async fn find_duplicate_files_cmd(
    path: String,
    min_mb: Option<u64>,
    include_library: Option<bool>,
) -> Result<DuplicateScanResult, String> {
    let min_bytes = min_mb.unwrap_or(5) * 1024 * 1024;
    let inc_lib = include_library.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let expanded = expand_tilde(&path);
        find_duplicate_files(&expanded, min_bytes, inc_lib, 120)
    })
    .await
    .map_err(|e| format!("Duplicate scan failed: {e}"))?
}

#[tauri::command]
async fn list_startup_items_cmd() -> Result<StartupScanResult, String> {
    tauri::async_runtime::spawn_blocking(list_startup_items)
        .await
        .map_err(|e| format!("Startup scan failed: {e}"))
}

#[tauri::command]
async fn set_user_startup_enabled_cmd(plist_path: String, enable: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || set_user_startup_enabled(&plist_path, enable))
        .await
        .map_err(|e| format!("Startup toggle failed: {e}"))?
}

#[tauri::command]
async fn trash_user_startup_item_cmd(plist_path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || trash_user_startup_item(&plist_path))
        .await
        .map_err(|e| format!("Startup trash failed: {e}"))?
}

#[tauri::command]
async fn update_startup_options_cmd(
    plist_path: String,
    run_at_load: bool,
    keep_alive: bool,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        update_startup_options(&plist_path, run_at_load, keep_alive)
    })
    .await
    .map_err(|e| format!("Update startup options failed: {e}"))?
}

#[tauri::command]
async fn remove_login_item_cmd(app_name: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || remove_login_item(&app_name))
        .await
        .map_err(|e| format!("Remove login item failed: {e}"))?
}

fn insights_cache_path() -> std::path::PathBuf {
    home_dir().join("Library/Caches/dev.macpulse.desktop/insights_cache.json")
}

#[tauri::command]
fn load_cached_insights_cmd() -> Option<DiskInsightsResult> {
    let raw = std::fs::read_to_string(insights_cache_path()).ok()?;
    serde_json::from_str(&raw).ok()
}

#[tauri::command]
async fn scan_disk_insights_cmd(
    path: String,
    min_large_mb: Option<u64>,
    min_tiny_files: Option<u64>,
    max_tiny_kb: Option<u64>,
    include_library: Option<bool>,
) -> Result<DiskInsightsResult, String> {
    let min_large = min_large_mb.unwrap_or(50) * 1024 * 1024;
    let min_tiny = min_tiny_files.unwrap_or(300);
    let max_tiny = max_tiny_kb.unwrap_or(64) * 1024;
    let inc_lib = include_library.unwrap_or(false);
    let res = tauri::async_runtime::spawn_blocking(move || {
        let expanded = expand_tilde(&path);
        scan_disk_insights(&expanded, min_large, min_tiny, max_tiny, inc_lib)
    })
    .await
    .map_err(|e| format!("Unified disk scan failed: {e}"))??;

    // Persist compact index cache so next launch opens in < 20ms (Everything-style instant UX).
    let cache_p = insights_cache_path();
    if let Some(parent) = cache_p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string(&res) {
        let _ = std::fs::write(cache_p, json);
    }

    Ok(res)
}

#[tauri::command]
async fn list_installed_apps_cmd() -> Result<InstalledAppsResult, String> {
    tauri::async_runtime::spawn_blocking(list_installed_apps)
        .await
        .map_err(|e| format!("Failed to list apps: {e}"))
}

#[tauri::command]
async fn inspect_app_uninstall_cmd(app_path: String) -> Result<AppUninstallPlan, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let expanded = expand_tilde(&app_path);
        inspect_app_uninstall(&expanded)
    })
    .await
    .map_err(|e| format!("Failed to inspect app: {e}"))?
}

#[tauri::command]
async fn scan_orphaned_leftovers_cmd(min_mb: Option<u64>) -> Result<OrphanScanResult, String> {
    let min_bytes = min_mb.unwrap_or(5) * 1024 * 1024;
    tauri::async_runtime::spawn_blocking(move || scan_orphaned_leftovers(min_bytes))
        .await
        .map_err(|e| format!("Orphan scan failed: {e}"))
}

#[tauri::command]
async fn uninstall_paths_cmd(
    app: AppHandle,
    paths: Vec<String>,
    quit_pids: Option<Vec<u32>>,
    force_quit: Option<bool>,
    permanent: Option<bool>,
) -> Result<Vec<UninstallItemResult>, String> {
    let pids = quit_pids.unwrap_or_default();
    let force = force_quit.unwrap_or(false);
    let perm = permanent.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        uninstall_paths_with_progress(&paths, &pids, force, perm, |ev| {
            let _ = app.emit("macpulse-delete-progress", ev);
        })
    })
    .await
    .map_err(|e| format!("Uninstall task failed: {e}"))
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        let _ = window.emit("macpulse-visibility", true);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(EngineState {
            engine: Mutex::new(MacPulseEngine::new()),
            menubar_cfg: Mutex::new(load_menubar_config()),
        })
        .invoke_handler(tauri::generate_handler![
            get_menubar_config_cmd,
            set_menubar_config_cmd,
            get_system_snapshot,
            get_process_snapshot,
            get_listening_ports,
            get_outbound_connections,
            kill_pid,
            kill_pids,
            freeze_or_thaw_pid_cmd,
            freeze_or_thaw_pids_cmd,
            audit_sleep_cmd,
            scan_system_data_xray_cmd,
            thin_local_snapshots_cmd,
            delete_tm_snapshot_cmd,
            scan_dev_ai_radar_cmd,
            kill_port,
            get_sleep_guard_status,
            toggle_sleep_guard,
            open_url,
            reveal_in_finder,
            scan_disk_cmd,
            scan_cleanable_cmd,
            trash_paths_cmd,
            get_trash_size_cmd,
            empty_trash_cmd,
            scan_large_files_cmd,
            scan_fragmented_dirs_cmd,
            inspect_dir_children_cmd,
            check_full_disk_access_cmd,
            open_full_disk_access_settings,
            get_self_bundle_path,
            restart_app_cmd,
            load_cached_insights_cmd,
            scan_disk_insights_cmd,
            list_installed_apps_cmd,
            inspect_app_uninstall_cmd,
            scan_orphaned_leftovers_cmd,
            uninstall_paths_cmd,
            get_toolbox_state_cmd,
            set_lid_sleep_disabled_cmd,
            sleep_display_now_cmd,
            set_show_hidden_files_cmd,
            set_show_desktop_icons_cmd,
            set_screenshot_format_cmd,
            set_screenshot_no_shadow_cmd,
            clear_clipboard_cmd,
            flush_dns_cache_cmd,
            find_duplicate_files_cmd,
            list_startup_items_cmd,
            set_user_startup_enabled_cmd,
            trash_user_startup_item_cmd,
            update_startup_options_cmd,
            remove_login_item_cmd,
        ])
        .setup(|app| {
            let show_item = MenuItem::with_id(app, "show", "打开 MacPulse 主面板", true, None::<&str>)?;
            let status_disk_item = MenuItem::with_id(
                app,
                "status_disk",
                "💾 磁盘健康：读取中...",
                false,
                None::<&str>,
            )?;
            let awake_item = MenuItem::with_id(
                app,
                "toggle_awake",
                "☕ 切换防休眠 (Sleep Guard)",
                true,
                None::<&str>,
            )?;
            let sep1 = PredefinedMenuItem::separator(app)?;
            let pet_cat = MenuItem::with_id(app, "pet_cat", "🐱 萌宠：奔跑小猫", true, None::<&str>)?;
            let pet_dog = MenuItem::with_id(app, "pet_dog", "🐕 萌宠：奔跑小狗", true, None::<&str>)?;
            let pet_rabbit = MenuItem::with_id(app, "pet_rabbit", "🐇 萌宠：蹦跳小兔", true, None::<&str>)?;
            let pet_pulse = MenuItem::with_id(app, "pet_pulse", "⚡ 经典脉冲图标（静态）", true, None::<&str>)?;
            let toggle_disk_text = MenuItem::with_id(
                app,
                "toggle_disk_health",
                "💾 显示/隐藏顶部磁盘健康",
                true,
                None::<&str>,
            )?;
            let sep2 = PredefinedMenuItem::separator(app)?;
            let quit_item = MenuItem::with_id(app, "quit", "退出 MacPulse", true, None::<&str>)?;
            let menu = Menu::with_items(
                app,
                &[
                    &show_item,
                    &status_disk_item,
                    &awake_item,
                    &sep1,
                    &pet_cat,
                    &pet_dog,
                    &pet_rabbit,
                    &pet_pulse,
                    &toggle_disk_text,
                    &sep2,
                    &quit_item,
                ],
            )?;

            // Pre-decode all Retina 44x44 monochrome template sprite frames once (zero per-frame PNG decoding!).
            let pulse_icon = Image::from_bytes(include_bytes!("../icons/tray-icon.png"))?.to_owned();
            let cat_frames: Vec<Image<'static>> = vec![
                Image::from_bytes(include_bytes!("../icons/pets/cat_0.png"))?.to_owned(),
                Image::from_bytes(include_bytes!("../icons/pets/cat_1.png"))?.to_owned(),
                Image::from_bytes(include_bytes!("../icons/pets/cat_2.png"))?.to_owned(),
                Image::from_bytes(include_bytes!("../icons/pets/cat_3.png"))?.to_owned(),
                Image::from_bytes(include_bytes!("../icons/pets/cat_4.png"))?.to_owned(),
            ];
            let dog_frames: Vec<Image<'static>> = vec![
                Image::from_bytes(include_bytes!("../icons/pets/dog_0.png"))?.to_owned(),
                Image::from_bytes(include_bytes!("../icons/pets/dog_1.png"))?.to_owned(),
                Image::from_bytes(include_bytes!("../icons/pets/dog_2.png"))?.to_owned(),
                Image::from_bytes(include_bytes!("../icons/pets/dog_3.png"))?.to_owned(),
            ];
            let rabbit_frames: Vec<Image<'static>> = vec![
                Image::from_bytes(include_bytes!("../icons/pets/rabbit_0.png"))?.to_owned(),
                Image::from_bytes(include_bytes!("../icons/pets/rabbit_1.png"))?.to_owned(),
                Image::from_bytes(include_bytes!("../icons/pets/rabbit_2.png"))?.to_owned(),
                Image::from_bytes(include_bytes!("../icons/pets/rabbit_3.png"))?.to_owned(),
            ];

            let initial_pet = app
                .state::<EngineState>()
                .menubar_cfg
                .lock()
                .map(|c| c.pet.clone())
                .unwrap_or_else(|_| "cat".to_string());
            let initial_icon = match initial_pet.as_str() {
                "dog" => dog_frames[0].clone(),
                "rabbit" => rabbit_frames[0].clone(),
                "pulse" => pulse_icon.clone(),
                _ => cat_frames[0].clone(),
            };

            let _tray = TrayIconBuilder::with_id("macpulse-tray")
                .icon_templated(initial_icon)
                .title(" MacPulse")
                .tooltip("MacPulse — 奔跑速度反映 CPU 负载 · 右键切换萌宠与磁盘状态")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => show_main_window(app),
                    "toggle_awake" => {
                        let state = app.state::<EngineState>();
                        if let Ok(mut eng) = state.engine.lock() {
                            let _ = eng.toggle_sleep_guard(None);
                        }
                    }
                    "pet_cat" | "pet_dog" | "pet_rabbit" | "pet_pulse" => {
                        let pet_id = event.id.as_ref().trim_start_matches("pet_").to_string();
                        let state = app.state::<EngineState>();
                        if let Ok(mut cfg) = state.menubar_cfg.lock() {
                            cfg.pet = pet_id;
                            save_menubar_config(&cfg);
                            let _ = app.emit("macpulse-menubar-config", cfg.clone());
                        }
                    }
                    "toggle_disk_health" => {
                        let state = app.state::<EngineState>();
                        if let Ok(mut cfg) = state.menubar_cfg.lock() {
                            cfg.show_disk_health = !cfg.show_disk_health;
                            save_menubar_config(&cfg);
                            let _ = app.emit("macpulse-menubar-config", cfg.clone());
                        }
                    }
                    "quit" => {
                        let state = app.state::<EngineState>();
                        if let Ok(mut eng) = state.engine.lock() {
                            let _ = eng.set_sleep_guard(false, None);
                        }
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                })
                .build(app)?;

            // Dynamic RunCat-style pet animator + 3s vitals & disk health updater.
            // Vitals sampling stays strictly at 3s intervals; icon frame interval adapts to live CPU load!
            let handle = app.handle().clone();
            let disk_menu_item = status_disk_item.clone();
            std::thread::spawn(move || {
                let mut frame_idx: usize = 0;
                let mut last_vitals_at = Instant::now() - Duration::from_secs(10);
                let mut last_lid_at = Instant::now() - Duration::from_secs(30);
                let mut last_pet = String::new();
                let mut last_title = String::new();

                let mut cpu_pct: f32 = 5.0;
                let mut mem_pct: f32 = 40.0;
                let mut disk_free_bytes: u64 = 0;
                let mut disk_used_pct: f32 = 0.0;
                let mut batt_pct: Option<u8> = None;
                let mut awake = false;
                let mut lid_disabled = is_lid_sleep_disabled();

                loop {
                    let cfg = {
                        let state = handle.state::<EngineState>();
                        state
                            .menubar_cfg
                            .lock()
                            .map(|c| c.clone())
                            .unwrap_or_default()
                    };

                    if last_lid_at.elapsed() >= Duration::from_secs(15) {
                        lid_disabled = is_lid_sleep_disabled();
                        last_lid_at = Instant::now();
                    }

                    let vitals_due = last_vitals_at.elapsed() >= Duration::from_secs(3);
                    if vitals_due {
                        let state = handle.state::<EngineState>();
                        if let Ok(mut eng) = state.engine.lock() {
                            let v = eng.tray_vitals_extended();
                            cpu_pct = v.0;
                            mem_pct = v.1;
                            disk_free_bytes = v.2;
                            disk_used_pct = v.3;
                            batt_pct = v.4;
                            awake = v.5;
                        }
                        last_vitals_at = Instant::now();

                        // Update disk health line inside tray right-click menu
                        let free_gb = disk_free_bytes as f64 / 1_000_000_000.0;
                        let health_label = if disk_used_pct >= 90.0 {
                            "🔴 空间告急"
                        } else if disk_used_pct >= 80.0 {
                            "🟡 偏紧张"
                        } else {
                            "🟢 健康"
                        };
                        let _ = disk_menu_item.set_text(format!(
                            "💾 磁盘剩余 {:.1} GB（已用 {:.0}% · {health_label}）",
                            free_gb, disk_used_pct
                        ));
                    }

                    if let Some(tray) = handle.tray_by_id("macpulse-tray") {
                        // Build crisp status text according to MenuBarConfig
                        let mut parts: Vec<String> = Vec::new();
                        if cfg.show_cpu_mem {
                            parts.push(format!("{:.0}%·{:.0}%", cpu_pct, mem_pct));
                        }
                        if cfg.show_disk_health && disk_free_bytes > 0 {
                            let free_gb = disk_free_bytes as f64 / 1_000_000_000.0;
                            let dot = if disk_used_pct >= 90.0 {
                                "🔴"
                            } else if disk_used_pct >= 80.0 {
                                "🟡"
                            } else {
                                "🟢"
                            };
                            parts.push(format!("{dot}{:.0}G", free_gb));
                        }
                        if cfg.show_battery
                            && let Some(bp) = batt_pct
                        {
                            parts.push(format!("🔋{bp}%"));
                        }
                        let mut title = if parts.is_empty() {
                            String::new()
                        } else {
                            format!(" {}", parts.join(" "))
                        };
                        if lid_disabled {
                            title.push_str(" ⚡");
                        } else if awake {
                            title.push_str(" ☕");
                        }

                        if title != last_title {
                            let _ = tray.set_title(Some(&title));
                            last_title = title;
                        }

                        // Animate pet icon smoothly according to live CPU usage!
                        let frames: Option<&[Image<'static>]> = match cfg.pet.as_str() {
                            "cat" => Some(&cat_frames),
                            "dog" => Some(&dog_frames),
                            "rabbit" => Some(&rabbit_frames),
                            _ => None,
                        };

                        if let Some(fset) = frames {
                            let icon = fset[frame_idx % fset.len()].clone();
                            let _ = tray.set_icon(Some(icon));
                            let _ = tray.set_icon_as_template(true);
                            frame_idx = frame_idx.wrapping_add(1);
                            last_pet = cfg.pet.clone();
                        } else if last_pet != "pulse" {
                            let _ = tray.set_icon(Some(pulse_icon.clone()));
                            let _ = tray.set_icon_as_template(true);
                            last_pet = "pulse".to_string();
                        }
                    }

                    // Frame delay driven by live CPU load (higher CPU => faster running animal!)
                    let delay_ms = if cfg.pet == "pulse" {
                        500
                    } else if cpu_pct >= 85.0 {
                        60
                    } else if cpu_pct >= 65.0 {
                        95
                    } else if cpu_pct >= 40.0 {
                        145
                    } else if cpu_pct >= 15.0 {
                        230
                    } else {
                        380
                    };
                    std::thread::sleep(Duration::from_millis(delay_ms));
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            // Keep running cleanly in the macOS Menu Bar when closing the main window,
            // and notify the WebView to pause all polling timers (0% WebView idle CPU).
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.emit("macpulse-visibility", false);
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building MacPulse")
        .run(|app_handle, event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                show_main_window(app_handle);
            }
            if let tauri::RunEvent::Exit = event {
                let state = app_handle.state::<EngineState>();
                if let Ok(mut eng) = state.engine.lock() {
                    let _ = eng.set_sleep_guard(false, None);
                }
            }
        });
}
