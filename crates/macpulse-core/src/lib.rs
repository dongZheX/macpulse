pub mod apps;
pub mod disk;
pub mod fastwalk;
pub mod format;
pub mod ports;
pub mod power;
pub mod process;
pub mod radar;
pub mod startup;
pub mod system;
pub mod tools;
pub mod xray;

use crate::apps::{
    AppUninstallPlan, InstalledAppsResult, OrphanScanResult, UninstallItemResult,
    inspect_app_uninstall, list_installed_apps, scan_orphaned_leftovers, uninstall_paths,
    uninstall_paths_with_quit,
};
use crate::disk::{
    CleanScanResult, DiskInsightsResult, DiskScanResult, DuplicateScanResult, FragmentedDirsResult,
    LargeFilesResult, TrashItemResult, expand_tilde, find_duplicate_files, scan_cleanable,
    scan_directory, scan_disk_insights, scan_fragmented_dirs, scan_large_files, trash_paths,
};

use crate::ports::{
    OutboundConn, PortEntry, kill_by_port, list_listening_ports, list_outbound_connections,
};
use crate::power::{SleepAuditReport, SleepGuard, SleepGuardStatus, audit_sleep};
use crate::process::{
    KillResult, ProcessSnapshot, ProcessSort, collect_process_snapshot, freeze_or_thaw_pid,
    freeze_or_thaw_pids, kill_pid, kill_pids,
};
use crate::radar::{DevAiRadarResult, scan_dev_ai_radar};
use crate::startup::{StartupScanResult, list_startup_items};
use crate::system::{
    BatteryCache, CoreUsage, CpuMetrics, HostInfo, MemoryMetrics, NetworkTracker, SystemSnapshot,
    collect_host_info, collect_root_disk, read_memory_pressure,
};
use crate::xray::{SystemDataXrayResult, scan_system_data_xray};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::{
    CpuRefreshKind, Disks, MemoryRefreshKind, Networks, ProcessRefreshKind, ProcessesToUpdate,
    RefreshKind, System,
};

/// Unified stateful engine shared by `macpulse-cli` and the Tauri desktop/menu-bar app.
pub struct MacPulseEngine {
    sys: System,
    networks: Networks,
    disks: Disks,
    last_disk_refresh: Option<Instant>,
    host: HostInfo,
    net_tracker: NetworkTracker,
    battery_cache: BatteryCache,
    sleep_guard: SleepGuard,
}

impl Default for MacPulseEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl MacPulseEngine {
    pub fn new() -> Self {
        let refresh = RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::everything())
            .with_memory(MemoryRefreshKind::everything());
        let mut sys = System::new_with_specifics(refresh);
        // Seed process entries once so the very next refresh populates old_utime/old_stime baselines.
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            false,
            ProcessRefreshKind::nothing().with_cpu(),
        );
        let networks = Networks::new_with_refreshed_list();
        let disks = Disks::new_with_refreshed_list();
        let host = collect_host_info(&sys);
        let mut net_tracker = NetworkTracker::new();
        // Prime the network baseline so the first subsequent sample calculates real speed.
        let _ = net_tracker.sample(&networks);

        Self {
            sys,
            networks,
            disks,
            last_disk_refresh: Some(Instant::now()),
            host,
            net_tracker,
            battery_cache: BatteryCache::new(),
            sleep_guard: SleepGuard::new(),
        }
    }

    pub fn host_info(&self) -> &HostInfo {
        &self.host
    }

    /// Ultra-lightweight sample for the macOS Menu Bar tray (CPU% + Memory% + SleepGuard only,
    /// zero disk/network/battery subprocess overhead).
    pub fn tray_vitals(&mut self) -> (f32, f32, bool) {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        let total_mem = self.sys.total_memory();
        let used_mem = self.sys.used_memory();
        let mem_pct = if total_mem > 0 {
            (used_mem as f64 / total_mem as f64 * 100.0) as f32
        } else {
            0.0
        };
        let awake = self.sleep_guard.status().active;
        (self.sys.global_cpu_usage(), mem_pct, awake)
    }

    /// Extended lightweight tray sample including cached APFS disk free/percent,
    /// zero-subprocess memory pressure, and optional 30s-cached battery percent (skipped when hidden).
    pub fn tray_vitals_extended(&mut self, need_battery: bool) -> (f32, f32, u64, f32, Option<u8>, bool) {
        let (cpu_pct, mem_pct, awake) = self.tray_vitals();
        if self
            .last_disk_refresh
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(10))
        {
            self.disks.refresh(true);
            self.last_disk_refresh = Some(Instant::now());
        }
        let disk = collect_root_disk(&self.disks);
        let batt_pct = if need_battery {
            let batt = self.battery_cache.get();
            if batt.present { batt.percent } else { None }
        } else {
            None
        };
        (
            cpu_pct,
            mem_pct,
            disk.available_bytes,
            disk.used_percent,
            batt_pct,
            awake,
        )
    }

    /// Refresh CPU, memory, network, and root disk metrics and return a snapshot.
    pub fn system_snapshot(&mut self) -> SystemSnapshot {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.networks.refresh(true);
        if self
            .last_disk_refresh
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(10))
        {
            self.disks.refresh(true);
            self.last_disk_refresh = Some(Instant::now());
        }

        let eff_count = self.host.eff_cores.unwrap_or(0);
        let perf_count = self.host.perf_cores.unwrap_or(0);
        let has_hybrid = eff_count > 0 && perf_count > 0;

        let cores: Vec<CoreUsage> = self
            .sys
            .cpus()
            .iter()
            .enumerate()
            .map(|(idx, c)| {
                let kind = if has_hybrid {
                    // On Apple Silicon, macOS typically orders E-cores first or P-cores first depending on generation,
                    // perflevel0 is P-cores and perflevel1 is E-cores.
                    if idx < eff_count { "E" } else { "P" }
                } else {
                    "C"
                };
                CoreUsage {
                    index: idx,
                    usage: c.cpu_usage(),
                    kind: kind.to_string(),
                }
            })
            .collect();

        let load = System::load_average();
        let cpu = CpuMetrics {
            total_usage: self.sys.global_cpu_usage(),
            cores,
            load_avg_1m: load.one,
            load_avg_5m: load.five,
            load_avg_15m: load.fifteen,
        };

        let total_mem = self.sys.total_memory();
        let used_mem = self.sys.used_memory();
        let avail_mem = self.sys.available_memory();
        let used_percent = if total_mem > 0 {
            (used_mem as f64 / total_mem as f64 * 100.0) as f32
        } else {
            0.0
        };

        let memory = MemoryMetrics {
            total_bytes: total_mem,
            used_bytes: used_mem,
            available_bytes: avail_mem,
            used_percent,
            swap_total_bytes: self.sys.total_swap(),
            swap_used_bytes: self.sys.used_swap(),
            pressure: read_memory_pressure(used_percent),
        };

        let network = self.net_tracker.sample(&self.networks);
        let disk = collect_root_disk(&self.disks);
        let battery = self.battery_cache.get();
        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);

        SystemSnapshot {
            timestamp_ms,
            uptime_secs: System::uptime(),
            host: self.host.clone(),
            cpu,
            memory,
            network,
            disk,
            battery,
        }
    }

    /// Refresh all running processes and return an App-grouped snapshot.
    /// Uses targeted `ProcessRefreshKind` (skips unused `environ()`/`root()`/`user()` to save MBs of RAM).
    pub fn process_snapshot(
        &mut self,
        sort: ProcessSort,
        filter: Option<&str>,
    ) -> ProcessSnapshot {
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_disk_usage()
                .with_cmd(sysinfo::UpdateKind::OnlyIfNotSet)
                .with_exe(sysinfo::UpdateKind::OnlyIfNotSet)
                .with_cwd(sysinfo::UpdateKind::OnlyIfNotSet),
        );
        collect_process_snapshot(&self.sys, self.host.logical_cores, sort, filter)
    }

    /// List all listening TCP ports enriched with process info (cwd, cmd, memory, app name).
    pub fn listening_ports(&mut self, filter: Option<&str>) -> Result<Vec<PortEntry>, String> {
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_memory()
                .with_cmd(sysinfo::UpdateKind::OnlyIfNotSet)
                .with_exe(sysinfo::UpdateKind::OnlyIfNotSet)
                .with_cwd(sysinfo::UpdateKind::OnlyIfNotSet),
        );
        list_listening_ports(&self.sys, filter)
    }

    /// List active ESTABLISHED TCP outbound connections enriched with app/process info.
    pub fn outbound_connections(&mut self, filter: Option<&str>) -> Result<Vec<OutboundConn>, String> {
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_memory()
                .with_exe(sysinfo::UpdateKind::OnlyIfNotSet),
        );
        list_outbound_connections(&self.sys, filter)
    }

    pub fn kill_pid(&self, pid: u32, force: bool) -> KillResult {
        kill_pid(pid, force)
    }

    pub fn kill_pids(&self, pids: &[u32], force: bool) -> Vec<KillResult> {
        kill_pids(pids, force)
    }

    pub fn freeze_pid(&self, pid: u32) -> KillResult {
        freeze_or_thaw_pid(pid, true)
    }

    pub fn thaw_pid(&self, pid: u32) -> KillResult {
        freeze_or_thaw_pid(pid, false)
    }

    pub fn freeze_pids(&self, pids: &[u32]) -> Vec<KillResult> {
        freeze_or_thaw_pids(pids, true)
    }

    pub fn thaw_pids(&self, pids: &[u32]) -> Vec<KillResult> {
        freeze_or_thaw_pids(pids, false)
    }

    pub fn kill_port(&mut self, port: u16, force: bool) -> Result<Vec<KillResult>, String> {
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        kill_by_port(&self.sys, port, force)
    }

    pub fn sleep_guard_status(&mut self) -> SleepGuardStatus {
        self.sleep_guard.status()
    }

    pub fn toggle_sleep_guard(&mut self, duration_secs: Option<u64>) -> Result<SleepGuardStatus, String> {
        self.sleep_guard.toggle(duration_secs)
    }

    pub fn set_sleep_guard(
        &mut self,
        active: bool,
        duration_secs: Option<u64>,
    ) -> Result<SleepGuardStatus, String> {
        if active {
            self.sleep_guard.enable(duration_secs)
        } else {
            Ok(self.sleep_guard.disable())
        }
    }

    /// Scan a directory in parallel using APFS physical block sizes.
    pub fn scan_disk(
        &self,
        path: &str,
        max_depth: usize,
        max_children: usize,
    ) -> Result<DiskScanResult, String> {
        let expanded = expand_tilde(path);
        scan_directory(&expanded, max_depth, max_children)
    }

    /// Discover reclaimable developer build artifacts & macOS caches.
    pub fn scan_cleanable(&self, min_size_bytes: u64) -> CleanScanResult {
        scan_cleanable(min_size_bytes)
    }

    /// Safely move selected paths to macOS Trash.
    pub fn trash_paths(&self, paths: &[String]) -> Vec<TrashItemResult> {
        trash_paths(paths)
    }

    /// Find individual large files (`>= min_bytes`) with APFS physical sizing.
    pub fn scan_large_files(
        &self,
        path: &str,
        min_bytes: u64,
        older_days: Option<u64>,
        limit: usize,
        include_library: bool,
    ) -> Result<LargeFilesResult, String> {
        let expanded = expand_tilde(path);
        scan_large_files(&expanded, min_bytes, older_days, limit, include_library)
    }

    /// Find fragmented directories containing dense clusters of tiny files.
    pub fn scan_fragmented_dirs(
        &self,
        path: &str,
        min_files: u64,
        max_file_bytes: u64,
        limit: usize,
        include_library: bool,
    ) -> Result<FragmentedDirsResult, String> {
        let expanded = expand_tilde(path);
        scan_fragmented_dirs(&expanded, min_files, max_file_bytes, limit, include_library)
    }

    /// Single-pass parallel scan producing file-type categories, large files, and tiny-file hotspots.
    pub fn scan_disk_insights(
        &self,
        path: &str,
        min_large_bytes: u64,
        min_tiny_files: u64,
        max_tiny_bytes: u64,
        include_library: bool,
    ) -> Result<DiskInsightsResult, String> {
        let expanded = expand_tilde(path);
        scan_disk_insights(
            &expanded,
            min_large_bytes,
            min_tiny_files,
            max_tiny_bytes,
            include_library,
        )
    }

    /// List installed macOS apps in `/Applications` and `~/Applications`.
    pub fn list_installed_apps(&self) -> InstalledAppsResult {
        list_installed_apps()
    }

    /// Inspect an app bundle and discover all of its `~/Library/*` leftovers.
    pub fn inspect_app_uninstall(&self, app_path: &str) -> Result<AppUninstallPlan, String> {
        let expanded = expand_tilde(app_path);
        inspect_app_uninstall(&expanded)
    }

    /// Safely move an app bundle and/or selected leftover paths to macOS Trash.
    pub fn uninstall_paths(&self, paths: &[String]) -> Vec<UninstallItemResult> {
        uninstall_paths(paths)
    }

    /// Safely quit running app processes first, then move selected paths to macOS Trash.
    pub fn uninstall_paths_with_quit(
        &self,
        paths: &[String],
        quit_pids: &[u32],
        force_quit: bool,
    ) -> Vec<UninstallItemResult> {
        uninstall_paths_with_quit(paths, quit_pids, force_quit)
    }

    /// Pearcleaner-style Orphaned Leftover Hunter: find ~/Library folders from already-deleted apps.
    pub fn scan_orphaned_leftovers(&self, min_size_bytes: u64) -> OrphanScanResult {
        scan_orphaned_leftovers(min_size_bytes)
    }

    /// 3-stage ultra-fast duplicate file finder powered by `getattrlistbulk(2)`.
    pub fn find_duplicate_files(
        &self,
        path: &str,
        min_bytes: u64,
        include_library: bool,
        limit_groups: usize,
    ) -> Result<DuplicateScanResult, String> {
        let expanded = expand_tilde(path);
        find_duplicate_files(&expanded, min_bytes, include_library, limit_groups)
    }

    /// Scan user & system macOS LaunchAgents / LaunchDaemons with orphan detection.
    pub fn list_startup_items(&self) -> StartupScanResult {
        list_startup_items()
    }

    /// Audit active sleep-blocking assertions and recent DarkWake / Wake history.
    pub fn audit_sleep(&self, max_events: usize) -> SleepAuditReport {
        audit_sleep(max_events)
    }

    /// System Data X-Ray: decode macOS "System Data" into APFS snapshots, IM containers, VMs, and caches.
    pub fn scan_system_data_xray(&self, min_size_bytes: u64) -> SystemDataXrayResult {
        scan_system_data_xray(min_size_bytes)
    }

    /// AI Model & Zombie Build Radar: find dormant build directories and local LLM weights.
    pub fn scan_dev_ai_radar(
        &self,
        custom_root: Option<&str>,
        stale_days: u64,
        min_size_bytes: u64,
    ) -> DevAiRadarResult {
        scan_dev_ai_radar(custom_root, stale_days, min_size_bytes)
    }
}
