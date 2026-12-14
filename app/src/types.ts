export interface HostInfo {
  hostname: string;
  os_name: string;
  os_version: string;
  chip_name: string;
  arch: string;
  logical_cores: number;
  physical_cores: number;
  perf_cores: number | null;
  eff_cores: number | null;
}

export interface CoreUsage {
  index: number;
  usage: number;
  kind: string;
}

export interface CpuMetrics {
  total_usage: number;
  cores: CoreUsage[];
  load_avg_1m: number;
  load_avg_5m: number;
  load_avg_15m: number;
}

export type MemoryPressure = "nominal" | "warn" | "critical";

export interface MemoryMetrics {
  total_bytes: number;
  used_bytes: number;
  available_bytes: number;
  used_percent: number;
  swap_total_bytes: number;
  swap_used_bytes: number;
  pressure: MemoryPressure;
}

export interface NetworkMetrics {
  rx_bytes_per_sec: number;
  tx_bytes_per_sec: number;
  total_rx_bytes: number;
  total_tx_bytes: number;
  active_interface: string | null;
}

export interface DiskSummary {
  name: string;
  mount_point: string;
  fs_type: string;
  total_bytes: number;
  available_bytes: number;
  used_bytes: number;
  used_percent: number;
}

export interface BatteryInfo {
  present: boolean;
  percent: number | null;
  charging: boolean;
  plugged_in: boolean;
  remaining: string | null;
  cycle_count: number | null;
  health_percent: number | null;
  temperature_c: number | null;
  power_watts: number | null;
}

export interface SystemSnapshot {
  timestamp_ms: number;
  uptime_secs: number;
  host: HostInfo;
  cpu: CpuMetrics;
  memory: MemoryMetrics;
  network: NetworkMetrics;
  disk: DiskSummary;
  battery: BatteryInfo;
}

export type ProcessCategory = "app" | "dev" | "system";

export interface ProcessEntry {
  pid: number;
  parent_pid: number | null;
  name: string;
  app_name: string;
  bundle_path: string | null;
  category: ProcessCategory;
  cpu_percent: number;
  cpu_normalized: number;
  memory_bytes: number;
  disk_read_bytes: number;
  disk_written_bytes: number;
  cmd: string;
  cwd: string | null;
  exe: string | null;
  run_time_secs: number;
  status: string;
  frozen: boolean;
}

export interface AppGroup {
  id: string;
  name: string;
  bundle_path: string | null;
  category: ProcessCategory;
  main_pid: number;
  process_count: number;
  frozen_count: number;
  is_frozen: boolean;
  cpu_percent: number;
  cpu_normalized: number;
  memory_bytes: number;
  disk_read_bytes: number;
  disk_written_bytes: number;
  pids: number[];
  processes: ProcessEntry[];
}

export interface ProcessSnapshot {
  total_processes: number;
  total_groups: number;
  groups: AppGroup[];
}

export interface PortEntry {
  port: number;
  protocol: string;
  address: string;
  pid: number;
  process_name: string;
  app_name: string | null;
  cmd: string;
  cwd: string | null;
  memory_bytes: number;
  cpu_percent: number;
  is_dev: boolean;
  url: string | null;
}

export interface KillResult {
  pid: number;
  success: boolean;
  error: string | null;
}

export interface SleepGuardStatus {
  active: boolean;
  pid: number | null;
  elapsed_secs: number | null;
  remaining_secs: number | null;
  duration_secs: number | null;
}

export interface DiskNode {
  name: string;
  path: string;
  size_bytes: number;
  file_count: number;
  is_dir: boolean;
  children: DiskNode[];
}

export interface DiskScanResult {
  root: DiskNode;
  total_bytes: number;
  total_files: number;
  total_dirs: number;
  elapsed_ms: number;
  skipped_entries: number;
}

export type CleanCategory = "artifacts" | "pkg_cache" | "xcode" | "app_cache";

export type SafetyLevel = "recommended" | "caution" | "review";

export interface CleanItem {
  id: string;
  name: string;
  category: CleanCategory;
  path: string;
  size_bytes: number;
  file_count: number;
  modified_days_ago: number | null;
  safe: boolean;
  safety: SafetyLevel;
  hint: string;
  impact: string;
}

export interface InspectedChild {
  name: string;
  path: string;
  is_dir: boolean;
  size_bytes: number;
  file_count: number;
  modified_days_ago: number | null;
  safety: SafetyLevel;
  advice: string;
}

export interface CleanScanResult {
  items: CleanItem[];
  total_reclaimable_bytes: number;
  safe_reclaimable_bytes: number;
  elapsed_ms: number;
}

export interface TrashItemResult {
  path: string;
  reclaimed_bytes: number;
  success: boolean;
  error: string | null;
}

export interface LargeFileEntry {
  name: string;
  path: string;
  extension: string;
  kind: string;
  size_bytes: number;
  modified_days_ago: number | null;
}

export interface LargeFilesResult {
  root_path: string;
  min_bytes: number;
  files: LargeFileEntry[];
  total_bytes: number;
  scanned_files: number;
  elapsed_ms: number;
}

export interface FragmentedDirEntry {
  name: string;
  path: string;
  tiny_file_count: number;
  total_file_count: number;
  total_bytes: number;
  avg_file_bytes: number;
  modified_days_ago: number | null;
}

export interface FragmentedDirsResult {
  root_path: string;
  min_files: number;
  max_file_bytes: number;
  dirs: FragmentedDirEntry[];
  total_tiny_files: number;
  total_bytes: number;
  elapsed_ms: number;
}

export interface FileTypeBucket {
  kind: string;
  label: string;
  hint: string;
  total_bytes: number;
  file_count: number;
  files: LargeFileEntry[];
}

export interface DiskInsightsResult {
  root_path: string;
  total_bytes: number;
  scanned_files: number;
  elapsed_ms: number;
  categories: FileTypeBucket[];
  large_files: LargeFileEntry[];
  fragmented_dirs: FragmentedDirEntry[];
}

export interface InstalledApp {
  id: string;
  name: string;
  localized_name?: string | null;
  bundle_id: string | null;
  version: string | null;
  arch: string;
  path: string;
  size_bytes: number;
  modified_days_ago: number | null;
  running: boolean;
  running_pids: number[];
}

export interface AppLeftover {
  name: string;
  path: string;
  kind: string;
  size_bytes: number;
  requires_admin: boolean;
}

export interface OrphanLeftover {
  name: string;
  path: string;
  kind: string;
  size_bytes: number;
  modified_days_ago: number | null;
}

export interface OrphanScanResult {
  items: OrphanLeftover[];
  total_bytes: number;
  elapsed_ms: number;
}

export interface AppUninstallPlan {
  app: InstalledApp;
  leftovers: AppLeftover[];
  total_size_bytes: number;
  elapsed_ms: number;
}

export interface InstalledAppsResult {
  apps: InstalledApp[];
  total_size_bytes: number;
  elapsed_ms: number;
}

export interface UninstallItemResult {
  path: string;
  reclaimed_bytes: number;
  success: boolean;
  error: string | null;
}

export interface ToolboxState {
  lid_sleep_disabled: boolean;
  show_hidden_files: boolean;
  show_desktop_icons: boolean;
  screenshot_format: string;
  screenshot_no_shadow: boolean;
}

export interface OutboundConn {
  pid: number;
  process_name: string;
  app_name: string | null;
  local_addr: string;
  remote_addr: string;
  remote_port: number;
  memory_bytes: number;
  is_local_loopback: boolean;
}

export interface DuplicateFileEntry {
  name: string;
  path: string;
  modified_days_ago: number | null;
}

export interface DuplicateGroup {
  hash: string;
  size_bytes: number;
  wasted_bytes: number;
  files: DuplicateFileEntry[];
}

export interface DuplicateScanResult {
  root_path: string;
  min_bytes: number;
  groups: DuplicateGroup[];
  total_wasted_bytes: number;
  duplicate_file_count: number;
  scanned_files: number;
  elapsed_ms: number;
}

export type StartupScope =
  | "login_item"
  | "user_agent"
  | "system_agent"
  | "system_daemon";

export type StartupKind =
  | "login_app"
  | "app_helper"
  | "dev_service"
  | "system_daemon";

export interface StartupItem {
  id: string;
  label: string;
  name: string;
  app_name: string | null;
  plist_path: string;
  program: string | null;
  scope: StartupScope;
  kind: StartupKind;
  run_at_load: boolean;
  keep_alive: boolean;
  disabled: boolean;
  loaded: boolean;
  pid: number | null;
  is_orphan: boolean;
  can_manage: boolean;
  requires_admin: boolean;
  description: string;
}

export interface StartupScanResult {
  items: StartupItem[];
  app_count: number;
  daemon_count: number;
  orphan_count: number;
  running_count: number;
  elapsed_ms: number;
}

export interface DeleteProgressEvent {
  label: string;
  current: number;
  total: number;
  current_name: string;
  current_path: string;
  reclaimed_bytes: number;
  succeeded: number;
  failed: number;
  done: boolean;
}

export type MenuBarPet = "rabbit" | "cat" | "dog" | "pulse";
export type MenuBarFillMetric = "disk" | "memory" | "solid";
export type MenuBarLeftClickMode = "ice_bar" | "expand_top";

export interface MenuBarConfig {
  pet: MenuBarPet;
  fill_metric: MenuBarFillMetric;
  show_cpu_mem: boolean;
  show_disk_health: boolean;
  show_battery: boolean;
  organizer_enabled: boolean;
  organizer_collapsed: boolean;
  organizer_auto_collapse_secs: number;
  left_click_mode: MenuBarLeftClickMode;
  hover_show_ice_bar: boolean;
}

export interface NotchDisplayStatus {
  supported: boolean;
  notch_hidden: boolean;
  current_resolution: string;
  alternate_resolution: string;
}

export interface SleepBlocker {
  pid: number;
  process_name: string;
  assertion_type: string;
  reason: string;
  duration_text: string;
  duration_secs: number;
  blocks_sleep: boolean;
  is_system: boolean;
}

export interface WakeEvent {
  timestamp: string;
  kind: "dark_wake" | "wake" | "sleep" | string;
  reason_raw: string;
  reason_label: string;
  power_source: string;
  charge_percent: number | null;
  duration_secs: number | null;
}

export interface WakeCulprit {
  label: string;
  count: number;
}

export interface SleepAuditReport {
  blockers: SleepBlocker[];
  active_sleep_blocker_count: number;
  recent_events: WakeEvent[];
  dark_wake_count: number;
  full_wake_count: number;
  last_cycle_dark_wakes: number | null;
  top_culprits: WakeCulprit[];
  elapsed_ms: number;
}

export type XrayCategory =
  | "snapshot"
  | "im_container"
  | "dev_vm"
  | "backup_system"
  | "container_bloat";

export interface ApfsSnapshotItem {
  name: string;
  uuid: string | null;
  kind: "time_machine" | "os_update" | "other" | string;
  date_tag: string | null;
  purgeable: boolean;
  deletable: boolean;
  note: string | null;
}

export interface XrayCulprit {
  id: string;
  name: string;
  category: XrayCategory;
  path: string;
  size_bytes: number;
  file_count: number;
  explanation: string;
  action_hint: string;
  can_trash: boolean;
}

export interface SystemDataXrayResult {
  snapshots: ApfsSnapshotItem[];
  tm_snapshot_count: number;
  os_snapshot_count: number;
  items: XrayCulprit[];
  total_decoded_bytes: number;
  im_bytes: number;
  dev_vm_bytes: number;
  backup_system_bytes: number;
  container_bloat_bytes: number;
  elapsed_ms: number;
}

export interface SnapshotActionResult {
  success: boolean;
  message: string;
}

export interface ZombieBuildItem {
  id: string;
  project_name: string;
  project_path: string;
  artifact_name: string;
  artifact_kind: string;
  path: string;
  size_bytes: number;
  file_count: number;
  days_stale: number;
  is_zombie: boolean;
  hint: string;
}

export interface AiModelItem {
  id: string;
  provider: string;
  name: string;
  path: string;
  size_bytes: number;
  file_count: number;
  modified_days_ago: number | null;
  hint: string;
  can_trash: boolean;
}

export interface DevAiRadarResult {
  scanned_roots: string[];
  stale_days_threshold: number;
  zombie_builds: ZombieBuildItem[];
  ai_models: AiModelItem[];
  total_builds_bytes: number;
  total_zombie_bytes: number;
  zombie_count: number;
  total_ai_bytes: number;
  elapsed_ms: number;
}
