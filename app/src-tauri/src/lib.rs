mod ice_bar;
mod menubar_hide;
mod pet_render;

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
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{
    AppHandle, Emitter, Manager, State, WindowEvent,
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

fn default_true() -> bool {
    true
}
fn default_auto_collapse() -> u64 {
    10
}
fn default_pet() -> String {
    "rabbit".to_string()
}
fn default_fill_metric() -> String {
    "disk".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MenuBarConfig {
    /// "rabbit" | "cat" | "dog" | "pulse"
    #[serde(default = "default_pet")]
    pub pet: String,
    /// What the liquid water level inside the pet represents: "disk" | "memory" | "solid"
    #[serde(default = "default_fill_metric")]
    pub fill_metric: String,
    /// Extra text next to icon (default false: pure icon-only minimal look!)
    #[serde(default)]
    pub show_cpu_mem: bool,
    #[serde(default)]
    pub show_disk_health: bool,
    #[serde(default)]
    pub show_battery: bool,
    /// Enable zero-permission Hidden-Bar-style collapsible menu bar icon organizer
    #[serde(default = "default_true")]
    pub organizer_enabled: bool,
    /// Current collapsed state (hides icons to the left of the `│` divider)
    #[serde(default)]
    pub organizer_collapsed: bool,
    /// Auto re-collapse N seconds after expanding (0 = disabled)
    #[serde(default = "default_auto_collapse")]
    pub organizer_auto_collapse_secs: u64,
}

impl Default for MenuBarConfig {
    fn default() -> Self {
        Self {
            pet: "rabbit".to_string(),
            fill_metric: "disk".to_string(),
            show_cpu_mem: false,
            show_disk_health: false,
            show_battery: false,
            organizer_enabled: true,
            organizer_collapsed: false,
            organizer_auto_collapse_secs: 10,
        }
    }
}

fn pet_to_code(pet: &str) -> u8 {
    match pet {
        "cat" => 0,
        "dog" => 1,
        "rabbit" => 2,
        _ => 3,
    }
}

fn fill_metric_to_code(m: &str) -> u8 {
    match m {
        "memory" => 1,
        "solid" => 2,
        _ => 0, // "disk"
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
    engine: Arc<Mutex<MacPulseEngine>>,
    menubar_cfg: Arc<Mutex<MenuBarConfig>>,
    active_pet: Arc<AtomicU8>,
    fill_metric: Arc<AtomicU8>,
    cpu_x10: Arc<AtomicU32>,
    disk_pct_x10: Arc<AtomicU32>,
    mem_pct_x10: Arc<AtomicU32>,
    auto_collapse_gen: Arc<AtomicU64>,
}

fn schedule_auto_collapse_if_needed(app: &AppHandle, state: &EngineState, cfg: &MenuBarConfig) {
    let epoch = state.auto_collapse_gen.fetch_add(1, Ordering::SeqCst) + 1;
    if !cfg.organizer_enabled || cfg.organizer_collapsed || cfg.organizer_auto_collapse_secs == 0 {
        return;
    }
    let delay = cfg.organizer_auto_collapse_secs;
    let app_clone = app.clone();
    let cfg_arc = Arc::clone(&state.menubar_cfg);
    let gen_arc = Arc::clone(&state.auto_collapse_gen);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(delay));
        if gen_arc.load(Ordering::SeqCst) != epoch {
            return;
        }
        let updated = {
            let Ok(mut g) = cfg_arc.lock() else { return };
            if !g.organizer_enabled || g.organizer_collapsed {
                return;
            }
            g.organizer_collapsed = true;
            save_menubar_config(&g);
            g.clone()
        };
        menubar_hide::apply_organizer_state(&app_clone, updated.organizer_enabled, true);
        let _ = app_clone.emit("macpulse-menubar-config", updated);
    });
}

pub(crate) fn recollapse_if_still_enabled(app: &AppHandle) {
    let state = app.state::<EngineState>();
    let updated = {
        let Ok(mut g) = state.menubar_cfg.lock() else {
            return;
        };
        if !g.organizer_enabled {
            return;
        }
        g.organizer_collapsed = true;
        save_menubar_config(&g);
        g.clone()
    };
    menubar_hide::apply_organizer_state(app, true, true);
    let _ = app.emit("macpulse-menubar-config", updated);
}

pub(crate) fn toggle_organizer_collapsed(app: &AppHandle) -> Result<MenuBarConfig, String> {
    let state = app.state::<EngineState>();
    let updated = {
        let mut g = state
            .menubar_cfg
            .lock()
            .map_err(|_| "MenuBar config lock poisoned".to_string())?;
        if !g.organizer_enabled {
            g.organizer_enabled = true;
            g.organizer_collapsed = true;
        } else {
            g.organizer_collapsed = !g.organizer_collapsed;
        }
        save_menubar_config(&g);
        g.clone()
    };
    menubar_hide::apply_organizer_state(app, updated.organizer_enabled, updated.organizer_collapsed);
    schedule_auto_collapse_if_needed(app, &state, &updated);
    let _ = app.emit("macpulse-menubar-config", updated.clone());
    Ok(updated)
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
    app: AppHandle,
    state: State<'_, EngineState>,
    config: MenuBarConfig,
) -> Result<MenuBarConfig, String> {
    let normalized = MenuBarConfig {
        pet: match config.pet.as_str() {
            "cat" | "dog" | "rabbit" | "pulse" => config.pet,
            _ => "rabbit".to_string(),
        },
        fill_metric: match config.fill_metric.as_str() {
            "disk" | "memory" | "solid" => config.fill_metric,
            _ => "disk".to_string(),
        },
        show_cpu_mem: config.show_cpu_mem,
        show_disk_health: config.show_disk_health,
        show_battery: config.show_battery,
        organizer_enabled: config.organizer_enabled,
        organizer_collapsed: if config.organizer_enabled {
            config.organizer_collapsed
        } else {
            false
        },
        organizer_auto_collapse_secs: config.organizer_auto_collapse_secs.min(120),
    };
    save_menubar_config(&normalized);
    state
        .active_pet
        .store(pet_to_code(&normalized.pet), Ordering::Relaxed);
    state
        .fill_metric
        .store(fill_metric_to_code(&normalized.fill_metric), Ordering::Relaxed);
    {
        let mut guard = state
            .menubar_cfg
            .lock()
            .map_err(|_| "MenuBar config lock poisoned".to_string())?;
        *guard = normalized.clone();
    }
    menubar_hide::apply_organizer_state(
        &app,
        normalized.organizer_enabled,
        normalized.organizer_collapsed,
    );
    schedule_auto_collapse_if_needed(&app, &state, &normalized);
    let _ = app.emit("macpulse-menubar-config", normalized.clone());
    Ok(normalized)
}

#[tauri::command]
fn toggle_menubar_organizer_cmd(app: AppHandle) -> Result<MenuBarConfig, String> {
    toggle_organizer_collapsed(&app)
}

#[tauri::command]
fn open_menubar_settings_cmd() -> Result<(), String> {
    Command::new("/usr/bin/open")
        .arg("x-apple.systempreferences:com.apple.ControlCenter-Settings.extension")
        .spawn()
        .map_err(|e| format!("无法打开系统菜单栏设置: {e}"))?;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct IceBarStatus {
    pub accessibility_trusted: bool,
    pub hidden_count: usize,
}

#[tauri::command]
fn get_ice_bar_status_cmd() -> IceBarStatus {
    IceBarStatus {
        accessibility_trusted: ice_bar::is_accessibility_trusted(),
        hidden_count: ice_bar::hidden_items_count(),
    }
}

#[tauri::command]
fn request_accessibility_cmd() -> bool {
    ice_bar::request_accessibility_permission()
}

#[tauri::command]
fn toggle_ice_bar_cmd(app: AppHandle) {
    ice_bar::toggle_ice_bar(&app);
}

#[tauri::command]
fn reset_menubar_positions_cmd(app: AppHandle) {
    menubar_hide::reset_preferred_positions();
    app.restart();
}

#[tauri::command]
async fn get_system_snapshot(state: State<'_, EngineState>) -> Result<SystemSnapshot, String> {
    let engine = Arc::clone(&state.engine);
    let cpu_x10 = Arc::clone(&state.cpu_x10);
    tauri::async_runtime::spawn_blocking(move || {
        let mut eng = engine
            .lock()
            .map_err(|_| "Engine lock poisoned".to_string())?;
        let snap = eng.system_snapshot();
        cpu_x10.store((snap.cpu.total_usage * 10.0) as u32, Ordering::Relaxed);
        Ok(snap)
    })
    .await
    .map_err(|e| format!("System snapshot task failed: {e}"))?
}

#[tauri::command]
async fn get_process_snapshot(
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
    let engine = Arc::clone(&state.engine);
    tauri::async_runtime::spawn_blocking(move || {
        let mut eng = engine
            .lock()
            .map_err(|_| "Engine lock poisoned".to_string())?;
        Ok(eng.process_snapshot(sort_mode, filter.as_deref()))
    })
    .await
    .map_err(|e| format!("Process snapshot task failed: {e}"))?
}

#[tauri::command]
async fn get_listening_ports(
    state: State<'_, EngineState>,
    filter: Option<String>,
) -> Result<Vec<PortEntry>, String> {
    let engine = Arc::clone(&state.engine);
    tauri::async_runtime::spawn_blocking(move || {
        let mut eng = engine
            .lock()
            .map_err(|_| "Engine lock poisoned".to_string())?;
        eng.listening_ports(filter.as_deref())
    })
    .await
    .map_err(|e| format!("Listening ports task failed: {e}"))?
}

#[tauri::command]
async fn get_outbound_connections(
    state: State<'_, EngineState>,
    filter: Option<String>,
) -> Result<Vec<OutboundConn>, String> {
    let engine = Arc::clone(&state.engine);
    tauri::async_runtime::spawn_blocking(move || {
        let mut eng = engine
            .lock()
            .map_err(|_| "Engine lock poisoned".to_string())?;
        eng.outbound_connections(filter.as_deref())
    })
    .await
    .map_err(|e| format!("Outbound connections task failed: {e}"))?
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

fn build_unified_tray_menu(
    app: &AppHandle,
    vitals_line: &str,
    collapsed: bool,
    auto_secs: u64,
    organizer_enabled: bool,
) -> tauri::Result<Menu<tauri::Wry>> {
    let show_item = MenuItem::with_id(app, "show", "⚡ 打开 MacPulse 主面板", true, None::<&str>)?;
    let status_item = MenuItem::with_id(app, "status_vitals", vitals_line, false, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;

    let toggle_label = if !organizer_enabled {
        "📂 开启状态栏收纳并收起左侧图标".to_string()
    } else if collapsed {
        if auto_secs > 0 {
            format!("📂 展开隐藏图标（{auto_secs}秒自动收起）")
        } else {
            "📂 展开隐藏图标".to_string()
        }
    } else {
        "📁 立即收起左侧图标".to_string()
    };
    let ice_bar_item = MenuItem::with_id(
        app,
        "toggle_ice_bar",
        "🧊 弹出下方悬浮图标栏（Ice Bar · 左键小兔子直达）",
        true,
        None::<&str>,
    )?;
    let toggle_org = MenuItem::with_id(app, "toggle_organizer", toggle_label, true, None::<&str>)?;
    let sep2 = PredefinedMenuItem::separator(app)?;

    // Compact native Submenu for Pet & Water Level customization
    let pet_rabbit = MenuItem::with_id(app, "pet_rabbit", "🐇 装水小兔", true, None::<&str>)?;
    let pet_cat = MenuItem::with_id(app, "pet_cat", "🐱 装水小猫", true, None::<&str>)?;
    let pet_dog = MenuItem::with_id(app, "pet_dog", "🐕 装水小狗", true, None::<&str>)?;
    let pet_pulse = MenuItem::with_id(app, "pet_pulse", "⚡ 经典脉冲图标（静态）", true, None::<&str>)?;
    let sub_sep = PredefinedMenuItem::separator(app)?;
    let fill_disk = MenuItem::with_id(app, "fill_disk", "💧 水位表示：磁盘占用率", true, None::<&str>)?;
    let fill_memory = MenuItem::with_id(app, "fill_memory", "💧 水位表示：内存占用率", true, None::<&str>)?;
    let fill_solid = MenuItem::with_id(app, "fill_solid", "⬛ 外观：纯实心剪影", true, None::<&str>)?;
    let pet_submenu = Submenu::with_items(
        app,
        "🎨 切换萌宠与水位含义",
        true,
        &[
            &pet_rabbit,
            &pet_cat,
            &pet_dog,
            &pet_pulse,
            &sub_sep,
            &fill_disk,
            &fill_memory,
            &fill_solid,
        ],
    )?;

    let awake_item = MenuItem::with_id(
        app,
        "toggle_awake",
        "☕ 切换防休眠 (Sleep Guard)",
        true,
        None::<&str>,
    )?;
    let sys_menubar = MenuItem::with_id(
        app,
        "org_sys_settings",
        "⚙️ 系统「菜单栏」应用显隐设置...",
        true,
        None::<&str>,
    )?;
    let sep3 = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, "quit", "退出 MacPulse", true, None::<&str>)?;

    Menu::with_items(
        app,
        &[
            &show_item,
            &status_item,
            &sep1,
            &ice_bar_item,
            &toggle_org,
            &sep2,
            &pet_submenu,
            &awake_item,
            &sys_menubar,
            &sep3,
            &quit_item,
        ],
    )
}

pub(crate) fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        let _ = window.emit("macpulse-visibility", true);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let initial_cfg = load_menubar_config();
    let initial_pet_code = pet_to_code(&initial_cfg.pet);
    let initial_fill_code = fill_metric_to_code(&initial_cfg.fill_metric);
    tauri::Builder::default()
        .manage(EngineState {
            engine: Arc::new(Mutex::new(MacPulseEngine::new())),
            menubar_cfg: Arc::new(Mutex::new(initial_cfg)),
            active_pet: Arc::new(AtomicU8::new(initial_pet_code)),
            fill_metric: Arc::new(AtomicU8::new(initial_fill_code)),
            cpu_x10: Arc::new(AtomicU32::new(80)),
            disk_pct_x10: Arc::new(AtomicU32::new(500)),
            mem_pct_x10: Arc::new(AtomicU32::new(500)),
            auto_collapse_gen: Arc::new(AtomicU64::new(0)),
        })
        .invoke_handler(tauri::generate_handler![
            get_menubar_config_cmd,
            set_menubar_config_cmd,
            toggle_menubar_organizer_cmd,
            open_menubar_settings_cmd,
            get_ice_bar_status_cmd,
            request_accessibility_cmd,
            toggle_ice_bar_cmd,
            reset_menubar_positions_cmd,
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
            // Seed notch-safe default right-edge positions BEFORE creating status items so MacPulse
            // never gets buried behind the MacBook notch on crowded menu bars!
            menubar_hide::ensure_default_preferred_positions();

            let boot_cfg = app
                .state::<EngineState>()
                .menubar_cfg
                .lock()
                .map(|c| c.clone())
                .unwrap_or_default();

            let vitals_line_cache: Arc<Mutex<String>> =
                Arc::new(Mutex::new("📊 系统状态：读取中...".to_string()));

            let menu = build_unified_tray_menu(
                app.handle(),
                "📊 系统状态：读取中...",
                boot_cfg.organizer_collapsed,
                boot_cfg.organizer_auto_collapse_secs,
                boot_cfg.organizer_enabled,
            )?;

            // Load dual-channel (outline + interior) liquid pet masks once!
            let pulse_icon = Image::from_bytes(include_bytes!("../icons/tray-icon.png"))?.to_owned();
            let mask_lib = Arc::new(
                pet_render::PetMaskLibrary::load_embedded()
                    .map_err(|e| std::io::Error::other(e))?,
            );

            let boot_pet_code = pet_to_code(&boot_cfg.pet);
            let boot_fill_solid = boot_cfg.fill_metric == "solid";
            let initial_icon = if boot_pet_code == 3 {
                pulse_icon.clone()
            } else {
                mask_lib.render_frames(boot_pet_code, 55.0, boot_fill_solid)[0].clone()
            };

            let vitals_for_menu = Arc::clone(&vitals_line_cache);

            // ONE SINGLE UNIFIED TRAY ICON (the liquid-filled bunny/cat/dog!)
            let _tray = if boot_pet_code == 3 || boot_fill_solid {
                TrayIconBuilder::with_id("macpulse-tray").icon_templated(initial_icon)
            } else {
                TrayIconBuilder::with_id("macpulse-tray").icon(initial_icon)
            }
            .title("")
            .tooltip("MacPulse · 左键=弹出下方悬浮图标栏(Ice Bar) · 右键=控制菜单 · 奔跑=CPU · 水位=磁盘")
            .menu(&menu)
            .show_menu_on_left_click(false)
            .on_tray_icon_event(|tray, event| match event {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } => {
                    let app = tray.app_handle();
                    let organizer_on = app
                        .state::<EngineState>()
                        .menubar_cfg
                        .lock()
                        .map(|c| c.organizer_enabled)
                        .unwrap_or(true);
                    if organizer_on {
                        ice_bar::toggle_ice_bar(app);
                    } else {
                        show_main_window(app);
                    }
                }
                TrayIconEvent::Click {
                    button: MouseButton::Right,
                    button_state: MouseButtonState::Down,
                    ..
                } => {
                    ice_bar::hide_ice_bar(tray.app_handle());
                }
                _ => {}
            })
            .on_menu_event(move |app, event| {
                let id = event.id.as_ref();
                match id {
                    "show" => show_main_window(app),
                    "toggle_ice_bar" => ice_bar::toggle_ice_bar(app),
                    "toggle_organizer" => {
                        if let Ok(updated) = toggle_organizer_collapsed(app) {
                            let vline = vitals_for_menu
                                .lock()
                                .map(|g| g.clone())
                                .unwrap_or_else(|_| "📊 系统状态".to_string());
                            if let Ok(new_menu) = build_unified_tray_menu(
                                app,
                                &vline,
                                updated.organizer_collapsed,
                                updated.organizer_auto_collapse_secs,
                                updated.organizer_enabled,
                            ) && let Some(t) = app.tray_by_id("macpulse-tray")
                            {
                                let _ = t.set_menu(Some(new_menu));
                            }
                        }
                    }
                    "toggle_awake" => {
                        let state = app.state::<EngineState>();
                        if let Ok(mut eng) = state.engine.lock() {
                            let _ = eng.toggle_sleep_guard(None);
                        }
                    }
                    "pet_cat" | "pet_dog" | "pet_rabbit" | "pet_pulse" => {
                        let pet_id = id.trim_start_matches("pet_").to_string();
                        let state = app.state::<EngineState>();
                        state.active_pet.store(pet_to_code(&pet_id), Ordering::Relaxed);
                        if let Ok(mut cfg) = state.menubar_cfg.lock() {
                            cfg.pet = pet_id;
                            save_menubar_config(&cfg);
                            let _ = app.emit("macpulse-menubar-config", cfg.clone());
                        }
                    }
                    "fill_disk" | "fill_memory" | "fill_solid" => {
                        let metric = id.trim_start_matches("fill_").to_string();
                        let state = app.state::<EngineState>();
                        state
                            .fill_metric
                            .store(fill_metric_to_code(&metric), Ordering::Relaxed);
                        if let Ok(mut cfg) = state.menubar_cfg.lock() {
                            cfg.fill_metric = metric;
                            save_menubar_config(&cfg);
                            let _ = app.emit("macpulse-menubar-config", cfg.clone());
                        }
                    }
                    "org_sys_settings" => {
                        let _ = open_menubar_settings_cmd();
                    }
                    "quit" => {
                        let state = app.state::<EngineState>();
                        if let Ok(mut eng) = state.engine.lock() {
                            let _ = eng.set_sleep_guard(false, None);
                        }
                        app.exit(0);
                    }
                    _ => {}
                }
            })
            .build(app)?;

            // Delay divider creation by 350ms so ControlCenter places `macpulse-tray` FIRST,
            // guaranteeing `│` is ALWAYS strictly to the LEFT of the bunny!
            let init_handle = app.handle().clone();
            let init_enabled = boot_cfg.organizer_enabled;
            let init_collapsed = boot_cfg.organizer_collapsed;
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(350));
                menubar_hide::apply_organizer_state(&init_handle, init_enabled, init_collapsed);
            });

            // THREAD 1 (LOCK-FREE LIQUID PET ANIMATOR): ZERO mutex locks, ZERO subprocesses!
            // Re-bakes the 10 sloshing water frames ONLY when pet/fill_metric changes or fill % shifts by >= 2%!
            let anim_handle = app.handle().clone();
            let anim_pet = Arc::clone(&app.state::<EngineState>().active_pet);
            let anim_fill_metric = Arc::clone(&app.state::<EngineState>().fill_metric);
            let anim_cpu = Arc::clone(&app.state::<EngineState>().cpu_x10);
            let anim_disk = Arc::clone(&app.state::<EngineState>().disk_pct_x10);
            let anim_mem = Arc::clone(&app.state::<EngineState>().mem_pct_x10);
            let anim_masks = Arc::clone(&mask_lib);
            std::thread::spawn(move || {
                let mut frame_idx: usize = 0;
                let mut cached_pet: u8 = 255;
                let mut cached_metric: u8 = 255;
                let mut cached_bucket: i32 = -100;
                let mut baked_frames: Vec<Image<'static>> = Vec::new();

                loop {
                    let pet_code = anim_pet.load(Ordering::Relaxed);
                    let metric_code = anim_fill_metric.load(Ordering::Relaxed);
                    let cpu_pct = anim_cpu.load(Ordering::Relaxed) as f32 / 10.0;
                    let fill_pct = match metric_code {
                        1 => anim_mem.load(Ordering::Relaxed) as f32 / 10.0,
                        _ => anim_disk.load(Ordering::Relaxed) as f32 / 10.0,
                    };
                    // Quantize fill % into 2% buckets so we only re-composite when visually different
                    let bucket = (fill_pct / 2.0).round() as i32;

                    if let Some(tray) = anim_handle.tray_by_id("macpulse-tray") {
                        if pet_code == 3 {
                            if cached_pet != 3 {
                                let _ = tray.set_icon_templated(Some(pulse_icon.clone()));
                                cached_pet = 3;
                                baked_frames.clear();
                            }
                        } else {
                            if pet_code != cached_pet
                                || metric_code != cached_metric
                                || (metric_code != 2 && bucket != cached_bucket)
                                || baked_frames.is_empty()
                            {
                                baked_frames = anim_masks.render_frames(
                                    pet_code,
                                    fill_pct,
                                    metric_code == 2,
                                );
                                cached_pet = pet_code;
                                cached_metric = metric_code;
                                cached_bucket = bucket;
                            }
                            let icon = baked_frames[frame_idx % baked_frames.len()].clone();
                            if metric_code == 2 {
                                // Solid monochrome mode uses native template tinting
                                let _ = tray.set_icon_templated(Some(icon));
                            } else {
                                // Vivid full-color liquid-glass mode!
                                let _ = tray.set_icon(Some(icon));
                            }
                            frame_idx = frame_idx.wrapping_add(1);
                        }
                    }

                    // Smooth, low-CPU pacing tuned for macOS 26 ControlCenter XPC
                    let delay_ms = if pet_code == 3 {
                        500
                    } else if cpu_pct >= 75.0 {
                        75
                    } else if cpu_pct >= 45.0 {
                        110
                    } else if cpu_pct >= 20.0 {
                        160
                    } else {
                        220
                    };
                    std::thread::sleep(Duration::from_millis(delay_ms));
                }
            });

            // THREAD 2 (VITALS & UNIFIED DROPDOWN UPDATER): Runs cleanly every 3s without ever blocking animation!
            let vitals_handle = app.handle().clone();
            let vitals_engine = Arc::clone(&app.state::<EngineState>().engine);
            let vitals_cfg = Arc::clone(&app.state::<EngineState>().menubar_cfg);
            let vitals_cpu = Arc::clone(&app.state::<EngineState>().cpu_x10);
            let vitals_disk = Arc::clone(&app.state::<EngineState>().disk_pct_x10);
            let vitals_mem = Arc::clone(&app.state::<EngineState>().mem_pct_x10);
            let vitals_line_shared = Arc::clone(&vitals_line_cache);
            std::thread::spawn(move || {
                let mut last_lid_at = Instant::now() - Duration::from_secs(30);
                let mut last_menu_refresh = Instant::now() - Duration::from_secs(30);
                let mut last_menu_sig: (bool, bool, String) = (false, false, String::new());
                let mut last_title = String::new();
                let mut lid_disabled = is_lid_sleep_disabled();

                loop {
                    if last_lid_at.elapsed() >= Duration::from_secs(15) {
                        lid_disabled = is_lid_sleep_disabled();
                        last_lid_at = Instant::now();
                    }

                    let (cpu_pct, mem_pct, disk_free_bytes, disk_used_pct, batt_pct, awake) =
                        match vitals_engine.lock() {
                            Ok(mut eng) => eng.tray_vitals_extended(),
                            Err(_) => {
                                std::thread::sleep(Duration::from_secs(3));
                                continue;
                            }
                        };
                    vitals_cpu.store((cpu_pct * 10.0) as u32, Ordering::Relaxed);
                    vitals_disk.store((disk_used_pct * 10.0) as u32, Ordering::Relaxed);
                    vitals_mem.store((mem_pct * 10.0) as u32, Ordering::Relaxed);

                    let free_gb = disk_free_bytes as f64 / 1_000_000_000.0;
                    let health_label = if disk_used_pct >= 90.0 {
                        "🔴 空间告急"
                    } else if disk_used_pct >= 80.0 {
                        "🟡 偏紧张"
                    } else {
                        "🟢 健康"
                    };
                    let vline = format!(
                        "📊 CPU {:.0}% · 内存 {:.0}% · 磁盘 {:.0}%（剩 {:.1}G · {health_label}）",
                        cpu_pct, mem_pct, disk_used_pct, free_gb
                    );
                    if let Ok(mut slot) = vitals_line_shared.lock() {
                        *slot = vline.clone();
                    }

                    let cfg = vitals_cfg.lock().map(|c| c.clone()).unwrap_or_default();

                    // Refresh unified bunny dropdown menu every 9s (or immediately when collapsed state changes)
                    let state_changed = last_menu_sig.0 != cfg.organizer_collapsed
                        || last_menu_sig.1 != cfg.organizer_enabled;
                    if state_changed || last_menu_refresh.elapsed() >= Duration::from_secs(9) {
                        let next_sig = (
                            cfg.organizer_collapsed,
                            cfg.organizer_enabled,
                            vline.clone(),
                        );
                        if next_sig != last_menu_sig {
                            if let Ok(new_menu) = build_unified_tray_menu(
                                &vitals_handle,
                                &vline,
                                cfg.organizer_collapsed,
                                cfg.organizer_auto_collapse_secs,
                                cfg.organizer_enabled,
                            ) && let Some(t) = vitals_handle.tray_by_id("macpulse-tray")
                            {
                                let _ = t.set_menu(Some(new_menu));
                            }
                            last_menu_sig = next_sig;
                        }
                        last_menu_refresh = Instant::now();
                    }

                    if let Some(tray) = vitals_handle.tray_by_id("macpulse-tray") {
                        let fill_desc = match cfg.fill_metric.as_str() {
                            "memory" => format!("彩色水位=内存 {:.0}%", mem_pct),
                            "solid" => "纯实心模式".to_string(),
                            _ => format!("彩色水位=磁盘 {:.0}%（剩 {:.1} GB）", disk_used_pct, free_gb),
                        };
                        let _ = tray.set_tooltip(Some(&format!(
                            "MacPulse · 左键=下方悬浮图标栏(Ice Bar) · 右键=菜单 · 奔跑=CPU {:.0}% · {fill_desc}",
                            cpu_pct
                        )));

                        let mut parts: Vec<String> = Vec::new();
                        if cfg.show_cpu_mem {
                            parts.push(format!("{:.0}%", cpu_pct));
                        }
                        if cfg.show_disk_health && disk_free_bytes > 0 {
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
                    }

                    std::thread::sleep(Duration::from_secs(3));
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
