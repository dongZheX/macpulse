use crate::fastwalk::{BulkObjKind, read_dir_bulk};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskNode {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub is_dir: bool,
    pub children: Vec<DiskNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskScanResult {
    pub root: DiskNode,
    pub total_bytes: u64,
    pub total_files: u64,
    pub total_dirs: u64,
    pub elapsed_ms: u64,
    pub skipped_entries: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanCategory {
    Artifacts,
    PkgCache,
    Xcode,
    AppCache,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyLevel {
    /// Zero risk — auto-rebuilt caches, old build outputs, installer leftovers.
    Recommended,
    /// Low/medium side-effect — e.g. recent project build dir or IM media cache.
    Caution,
    /// User must review — e.g. ML models, Xcode archives, databases.
    Review,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanItem {
    pub id: String,
    pub name: String,
    pub category: CleanCategory,
    pub path: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub modified_days_ago: Option<u64>,
    pub safe: bool,
    pub safety: SafetyLevel,
    pub hint: String,
    pub impact: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InspectedChild {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub file_count: u64,
    pub modified_days_ago: Option<u64>,
    pub safety: SafetyLevel,
    pub advice: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanScanResult {
    pub items: Vec<CleanItem>,
    pub total_reclaimable_bytes: u64,
    pub safe_reclaimable_bytes: u64,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrashItemResult {
    pub path: String,
    pub reclaimed_bytes: u64,
    pub success: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteProgressEvent {
    pub label: String,
    pub current: usize,
    pub total: usize,
    pub current_name: String,
    pub current_path: String,
    pub reclaimed_bytes: u64,
    pub succeeded: usize,
    pub failed: usize,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LargeFileEntry {
    pub name: String,
    pub path: String,
    pub extension: String,
    pub kind: String,
    pub size_bytes: u64,
    pub modified_days_ago: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LargeFilesResult {
    pub root_path: String,
    pub min_bytes: u64,
    pub files: Vec<LargeFileEntry>,
    pub total_bytes: u64,
    pub scanned_files: u64,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FragmentedDirEntry {
    pub name: String,
    pub path: String,
    pub tiny_file_count: u64,
    pub total_file_count: u64,
    pub total_bytes: u64,
    pub avg_file_bytes: u64,
    pub modified_days_ago: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FragmentedDirsResult {
    pub root_path: String,
    pub min_files: u64,
    pub max_file_bytes: u64,
    pub dirs: Vec<FragmentedDirEntry>,
    pub total_tiny_files: u64,
    pub total_bytes: u64,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileTypeBucket {
    pub kind: String,
    pub label: String,
    pub hint: String,
    pub total_bytes: u64,
    pub file_count: u64,
    pub files: Vec<LargeFileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskInsightsResult {
    pub root_path: String,
    pub total_bytes: u64,
    pub scanned_files: u64,
    pub elapsed_ms: u64,
    pub categories: Vec<FileTypeBucket>,
    pub large_files: Vec<LargeFileEntry>,
    pub fragmented_dirs: Vec<FragmentedDirEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateFileEntry {
    pub name: String,
    pub path: String,
    pub modified_days_ago: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateGroup {
    pub hash: String,
    pub size_bytes: u64,
    pub wasted_bytes: u64,
    pub files: Vec<DuplicateFileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateScanResult {
    pub root_path: String,
    pub min_bytes: u64,
    pub groups: Vec<DuplicateGroup>,
    pub total_wasted_bytes: u64,
    pub duplicate_file_count: usize,
    pub scanned_files: u64,
    pub elapsed_ms: u64,
}

/// Physical APFS size on disk (avoids over-reporting sparse files & VM images).
#[inline]
fn physical_size(meta: &fs::Metadata) -> u64 {
    let blk_bytes = meta.blocks().saturating_mul(512);
    if blk_bytes == 0 && meta.len() > 0 {
        // Inline small files / APFS compressed edge case
        meta.len()
    } else {
        blk_bytes
    }
}

fn modified_days_ago(meta: &fs::Metadata) -> Option<u64> {
    let mtime = meta.modified().ok()?;
    let elapsed = SystemTime::now().duration_since(mtime).ok()?;
    Some(elapsed.as_secs() / 86_400)
}

const INODE_SHARDS: usize = 64;

struct WalkStats {
    root_dev: u64,
    total_files: AtomicU64,
    total_dirs: AtomicU64,
    skipped: AtomicU64,
    /// Sharded inode sets eliminate cross-thread mutex contention on hardlink-heavy trees (conda/pnpm).
    seen_inodes: Vec<Mutex<HashSet<(u64, u64)>>>,
}

impl WalkStats {
    fn new(root_dev: u64) -> Self {
        let mut seen_inodes = Vec::with_capacity(INODE_SHARDS);
        for _ in 0..INODE_SHARDS {
            seen_inodes.push(Mutex::new(HashSet::new()));
        }
        Self {
            root_dev,
            total_files: AtomicU64::new(0),
            total_dirs: AtomicU64::new(0),
            skipped: AtomicU64::new(0),
            seen_inodes,
        }
    }

    /// Deduplicate hardlinked files (nlink > 1) so APFS/TimeMachine/conda links aren't double-counted.
    #[inline]
    fn should_count_inode(&self, meta: &fs::Metadata) -> bool {
        self.should_count_raw(meta.dev(), meta.ino(), meta.nlink() as u32)
    }

    #[inline]
    fn should_count_raw(&self, dev: u64, ino: u64, nlink: u32) -> bool {
        if nlink <= 1 {
            return true;
        }
        let shard = &self.seen_inodes[(ino as usize) & (INODE_SHARDS - 1)];
        if let Ok(mut guard) = shard.lock() {
            guard.insert((dev, ino))
        } else {
            true
        }
    }
}

/// Ultra-fast recursive size calculation powered by macOS `getattrlistbulk(2)`:
/// Zero per-file `stat()` syscalls and zero `PathBuf` allocations for leaf files!
fn fast_dir_totals(path: &Path, stats: &WalkStats) -> (u64, u64) {
    fast_dir_totals_depth(path, 0, stats)
}

fn fast_dir_totals_depth(path: &Path, depth: usize, stats: &WalkStats) -> (u64, u64) {
    let mut subdirs = Vec::new();
    let mut size = 0u64;
    let mut files = 0u64;

    let res = read_dir_bulk(path, |e| {
        if e.dev != 0 && e.dev != stats.root_dev {
            return;
        }
        match e.kind {
            BulkObjKind::Dir => {
                stats.total_dirs.fetch_add(1, Ordering::Relaxed);
                subdirs.push(path.join(&e.name));
            }
            BulkObjKind::File => {
                if stats.should_count_raw(e.dev, e.ino, e.nlink) {
                    size = size.saturating_add(e.size_bytes);
                    files += 1;
                    stats.total_files.fetch_add(1, Ordering::Relaxed);
                }
            }
            _ => {}
        }
    });

    if res.is_err() {
        stats.skipped.fetch_add(1, Ordering::Relaxed);
        return (0, 0);
    }

    if !subdirs.is_empty() {
        let (sub_size, sub_files) = if depth < 4 && subdirs.len() > 1 {
            subdirs
                .par_iter()
                .map(|d| fast_dir_totals_depth(d, depth + 1, stats))
                .reduce(|| (0, 0), |(a1, a2), (b1, b2)| (a1 + b1, a2 + b2))
        } else {
            let mut acc_s = 0u64;
            let mut acc_f = 0u64;
            for d in &subdirs {
                let (s, f) = fast_dir_totals_depth(d, depth + 1, stats);
                acc_s = acc_s.saturating_add(s);
                acc_f = acc_f.saturating_add(f);
            }
            (acc_s, acc_f)
        };
        size = size.saturating_add(sub_size);
        files = files.saturating_add(sub_files);
    }

    (size, files)
}

fn scan_node(
    path: &Path,
    depth: usize,
    max_depth: usize,
    max_children: usize,
    skip_tcc_top: bool,
    stats: &WalkStats,
) -> DiskNode {
    const TCC_DIRS: &[&str] = &["Desktop", "Documents", "Downloads", "Pictures", "Movies", "Music"];
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string());

    let entries = match fs::read_dir(path) {
        Ok(rd) => rd,
        Err(_) => {
            stats.skipped.fetch_add(1, Ordering::Relaxed);
            return DiskNode {
                name,
                path: path.to_string_lossy().to_string(),
                size_bytes: 0,
                file_count: 0,
                is_dir: true,
                children: Vec::new(),
            };
        }
    };

    let raw_paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();

    let mut children: Vec<DiskNode> = raw_paths
        .par_iter()
        .filter_map(|p| {
            let Ok(meta) = fs::symlink_metadata(p) else {
                stats.skipped.fetch_add(1, Ordering::Relaxed);
                return None;
            };
            if meta.file_type().is_symlink() || meta.dev() != stats.root_dev {
                return None;
            }
            let child_name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();

            if meta.is_dir() {
                if depth == 0 && skip_tcc_top && TCC_DIRS.contains(&child_name.as_str()) {
                    stats.skipped.fetch_add(1, Ordering::Relaxed);
                    return None;
                }
                stats.total_dirs.fetch_add(1, Ordering::Relaxed);
                if depth < max_depth {
                    Some(scan_node(
                        p,
                        depth + 1,
                        max_depth,
                        max_children,
                        false,
                        stats,
                    ))
                } else {
                    let (sz, fc) = fast_dir_totals(p, stats);
                    Some(DiskNode {
                        name: child_name,
                        path: p.to_string_lossy().to_string(),
                        size_bytes: sz,
                        file_count: fc,
                        is_dir: true,
                        children: Vec::new(),
                    })
                }
            } else if meta.is_file() && stats.should_count_inode(&meta) {
                stats.total_files.fetch_add(1, Ordering::Relaxed);
                Some(DiskNode {
                    name: child_name,
                    path: p.to_string_lossy().to_string(),
                    size_bytes: physical_size(&meta),
                    file_count: 1,
                    is_dir: false,
                    children: Vec::new(),
                })
            } else {
                None
            }
        })
        .collect();

    let total_size: u64 = children.iter().map(|c| c.size_bytes).sum();
    let total_files: u64 = children.iter().map(|c| c.file_count).sum();

    children.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));

    // Keep top `max_children` entries and roll remaining small items into a synthetic bucket if needed.
    if children.len() > max_children {
        let rest = children.split_off(max_children);
        let rest_size: u64 = rest.iter().map(|c| c.size_bytes).sum();
        let rest_files: u64 = rest.iter().map(|c| c.file_count).sum();
        if rest_size > 0 {
            children.push(DiskNode {
                name: format!("({} smaller items)", rest.len()),
                path: path.to_string_lossy().to_string(),
                size_bytes: rest_size,
                file_count: rest_files,
                is_dir: false,
                children: Vec::new(),
            });
        }
    }

    DiskNode {
        name,
        path: path.to_string_lossy().to_string(),
        size_bytes: total_size,
        file_count: total_files,
        is_dir: true,
        children,
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Expand leading `~` into the current user's home directory.
pub fn expand_tilde(raw: &str) -> PathBuf {
    if raw == "~" {
        home_dir()
    } else if let Some(rest) = raw.strip_prefix("~/") {
        home_dir().join(rest)
    } else {
        PathBuf::from(raw)
    }
}

/// Scan a directory in parallel using APFS physical block sizes and return a trimmed tree.
pub fn scan_directory(
    target: &Path,
    max_depth: usize,
    max_children: usize,
) -> Result<DiskScanResult, String> {
    let start = Instant::now();
    let canonical = fs::canonicalize(target)
        .map_err(|e| format!("Cannot access {}: {e}", target.display()))?;
    let meta = fs::symlink_metadata(&canonical)
        .map_err(|e| format!("Cannot stat {}: {e}", canonical.display()))?;

    if !meta.is_dir() {
        return Err(format!("{} is not a directory", canonical.display()));
    }

    let stats = WalkStats::new(meta.dev());
    stats.total_dirs.fetch_add(1, Ordering::Relaxed);
    let home = fs::canonicalize(home_dir()).unwrap_or_else(|_| home_dir());
    let skip_tcc_top = canonical == home && !has_full_disk_access();

    let root = scan_node(
        &canonical,
        0,
        max_depth.clamp(1, 5),
        max_children.clamp(8, 60),
        skip_tcc_top,
        &stats,
    );

    Ok(DiskScanResult {
        total_bytes: root.size_bytes,
        total_files: stats.total_files.load(Ordering::Relaxed),
        total_dirs: stats.total_dirs.load(Ordering::Relaxed),
        elapsed_ms: start.elapsed().as_millis() as u64,
        skipped_entries: stats.skipped.load(Ordering::Relaxed),
        root,
    })
}

/// Compute physical size & file count of a single path quickly in parallel.
pub fn dir_size_fast(path: &Path) -> (u64, u64) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return (0, 0);
    };
    if meta.is_file() {
        return (physical_size(&meta), 1);
    }
    if !meta.is_dir() {
        return (0, 0);
    }
    let stats = WalkStats::new(meta.dev());
    fast_dir_totals(path, &stats)
}

/// Silently check whether Full Disk Access is granted without triggering any macOS TCC popup.
pub fn has_full_disk_access() -> bool {
    let tcc_paths = [
        PathBuf::from("/Library/Application Support/com.apple.TCC/TCC.db"),
        home_dir().join("Library/Safari/Bookmarks.plist"),
    ];
    for p in tcc_paths {
        if fs::File::open(&p).is_ok() {
            return true;
        }
    }
    false
}

fn advise_app_cache(folder_name: &str) -> (SafetyLevel, &'static str, &'static str) {
    let lower = folder_name.to_ascii_lowercase();

    if lower.contains("shipit") || lower.contains("updater") || lower.contains("squirrel") {
        return (
            SafetyLevel::Recommended,
            "软件自动更新安装包残留",
            "更新完成后遗留的临时安装包，删除零影响",
        );
    }

    if lower == "google"
        || lower.contains("chrome")
        || lower == "arc"
        || lower.contains("thebrowser")
        || lower.contains("edge")
        || lower == "zen"
        || lower.contains("mozilla")
        || lower.contains("firefox")
        || lower.contains("brave")
    {
        return (
            SafetyLevel::Recommended,
            "浏览器网页缓存",
            "仅清图片/JS 缓存；不会退出账号、不丢书签和历史记录",
        );
    }

    if lower.contains("playwright") || lower.contains("puppeteer") {
        return (
            SafetyLevel::Caution,
            "自动化测试浏览器内核",
            "删除后下次跑自动化测试需重新 playwright install",
        );
    }

    if lower.contains("baidumachi")
        || lower.contains("baidu.hi")
        || lower.contains("wechat")
        || lower.contains("tencent")
        || lower.contains("feishu")
        || lower.contains("lark")
        || lower.contains("dingtalk")
        || lower.contains("slack")
        || lower.contains("discord")
        || lower.contains("telegram")
    {
        return (
            SafetyLevel::Caution,
            "IM 通讯软件本地缓存",
            "可能含离线聊天图片/文件/日志；建议点「透视内部」按子目录清理",
        );
    }

    if lower.contains("zotero") || lower.contains("obsidian") || lower.contains("notion") {
        return (
            SafetyLevel::Caution,
            "笔记/文献工具缓存",
            "一般为离线渲染与索引缓存，不会删正文；建议先透视内部确认",
        );
    }

    if lower.contains("antigravity")
        || lower.contains("cursor")
        || lower.contains("vscode")
        || lower.contains("jetbrains")
        || lower.contains("openai")
        || lower.contains("claude")
    {
        return (
            SafetyLevel::Recommended,
            "开发/AI 客户端运行缓存",
            "仅清除界面渲染与网络临时缓存，不会丢失配置与登录状态",
        );
    }

    if lower.contains("crash") || lower.contains("logs") || lower.contains("diagnostic") {
        return (
            SafetyLevel::Recommended,
            "崩溃与诊断日志",
            "纯历史排查日志，删除零影响",
        );
    }

    (
        SafetyLevel::Caution,
        "应用缓存目录 (~/Library/Caches)",
        "大多数可安全清理并自动重建；建议点「透视内部」确认无离线文件",
    )
}

fn advise_sub_entry(name: &str, is_dir: bool) -> (SafetyLevel, &'static str) {
    let lower = name.to_ascii_lowercase();
    if lower.contains("log")
        || lower.contains("crash")
        || lower.contains("tmp")
        || lower.contains("temp")
        || lower.contains("cache")
        || lower.contains("gpucache")
        || lower.contains("code cache")
        || lower.contains("shadercache")
        || lower.contains("update")
        || lower.contains("shipit")
        || lower.ends_with(".log")
        || lower.ends_with(".tmp")
        || lower.ends_with(".dmg")
        || lower.ends_with(".pkg")
        || lower.ends_with(".zip")
    {
        return (
            SafetyLevel::Recommended,
            "临时缓存 / 日志 / 更新包，通常可直接放心清理",
        );
    }

    if lower.contains("image")
        || lower.contains("img")
        || lower.contains("avatar")
        || lower.contains("thumb")
        || lower.contains("media")
        || lower.contains("video")
        || lower.contains("audio")
        || lower.contains("file")
        || lower.contains("download")
    {
        return (
            SafetyLevel::Caution,
            "媒体/图片/下载缓存；清理后历史图片可能需要重新从云端加载",
        );
    }

    if lower.contains("db")
        || lower.contains("sqlite")
        || lower.contains("index")
        || lower.contains("storage")
        || lower.contains("user")
        || lower.contains("account")
        || lower.contains("model")
        || lower.ends_with(".db")
        || lower.ends_with(".sqlite")
    {
        return (
            SafetyLevel::Review,
            "可能含本地数据库、索引或离线数据，建议先在 Finder 查看后再决定",
        );
    }

    if is_dir {
        (
            SafetyLevel::Caution,
            "子目录：可点右侧图标在 Finder 中打开确认内容",
        )
    } else {
        (
            SafetyLevel::Caution,
            "单文件：可先在 Finder 中预览后再决定是否移入废纸篓",
        )
    }
}

/// Inspect the top largest direct children inside a directory (used for inline drill-down in Cleaner).
pub fn inspect_dir_children(target: &Path, limit: usize) -> Result<Vec<InspectedChild>, String> {
    let canonical = fs::canonicalize(target)
        .map_err(|e| format!("Cannot access {}: {e}", target.display()))?;
    let rd = fs::read_dir(&canonical)
        .map_err(|e| format!("Cannot read {}: {e}", canonical.display()))?;

    let entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    let mut children: Vec<InspectedChild> = entries
        .into_par_iter()
        .filter_map(|p| {
            let meta = fs::symlink_metadata(&p).ok()?;
            if meta.file_type().is_symlink() {
                return None;
            }
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let is_dir = meta.is_dir();
            let (size_bytes, file_count) = if is_dir {
                dir_size_fast(&p)
            } else if meta.is_file() {
                (physical_size(&meta), 1)
            } else {
                return None;
            };
            if size_bytes == 0 {
                return None;
            }
            let mod_days = modified_days_ago(&meta);
            let (safety, advice) = advise_sub_entry(&name, is_dir);
            Some(InspectedChild {
                name,
                path: p.to_string_lossy().to_string(),
                is_dir,
                size_bytes,
                file_count,
                modified_days_ago: mod_days,
                safety,
                advice: advice.to_string(),
            })
        })
        .collect();

    children.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    children.truncate(limit.clamp(5, 50));
    Ok(children)
}

/// Find developer build artifacts (`node_modules`, Rust `target/`, `.next`, `.turbo`, `__pycache__`)
/// inside the user's home directory without descending into `Library`, `.Trash`, or inside found artifacts.
/// When `has_fda` is false, skips macOS TCC-protected folders (`Desktop`, `Documents`, `Downloads`)
/// so the user is never spammed with repeated macOS permission popups.
fn find_dev_artifacts(root: &Path, max_depth: usize, has_fda: bool) -> Vec<(PathBuf, &'static str)> {
    const SKIP_DIRS: &[&str] = &[
        "Library",
        ".Trash",
        ".git",
        ".hg",
        ".svn",
        ".cargo",
        ".rustup",
        ".npm",
        ".pnpm-store",
        ".bun",
        ".cache",
        ".local",
        ".nvm",
        ".pyenv",
        ".rbenv",
        ".docker",
        ".orbstack",
        ".colima",
        ".gemini",
        "Applications",
        "Pictures",
        "Movies",
        "Music",
    ];
    const TCC_PROTECTED_TOP: &[&str] = &["Desktop", "Documents", "Downloads"];

    fn walk(
        dir: &Path,
        depth: usize,
        max_depth: usize,
        has_fda: bool,
        out: &mut Vec<(PathBuf, &'static str)>,
    ) {
        if depth > max_depth {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };

        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if !ft.is_dir() || ft.is_symlink() {
                continue;
            }
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };

            if depth == 0 && !has_fda && TCC_PROTECTED_TOP.contains(&name) {
                continue;
            }

            match name {
                "node_modules" => {
                    out.push((p, "Node.js 依赖目录（可随时 npm/pnpm install 恢复）"));
                    continue;
                }
                "target" => {
                    // Only treat `target` as a Rust build dir when `Cargo.toml` sits beside it.
                    if dir.join("Cargo.toml").exists() {
                        out.push((p, "Rust Cargo 编译产物（可随时 cargo build 重建）"));
                        continue;
                    }
                }
                ".next" => {
                    out.push((p, "Next.js 构建缓存（自动重建）"));
                    continue;
                }
                ".turbo" => {
                    out.push((p, "Turborepo 本地构建缓存（自动重建）"));
                    continue;
                }
                "__pycache__" | ".pytest_cache" | ".mypy_cache" => {
                    out.push((p, "Python 字节码与测试缓存（自动重建）"));
                    continue;
                }
                _ => {}
            }

            if SKIP_DIRS.contains(&name) || (name.starts_with('.') && depth <= 1) {
                continue;
            }

            walk(&p, depth + 1, max_depth, has_fda, out);
        }
    }

    let mut found = Vec::new();
    walk(root, 0, max_depth, has_fda, &mut found);
    found
}

/// Scan macOS developer caches, Xcode caches, package manager caches, and project build artifacts.
pub fn scan_cleanable(min_size_bytes: u64) -> CleanScanResult {
    let start = Instant::now();
    let home = home_dir();
    let fda = has_full_disk_access();

    // 1) Known cache locations on macOS with explicit safety tier & impact explanation
    let known_targets: Vec<(String, CleanCategory, PathBuf, SafetyLevel, String, String)> = vec![
        (
            "Xcode DerivedData".into(),
            CleanCategory::Xcode,
            home.join("Library/Developer/Xcode/DerivedData"),
            SafetyLevel::Recommended,
            "Xcode 编译中间产物与索引".into(),
            "删完零风险，下次打开工程自动重新索引".into(),
        ),
        (
            "Xcode Simulator Caches".into(),
            CleanCategory::Xcode,
            home.join("Library/Developer/CoreSimulator/Caches"),
            SafetyLevel::Recommended,
            "iOS 模拟器运行缓存".into(),
            "删完零风险，模拟器启动时自动重建".into(),
        ),
        (
            "Xcode Archives".into(),
            CleanCategory::Xcode,
            home.join("Library/Developer/Xcode/Archives"),
            SafetyLevel::Review,
            "历史打包归档 (.xcarchive)".into(),
            "包含已发布版本的符号表 dSYM，删除前请确认无需排查旧版崩溃".into(),
        ),
        (
            "Homebrew Cache".into(),
            CleanCategory::PkgCache,
            home.join("Library/Caches/Homebrew"),
            SafetyLevel::Recommended,
            "Homebrew 已下载的安装包缓存".into(),
            "仅清除下载压缩包，不影响已安装软件".into(),
        ),
        (
            "Cargo Crate Cache".into(),
            CleanCategory::PkgCache,
            home.join(".cargo/registry/cache"),
            SafetyLevel::Recommended,
            "Rust .crate 下载压缩包缓存".into(),
            "不影响已有项目，下次构建新依赖时按需重新下载".into(),
        ),
        (
            "Cargo Registry Sources".into(),
            CleanCategory::PkgCache,
            home.join(".cargo/registry/src"),
            SafetyLevel::Recommended,
            "Rust 依赖解压源码缓存".into(),
            "下次 cargo build 自动重新解压，零数据丢失".into(),
        ),
        (
            "npm Cache".into(),
            CleanCategory::PkgCache,
            home.join(".npm/_cacache"),
            SafetyLevel::Recommended,
            "npm 下载与 HTTP 缓存".into(),
            "不影响现有项目，仅下次 npm install 需重新拉包".into(),
        ),
        (
            "pnpm Store Cache".into(),
            CleanCategory::PkgCache,
            home.join("Library/pnpm/store"),
            SafetyLevel::Caution,
            "pnpm 全局共享包仓库".into(),
            "删完不影响已有硬链接项目，但下次 pnpm install 会重新下载包".into(),
        ),
        (
            "Yarn Cache".into(),
            CleanCategory::PkgCache,
            home.join("Library/Caches/Yarn"),
            SafetyLevel::Recommended,
            "Yarn 全局下载缓存".into(),
            "删完零影响，按需重新下载".into(),
        ),
        (
            "Bun Install Cache".into(),
            CleanCategory::PkgCache,
            home.join(".bun/install/cache"),
            SafetyLevel::Recommended,
            "Bun 包下载缓存".into(),
            "删完零影响，按需重新下载".into(),
        ),
        (
            "pip Cache".into(),
            CleanCategory::PkgCache,
            home.join("Library/Caches/pip"),
            SafetyLevel::Recommended,
            "Python pip wheel 下载缓存".into(),
            "不影响已有 Python 环境，仅下次 pip install 需重新下载".into(),
        ),
        (
            "uv Cache".into(),
            CleanCategory::PkgCache,
            home.join("Library/Caches/uv"),
            SafetyLevel::Recommended,
            "Astral uv 包缓存".into(),
            "不影响已有虚拟环境，按需重新下载".into(),
        ),
        (
            "Go Build Cache".into(),
            CleanCategory::PkgCache,
            home.join("Library/Caches/go-build"),
            SafetyLevel::Recommended,
            "Go 编译器构建缓存".into(),
            "零风险，下次 go build 自动重建".into(),
        ),
        (
            "HuggingFace / ML Cache".into(),
            CleanCategory::PkgCache,
            home.join(".cache/huggingface"),
            SafetyLevel::Review,
            "本地大模型权重缓存".into(),
            "重新下载大模型耗时极长，建议点「透视内部」按单个模型手动清理".into(),
        ),
        (
            "User App Logs".into(),
            CleanCategory::AppCache,
            home.join("Library/Logs"),
            SafetyLevel::Recommended,
            "应用运行诊断日志".into(),
            "纯历史文本日志，删除零影响".into(),
        ),
    ];

    // 2) Non-Apple folders in ~/Library/Caches with smart advice per app
    let mut app_cache_candidates: Vec<(String, CleanCategory, PathBuf, SafetyLevel, String, String)> =
        Vec::new();
    let caches_dir = home.join("Library/Caches");
    let skip_app_caches = ["Homebrew", "pip", "uv", "Yarn", "go-build", "pnpm"];
    if let Ok(entries) = fs::read_dir(&caches_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if !entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                continue;
            }
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.starts_with("com.apple.")
                || name.starts_with("CloudKit")
                || skip_app_caches.contains(&name)
            {
                continue;
            }
            let (safety, hint, impact) = advise_app_cache(name);
            app_cache_candidates.push((
                format!("{name} Cache"),
                CleanCategory::AppCache,
                p,
                safety,
                hint.into(),
                impact.into(),
            ));
        }
    }

    // 3) Project build artifacts across $HOME (max depth 5)
    let artifact_candidates: Vec<(String, CleanCategory, PathBuf, SafetyLevel, String, String)> =
        find_dev_artifacts(&home, 5, fda)
            .into_iter()
            .map(|(p, hint)| {
                let parent_name = p
                    .parent()
                    .and_then(|par| par.file_name())
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let dir_name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let label = if parent_name.is_empty() {
                    dir_name
                } else {
                    format!("{parent_name}/{dir_name}")
                };
                let days = fs::symlink_metadata(&p)
                    .ok()
                    .and_then(|m| modified_days_ago(&m))
                    .unwrap_or(0);
                let (safety, impact) = if days >= 14 {
                    (
                        SafetyLevel::Recommended,
                        format!("已 {days} 天未改动，删完不丢源码，随时可重建"),
                    )
                } else {
                    (
                        SafetyLevel::Caution,
                        "近期活跃项目的构建产物，删完下次开发需重新编译/安装依赖".into(),
                    )
                };
                (
                    label,
                    CleanCategory::Artifacts,
                    p,
                    safety,
                    hint.to_string(),
                    impact,
                )
            })
            .collect();

    let all_candidates: Vec<_> = known_targets
        .into_iter()
        .chain(app_cache_candidates)
        .chain(artifact_candidates)
        .filter(|(_, _, p, _, _, _)| p.exists())
        .collect();

    // Measure all candidate directories in parallel via Rayon!
    let mut items: Vec<CleanItem> = all_candidates
        .into_par_iter()
        .filter_map(|(name, category, path, safety, hint, impact)| {
            let (size_bytes, file_count) = dir_size_fast(&path);
            if size_bytes < min_size_bytes {
                return None;
            }
            let mod_days = fs::symlink_metadata(&path)
                .ok()
                .and_then(|m| modified_days_ago(&m));
            let path_str = path.to_string_lossy().to_string();
            Some(CleanItem {
                id: path_str.clone(),
                name,
                category,
                path: path_str,
                size_bytes,
                file_count,
                modified_days_ago: mod_days,
                safe: safety == SafetyLevel::Recommended,
                safety,
                hint,
                impact,
            })
        })
        .collect();

    items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));

    let total_reclaimable_bytes: u64 = items.iter().map(|i| i.size_bytes).sum();
    let safe_reclaimable_bytes: u64 = items
        .iter()
        .filter(|i| i.safety == SafetyLevel::Recommended)
        .map(|i| i.size_bytes)
        .sum();

    CleanScanResult {
        items,
        total_reclaimable_bytes,
        safe_reclaimable_bytes,
        elapsed_ms: start.elapsed().as_millis() as u64,
    }
}

/// Validate that a path is safe to trash or permanently delete:
/// - NEVER follows a symlink target (if `target` itself is a symlink, validates the symlink's parent
///   and returns the un-followed symlink path so deletion only unlinks the symlink, never its target!)
/// - Strictly inside `$HOME`
/// - Refuses critical top-level user directories, sensitive dotdirs (`~/.ssh`, `~/.gnupg`, `~/.aws`, `~/.kube`),
///   critical `~/Library/*` roots, and EVERYTHING inside Keychains/Mail/Messages/Accounts/Passwords.
fn is_safe_to_trash(target: &Path) -> Result<PathBuf, String> {
    let lmeta = fs::symlink_metadata(target).map_err(|e| format!("Path not found: {e}"))?;
    let home = fs::canonicalize(home_dir()).unwrap_or_else(|_| home_dir());

    let resolved = if lmeta.file_type().is_symlink() {
        let parent = target
            .parent()
            .ok_or_else(|| "Invalid symlink path".to_string())?;
        let fname = target
            .file_name()
            .ok_or_else(|| "Invalid symlink filename".to_string())?;
        let canon_parent =
            fs::canonicalize(parent).map_err(|e| format!("Parent path not found: {e}"))?;
        canon_parent.join(fname)
    } else {
        fs::canonicalize(target).map_err(|e| format!("Path not found: {e}"))?
    };

    if resolved == home || resolved == Path::new("/") {
        return Err("Refusing to delete root or home directory".to_string());
    }

    if !resolved.starts_with(&home) {
        return Err(format!(
            "Refusing to delete path outside home directory: {}",
            resolved.display()
        ));
    }

    // Direct top-level folders inside $HOME that must never be deleted wholesale
    const PROTECTED_TOP: &[&str] = &[
        "Desktop",
        "Documents",
        "Downloads",
        "Library",
        "Applications",
        "Pictures",
        "Movies",
        "Music",
        "Public",
        "Projects",
        "Code",
        "Developer",
        ".ssh",
        ".gnupg",
        ".aws",
        ".kube",
        ".config",
        ".Trash",
    ];

    // Sensitive credential directories whose ENTIRE subtree is off-limits
    const PROTECTED_SUBTREES_TOP: &[&str] = &[".ssh", ".gnupg", ".aws", ".kube"];

    // Critical `~/Library/<X>` root folders that must never be deleted wholesale
    const PROTECTED_LIBRARY_ROOTS: &[&str] = &[
        "Caches",
        "Application Support",
        "Containers",
        "Group Containers",
        "Preferences",
        "Logs",
        "LaunchAgents",
        "Application Scripts",
        "Keychains",
        "Mail",
        "Messages",
        "Calendars",
        "Contacts",
        "Safari",
        "Mobile Documents",
        "Accounts",
        "Passwords",
        "Cookies",
        "Developer",
    ];

    // Critical `~/Library/<X>/**` subtrees containing personal data / credentials
    const PROTECTED_LIBRARY_SUBTREES: &[&str] = &[
        "Keychains",
        "Mail",
        "Messages",
        "Accounts",
        "Passwords",
        "Calendars",
        "Contacts",
        "AddressBook",
    ];

    if let Ok(rel) = resolved.strip_prefix(&home) {
        let components: Vec<String> = rel
            .components()
            .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_string()))
            .collect();

        if components.is_empty() {
            return Err("Refusing to delete home directory".to_string());
        }

        let first = components[0].as_str();
        if components.len() == 1 && PROTECTED_TOP.contains(&first) {
            return Err(format!("为防误删，已保护系统/个人核心目录 ~/{first}"));
        }
        if PROTECTED_SUBTREES_TOP.contains(&first) {
            return Err(format!("为防泄露/丢失密钥，已禁止删除 ~/{first} 下的文件"));
        }

        if first == "Library" && components.len() >= 2 {
            let second = components[1].as_str();
            if components.len() == 2 && PROTECTED_LIBRARY_ROOTS.contains(&second) {
                return Err(format!("为防系统损坏，已禁止整目录删除 ~/Library/{second}"));
            }
            if PROTECTED_LIBRARY_SUBTREES.contains(&second) {
                return Err(format!(
                    "为防丢失个人数据/钥匙串，已禁止删除 ~/Library/{second} 下的内容"
                ));
            }
        }
    }

    Ok(resolved)
}

/// Safely move paths to macOS Trash using native `/usr/bin/trash`, reporting live per-item progress.
pub fn trash_paths_with_progress<F>(paths: &[String], mut on_progress: F) -> Vec<TrashItemResult>
where
    F: FnMut(DeleteProgressEvent),
{
    let total = paths.len();
    let mut reclaimed_total = 0u64;
    let mut succeeded = 0usize;
    let mut failed = 0usize;
    let mut results = Vec::with_capacity(total);

    for (idx, raw) in paths.iter().enumerate() {
        let p = expand_tilde(raw);
        let item_name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| raw.clone());

        on_progress(DeleteProgressEvent {
            label: "正在移入废纸篓".to_string(),
            current: idx + 1,
            total,
            current_name: item_name.clone(),
            current_path: raw.clone(),
            reclaimed_bytes: reclaimed_total,
            succeeded,
            failed,
            done: false,
        });

        let item_res = match is_safe_to_trash(&p) {
            Err(e) => TrashItemResult {
                path: raw.clone(),
                reclaimed_bytes: 0,
                success: false,
                error: Some(e),
            },
            Ok(canonical) => {
                let (size_before, _) = dir_size_fast(&canonical);
                let output = Command::new("/usr/bin/trash").arg(&canonical).output();
                match output {
                    Ok(out) if out.status.success() => TrashItemResult {
                        path: raw.clone(),
                        reclaimed_bytes: size_before,
                        success: true,
                        error: None,
                    },
                    Ok(out) => {
                        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                        TrashItemResult {
                            path: raw.clone(),
                            reclaimed_bytes: 0,
                            success: false,
                            error: Some(if stderr.is_empty() {
                                "trash command returned non-zero status".to_string()
                            } else {
                                stderr
                            }),
                        }
                    }
                    Err(e) => TrashItemResult {
                        path: raw.clone(),
                        reclaimed_bytes: 0,
                        success: false,
                        error: Some(format!("Failed to execute /usr/bin/trash: {e}")),
                    },
                }
            }
        };

        if item_res.success {
            succeeded += 1;
            reclaimed_total = reclaimed_total.saturating_add(item_res.reclaimed_bytes);
        } else {
            failed += 1;
        }
        results.push(item_res);
    }

    on_progress(DeleteProgressEvent {
        label: "移入废纸篓完成".to_string(),
        current: total,
        total,
        current_name: String::new(),
        current_path: String::new(),
        reclaimed_bytes: reclaimed_total,
        succeeded,
        failed,
        done: true,
    });

    results
}

/// Safely move paths to macOS Trash using native `/usr/bin/trash` (supports Finder Put Back).
pub fn trash_paths(paths: &[String]) -> Vec<TrashItemResult> {
    trash_paths_with_progress(paths, |_| {})
}

fn classify_file_kind(ext: &str) -> &'static str {
    match ext {
        "dmg" | "pkg" | "mpkg" | "ipa" | "apk" => "installer",
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "zst" | "lz4" => "archive",
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" | "flv" | "wav" | "flac" | "mp3" | "m4a" => {
            "media"
        }
        "png" | "jpg" | "jpeg" | "webp" | "heic" | "gif" | "bmp" | "tiff" | "svg" | "psd"
        | "ai" | "sketch" | "fig" | "raw" | "cr2" | "nef" => "photo",
        "pdf" | "doc" | "docx" | "ppt" | "pptx" | "xls" | "xlsx" | "key" | "pages" | "numbers"
        | "epub" | "mobi" | "azw3" => "document",
        "gguf" | "safetensors" | "pt" | "pth" | "onnx" | "ckpt" | "weights" | "mlpackage"
        | "iso" | "img" | "qcow2" | "vmdk" | "vdi" => "model",
        "log" | "db" | "sqlite" | "sqlite3" | "sql" | "parquet" | "csv" | "tsv" | "jsonl"
        | "arrow" | "feather" | "h5" | "hdf5" => "data",
        "dylib" | "so" | "a" | "o" | "rlib" | "rmeta" | "pyc" | "pyo" | "class" | "jar" | "whl"
        | "wasm" | "node" => "binary",
        _ => "other",
    }
}

fn category_meta(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "installer" => (
            "安装包 (.dmg/.pkg)",
            "下载并安装完软件后的安装包，绝大多数可直接整类清空",
        ),
        "archive" => (
            "压缩包 (.zip/.tar/.gz)",
            "解压后留下的历史归档压缩包，确认已解压即可批量清理",
        ),
        "media" => (
            "视频与音频",
            "录屏、下载视频、素材音频等大体积媒体文件",
        ),
        "photo" => (
            "图片与设计稿",
            "截图、照片、PSD/Sketch 等图片与设计文件",
        ),
        "document" => (
            "文档与电子书",
            "PDF、Office 文档、电子书等，清理前注意核对",
        ),
        "model" => (
            "模型与系统镜像",
            "AI 模型权重 (.gguf/.safetensors/.pt) 与虚拟机/ISO 镜像",
        ),
        "data" => (
            "日志与数据集",
            "大型 .log 日志、CSV/Parquet/JSONL 数据集与数据库文件",
        ),
        "binary" => (
            "编译库与二进制",
            "动态库/静态库/轮子包 (.dylib/.rlib/.whl)，多位于虚拟环境或构建目录",
        ),
        _ => (
            "其他文件",
            "无扩展名或未归类的其他大文件",
        ),
    }
}

/// Single-pass high-speed parallel scanner that computes:
/// 1) File-type category buckets (with top largest files per category for batch cleanup),
/// 2) Global top large files,
/// 3) Fragmented tiny-file hotspot directories — ALL in ONE filesystem walk!
pub fn scan_disk_insights(
    target: &Path,
    min_large_bytes: u64,
    min_tiny_files: u64,
    max_tiny_bytes: u64,
    include_library: bool,
) -> Result<DiskInsightsResult, String> {
    let start = Instant::now();
    let canonical = fs::canonicalize(target)
        .map_err(|e| format!("Cannot access {}: {e}", target.display()))?;
    let meta = fs::symlink_metadata(&canonical)
        .map_err(|e| format!("Cannot stat {}: {e}", canonical.display()))?;
    if !meta.is_dir() {
        return Err(format!("{} is not a directory", canonical.display()));
    }

    let stats = WalkStats::new(meta.dev());
    let home = fs::canonicalize(home_dir()).unwrap_or_else(|_| home_dir());
    let scanning_home = canonical == home;
    let skip_tcc = scanning_home && !has_full_disk_access();
    let skip_library = scanning_home && !include_library;

    const CAT_KINDS: [&str; 9] = [
        "installer",
        "archive",
        "media",
        "photo",
        "document",
        "model",
        "data",
        "binary",
        "other",
    ];

    #[inline]
    fn kind_index(k: &str) -> usize {
        match k {
            "installer" => 0,
            "archive" => 1,
            "media" => 2,
            "photo" => 3,
            "document" => 4,
            "model" => 5,
            "data" => 6,
            "binary" => 7,
            _ => 8,
        }
    }

    struct PassAcc {
        cat_bytes: [u64; 9],
        cat_counts: [u64; 9],
        cat_top: [Vec<LargeFileEntry>; 9],
        large_files: Vec<LargeFileEntry>,
        tiny_files: u64,
        total_files: u64,
        total_bytes: u64,
        has_reported_child: bool,
        hotspots: Vec<FragmentedDirEntry>,
    }

    impl PassAcc {
        fn new() -> Self {
            Self {
                cat_bytes: [0; 9],
                cat_counts: [0; 9],
                cat_top: Default::default(),
                large_files: Vec::new(),
                tiny_files: 0,
                total_files: 0,
                total_bytes: 0,
                has_reported_child: false,
                hotspots: Vec::new(),
            }
        }

        fn merge(&mut self, mut other: PassAcc) {
            for i in 0..9 {
                self.cat_bytes[i] = self.cat_bytes[i].saturating_add(other.cat_bytes[i]);
                self.cat_counts[i] += other.cat_counts[i];
                if !other.cat_top[i].is_empty() {
                    self.cat_top[i].append(&mut other.cat_top[i]);
                    if self.cat_top[i].len() > 160 {
                        self.cat_top[i].sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
                        self.cat_top[i].truncate(80);
                    }
                }
            }
            if !other.large_files.is_empty() {
                self.large_files.extend(other.large_files);
                if self.large_files.len() > 300 {
                    self.large_files.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
                    self.large_files.truncate(160);
                }
            }
            self.tiny_files += other.tiny_files;
            self.total_files += other.total_files;
            self.total_bytes = self.total_bytes.saturating_add(other.total_bytes);
            if other.has_reported_child {
                self.has_reported_child = true;
            }
            self.hotspots.extend(other.hotspots);
        }
    }

    // Track per-category files >= 1 MB (so users can batch-clean installers/archives/logs even < 50MB)
    const CAT_FILE_MIN_BYTES: u64 = 1024 * 1024;
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    fn walk_unified(
        dir: &Path,
        min_large_bytes: u64,
        min_tiny_files: u64,
        max_tiny_bytes: u64,
        skip_library: bool,
        skip_tcc: bool,
        now_unix_secs: u64,
        depth: usize,
        stats: &WalkStats,
    ) -> PassAcc {
        const TCC_DIRS: &[&str] = &[
            "Desktop",
            "Documents",
            "Downloads",
            "Pictures",
            "Movies",
            "Music",
        ];

        let mut acc = PassAcc::new();
        let mut subdirs = Vec::new();
        let mut direct_tiny = 0u64;
        let mut direct_total = 0u64;
        let mut direct_bytes = 0u64;

        let res = read_dir_bulk(dir, |e| {
            if e.dev != 0 && e.dev != stats.root_dev {
                return;
            }
            match e.kind {
                BulkObjKind::Dir => {
                    if e.name == ".Trash"
                        || e.name == ".git"
                        || (skip_library && depth == 0 && e.name == "Library")
                        || (skip_tcc && depth == 0 && TCC_DIRS.contains(&e.name.as_str()))
                    {
                        return;
                    }
                    subdirs.push(dir.join(&e.name));
                }
                BulkObjKind::File => {
                    if !stats.should_count_raw(e.dev, e.ino, e.nlink) {
                        return;
                    }
                    let sz = e.size_bytes;
                    direct_total += 1;
                    direct_bytes = direct_bytes.saturating_add(sz);
                    if sz <= max_tiny_bytes {
                        direct_tiny += 1;
                    }

                    // Extract extension directly from `&str` without allocating a `PathBuf`!
                    let ext_raw = e
                        .name
                        .rsplit_once('.')
                        .filter(|(head, _)| !head.is_empty())
                        .map(|(_, tail)| tail)
                        .unwrap_or("");
                    let ext_lower = if ext_raw.bytes().any(|b| b.is_ascii_uppercase()) {
                        ext_raw.to_ascii_lowercase()
                    } else {
                        String::new()
                    };
                    let ext_slice = if ext_lower.is_empty() {
                        ext_raw
                    } else {
                        ext_lower.as_str()
                    };

                    let kind = classify_file_kind(ext_slice);
                    let ki = kind_index(kind);
                    acc.cat_bytes[ki] = acc.cat_bytes[ki].saturating_add(sz);
                    acc.cat_counts[ki] += 1;

                    if sz >= CAT_FILE_MIN_BYTES || sz >= min_large_bytes {
                        let days = if e.mtime_secs > 0 {
                            Some(now_unix_secs.saturating_sub(e.mtime_secs as u64) / 86_400)
                        } else {
                            None
                        };
                        let full_path = dir.join(&e.name).to_string_lossy().into_owned();
                        let ext_string = ext_slice.to_string();
                        let entry_obj = LargeFileEntry {
                            name: e.name,
                            path: full_path,
                            extension: ext_string,
                            kind: kind.to_string(),
                            size_bytes: sz,
                            modified_days_ago: days,
                        };
                        if sz >= min_large_bytes {
                            acc.large_files.push(entry_obj.clone());
                        }
                        if sz >= CAT_FILE_MIN_BYTES {
                            acc.cat_top[ki].push(entry_obj);
                        }
                    }
                }
                _ => {}
            }
        });

        if res.is_err() {
            return acc;
        }

        acc.tiny_files = direct_tiny;
        acc.total_files = direct_total;
        acc.total_bytes = direct_bytes;

        if !subdirs.is_empty() {
            if depth < 4 && subdirs.len() > 1 {
                let child_accs: Vec<PassAcc> = subdirs
                    .par_iter()
                    .map(|d| {
                        walk_unified(
                            d,
                            min_large_bytes,
                            min_tiny_files,
                            max_tiny_bytes,
                            skip_library,
                            skip_tcc,
                            now_unix_secs,
                            depth + 1,
                            stats,
                        )
                    })
                    .collect();
                for c in child_accs {
                    acc.merge(c);
                }
            } else {
                for d in &subdirs {
                    let c = walk_unified(
                        d,
                        min_large_bytes,
                        min_tiny_files,
                        max_tiny_bytes,
                        skip_library,
                        skip_tcc,
                        now_unix_secs,
                        depth + 1,
                        stats,
                    );
                    acc.merge(c);
                }
            }
        }

        let tiny_ratio_ok = acc.total_files > 0 && (acc.tiny_files * 100 / acc.total_files) >= 60;
        let is_direct_hotspot = direct_tiny >= min_tiny_files;
        let is_cluster_hotspot = depth > 0
            && !acc.has_reported_child
            && acc.tiny_files >= min_tiny_files
            && tiny_ratio_ok;

        if is_direct_hotspot || is_cluster_hotspot {
            let (rep_tiny, rep_total, rep_bytes) = if is_direct_hotspot && acc.has_reported_child {
                (direct_tiny, direct_total, direct_bytes)
            } else {
                (acc.tiny_files, acc.total_files, acc.total_bytes)
            };
            let avg = if rep_total > 0 { rep_bytes / rep_total } else { 0 };
            let mod_days = fs::symlink_metadata(dir)
                .ok()
                .and_then(|m| modified_days_ago(&m));
            let dname = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| dir.to_string_lossy().into_owned());
            acc.hotspots.push(FragmentedDirEntry {
                name: dname,
                path: dir.to_string_lossy().into_owned(),
                tiny_file_count: rep_tiny,
                total_file_count: rep_total,
                total_bytes: rep_bytes,
                avg_file_bytes: avg,
                modified_days_ago: mod_days,
            });
            acc.has_reported_child = true;
        }

        acc
    }

    let mut acc = walk_unified(
        &canonical,
        min_large_bytes,
        min_tiny_files.max(20),
        max_tiny_bytes.max(1024),
        skip_library,
        skip_tcc,
        now_unix_secs,
        0,
        &stats,
    );

    acc.large_files.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    acc.large_files.truncate(150);

    acc.hotspots.sort_by(|a, b| {
        b.tiny_file_count
            .cmp(&a.tiny_file_count)
            .then_with(|| b.total_bytes.cmp(&a.total_bytes))
    });
    acc.hotspots.truncate(80);

    let mut categories = Vec::with_capacity(9);
    for (i, kind) in CAT_KINDS.iter().enumerate() {
        if acc.cat_counts[i] == 0 {
            continue;
        }
        let (label, hint) = category_meta(kind);
        let mut files = std::mem::take(&mut acc.cat_top[i]);
        files.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
        files.truncate(60);
        categories.push(FileTypeBucket {
            kind: (*kind).to_string(),
            label: label.to_string(),
            hint: hint.to_string(),
            total_bytes: acc.cat_bytes[i],
            file_count: acc.cat_counts[i],
            files,
        });
    }
    categories.sort_by(|a, b| b.total_bytes.cmp(&a.total_bytes));

    Ok(DiskInsightsResult {
        root_path: canonical.to_string_lossy().into_owned(),
        total_bytes: acc.total_bytes,
        scanned_files: acc.total_files,
        elapsed_ms: start.elapsed().as_millis() as u64,
        categories,
        large_files: acc.large_files,
        fragmented_dirs: acc.hotspots,
    })
}

/// Parallel scanner for individual large files (`>= min_bytes`) with APFS physical sizing.
pub fn scan_large_files(
    target: &Path,
    min_bytes: u64,
    older_days: Option<u64>,
    limit: usize,
    include_library: bool,
) -> Result<LargeFilesResult, String> {
    let start = Instant::now();
    let canonical = fs::canonicalize(target)
        .map_err(|e| format!("Cannot access {}: {e}", target.display()))?;
    let meta = fs::symlink_metadata(&canonical)
        .map_err(|e| format!("Cannot stat {}: {e}", canonical.display()))?;
    if !meta.is_dir() {
        return Err(format!("{} is not a directory", canonical.display()));
    }

    let stats = WalkStats::new(meta.dev());
    let home = fs::canonicalize(home_dir()).unwrap_or_else(|_| home_dir());
    let scanning_home = canonical == home;
    let skip_tcc = scanning_home && !has_full_disk_access();

    fn walk_large(
        dir: &Path,
        min_bytes: u64,
        older_days: Option<u64>,
        skip_library: bool,
        skip_tcc: bool,
        depth: usize,
        stats: &WalkStats,
    ) -> Vec<LargeFileEntry> {
        const TCC_DIRS: &[&str] = &["Desktop", "Documents", "Downloads", "Pictures", "Movies", "Music"];
        let Ok(rd) = fs::read_dir(dir) else {
            stats.skipped.fetch_add(1, Ordering::Relaxed);
            return Vec::new();
        };

        let mut subdirs = Vec::new();
        let mut found = Vec::new();

        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(m) = fs::symlink_metadata(&p) else {
                stats.skipped.fetch_add(1, Ordering::Relaxed);
                continue;
            };
            if m.file_type().is_symlink() || m.dev() != stats.root_dev {
                continue;
            }
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();

            if m.is_dir() {
                if name == ".Trash"
                    || (skip_library && depth == 0 && name == "Library")
                    || (skip_tcc && depth == 0 && TCC_DIRS.contains(&name.as_str()))
                {
                    continue;
                }
                subdirs.push(p);
            } else if m.is_file() && stats.should_count_inode(&m) {
                stats.total_files.fetch_add(1, Ordering::Relaxed);
                let sz = physical_size(&m);
                if sz >= min_bytes {
                    let days = modified_days_ago(&m);
                    if let Some(min_d) = older_days
                        && days.unwrap_or(0) < min_d
                    {
                        continue;
                    }
                    let ext = p
                        .extension()
                        .map(|e| e.to_string_lossy().to_ascii_lowercase())
                        .unwrap_or_default();
                    let kind = classify_file_kind(&ext).to_string();
                    found.push(LargeFileEntry {
                        name,
                        path: p.to_string_lossy().to_string(),
                        extension: ext,
                        kind,
                        size_bytes: sz,
                        modified_days_ago: days,
                    });
                }
            }
        }

        if !subdirs.is_empty() {
            let nested: Vec<LargeFileEntry> = subdirs
                .par_iter()
                .flat_map(|d| {
                    walk_large(d, min_bytes, older_days, skip_library, skip_tcc, depth + 1, stats)
                })
                .collect();
            found.extend(nested);
        }

        found
    }

    let mut files = walk_large(
        &canonical,
        min_bytes,
        older_days,
        scanning_home && !include_library,
        skip_tcc,
        0,
        &stats,
    );
    files.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    let total_bytes: u64 = files.iter().map(|f| f.size_bytes).sum();
    files.truncate(limit.clamp(10, 500));

    Ok(LargeFilesResult {
        root_path: canonical.to_string_lossy().to_string(),
        min_bytes,
        files,
        total_bytes,
        scanned_files: stats.total_files.load(Ordering::Relaxed),
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}

/// Parallel scanner for fragmented / tiny-file hotspot directories (lots of small files in one cluster).
pub fn scan_fragmented_dirs(
    target: &Path,
    min_files: u64,
    max_file_bytes: u64,
    limit: usize,
    include_library: bool,
) -> Result<FragmentedDirsResult, String> {
    let start = Instant::now();
    let canonical = fs::canonicalize(target)
        .map_err(|e| format!("Cannot access {}: {e}", target.display()))?;
    let meta = fs::symlink_metadata(&canonical)
        .map_err(|e| format!("Cannot stat {}: {e}", canonical.display()))?;
    if !meta.is_dir() {
        return Err(format!("{} is not a directory", canonical.display()));
    }

    let stats = WalkStats::new(meta.dev());
    let home = fs::canonicalize(home_dir()).unwrap_or_else(|_| home_dir());
    let scanning_home = canonical == home;
    let skip_tcc = scanning_home && !has_full_disk_access();

    struct SubtreeAcc {
        tiny_files: u64,
        total_files: u64,
        total_bytes: u64,
        has_reported_child: bool,
        hotspots: Vec<FragmentedDirEntry>,
    }

    fn walk_frag(
        dir: &Path,
        min_files: u64,
        max_file_bytes: u64,
        skip_library: bool,
        skip_tcc: bool,
        depth: usize,
        stats: &WalkStats,
    ) -> SubtreeAcc {
        const TCC_DIRS: &[&str] = &["Desktop", "Documents", "Downloads", "Pictures", "Movies", "Music"];
        let Ok(rd) = fs::read_dir(dir) else {
            return SubtreeAcc {
                tiny_files: 0,
                total_files: 0,
                total_bytes: 0,
                has_reported_child: false,
                hotspots: Vec::new(),
            };
        };

        let mut subdirs = Vec::new();
        let mut direct_tiny = 0u64;
        let mut direct_total = 0u64;
        let mut direct_bytes = 0u64;

        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(m) = fs::symlink_metadata(&p) else {
                continue;
            };
            if m.file_type().is_symlink() || m.dev() != stats.root_dev {
                continue;
            }
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();

            if m.is_dir() {
                if name == ".Trash"
                    || name == ".git"
                    || (skip_library && depth == 0 && name == "Library")
                    || (skip_tcc && depth == 0 && TCC_DIRS.contains(&name.as_str()))
                {
                    continue;
                }
                subdirs.push(p);
            } else if m.is_file() {
                let sz = physical_size(&m);
                direct_total += 1;
                direct_bytes = direct_bytes.saturating_add(sz);
                if sz <= max_file_bytes {
                    direct_tiny += 1;
                }
            }
        }

        let child_results: Vec<SubtreeAcc> = if depth < 3 && subdirs.len() > 1 {
            subdirs
                .par_iter()
                .map(|d| {
                    walk_frag(
                        d,
                        min_files,
                        max_file_bytes,
                        skip_library,
                        skip_tcc,
                        depth + 1,
                        stats,
                    )
                })
                .collect()
        } else {
            subdirs
                .iter()
                .map(|d| {
                    walk_frag(
                        d,
                        min_files,
                        max_file_bytes,
                        skip_library,
                        skip_tcc,
                        depth + 1,
                        stats,
                    )
                })
                .collect()
        };

        let mut tiny_files = direct_tiny;
        let mut total_files = direct_total;
        let mut total_bytes = direct_bytes;
        let mut has_reported_child = false;
        let mut hotspots = Vec::new();

        for c in child_results {
            tiny_files += c.tiny_files;
            total_files += c.total_files;
            total_bytes = total_bytes.saturating_add(c.total_bytes);
            if c.has_reported_child {
                has_reported_child = true;
            }
            hotspots.extend(c.hotspots);
        }

        // Report this directory if:
        // 1) It directly contains >= min_files tiny files, OR
        // 2) Its subtree crosses min_files and no deeper child already reported (tightest cluster),
        //    and tiny files make up at least 60% of the files in the cluster.
        let tiny_ratio_ok = total_files > 0 && (tiny_files * 100 / total_files) >= 60;
        let is_direct_hotspot = direct_tiny >= min_files;
        let is_cluster_hotspot = depth > 0 && !has_reported_child && tiny_files >= min_files && tiny_ratio_ok;

        if is_direct_hotspot || is_cluster_hotspot {
            let (rep_tiny, rep_total, rep_bytes) = if is_direct_hotspot && has_reported_child {
                (direct_tiny, direct_total, direct_bytes)
            } else {
                (tiny_files, total_files, total_bytes)
            };
            let avg = if rep_total > 0 {
                rep_bytes / rep_total
            } else {
                0
            };
            let mod_days = fs::symlink_metadata(dir)
                .ok()
                .and_then(|m| modified_days_ago(&m));
            let name = dir
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| dir.to_string_lossy().to_string());

            hotspots.push(FragmentedDirEntry {
                name,
                path: dir.to_string_lossy().to_string(),
                tiny_file_count: rep_tiny,
                total_file_count: rep_total,
                total_bytes: rep_bytes,
                avg_file_bytes: avg,
                modified_days_ago: mod_days,
            });
            has_reported_child = true;
        }

        SubtreeAcc {
            tiny_files,
            total_files,
            total_bytes,
            has_reported_child,
            hotspots,
        }
    }

    let acc = walk_frag(
        &canonical,
        min_files.max(20),
        max_file_bytes.max(1024),
        scanning_home && !include_library,
        skip_tcc,
        0,
        &stats,
    );

    let mut dirs = acc.hotspots;
    dirs.sort_by(|a, b| {
        b.tiny_file_count
            .cmp(&a.tiny_file_count)
            .then_with(|| b.total_bytes.cmp(&a.total_bytes))
    });
    let total_tiny_files: u64 = dirs.iter().map(|d| d.tiny_file_count).sum();
    let total_bytes: u64 = dirs.iter().map(|d| d.total_bytes).sum();
    dirs.truncate(limit.clamp(10, 200));

    Ok(FragmentedDirsResult {
        root_path: canonical.to_string_lossy().to_string(),
        min_files,
        max_file_bytes,
        dirs,
        total_tiny_files,
        total_bytes,
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}

/// Permanently delete validated paths with live per-item progress callbacks.
pub fn permanent_delete_paths_with_progress<F>(
    paths: &[String],
    mut on_progress: F,
) -> Vec<TrashItemResult>
where
    F: FnMut(DeleteProgressEvent),
{
    let total = paths.len();
    let mut reclaimed_total = 0u64;
    let mut succeeded = 0usize;
    let mut failed = 0usize;
    let mut results = Vec::with_capacity(total);

    for (idx, raw) in paths.iter().enumerate() {
        let p = expand_tilde(raw);
        let item_name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| raw.clone());

        on_progress(DeleteProgressEvent {
            label: "正在彻底删除".to_string(),
            current: idx + 1,
            total,
            current_name: item_name,
            current_path: raw.clone(),
            reclaimed_bytes: reclaimed_total,
            succeeded,
            failed,
            done: false,
        });

        let item_res = match is_safe_to_trash(&p) {
            Err(e) => TrashItemResult {
                path: raw.clone(),
                reclaimed_bytes: 0,
                success: false,
                error: Some(e),
            },
            Ok(canonical) => match fs::symlink_metadata(&canonical) {
                Err(e) => TrashItemResult {
                    path: raw.clone(),
                    reclaimed_bytes: 0,
                    success: false,
                    error: Some(e.to_string()),
                },
                Ok(lmeta) => {
                    let is_symlink = lmeta.file_type().is_symlink();
                    let (size_before, _) = if is_symlink {
                        (0, 1)
                    } else {
                        dir_size_fast(&canonical)
                    };
                    let res = if !is_symlink && lmeta.is_dir() {
                        fs::remove_dir_all(&canonical)
                    } else {
                        fs::remove_file(&canonical)
                    };
                    match res {
                        Ok(()) => TrashItemResult {
                            path: raw.clone(),
                            reclaimed_bytes: size_before,
                            success: true,
                            error: None,
                        },
                        Err(e) => TrashItemResult {
                            path: raw.clone(),
                            reclaimed_bytes: 0,
                            success: false,
                            error: Some(e.to_string()),
                        },
                    }
                }
            },
        };

        if item_res.success {
            succeeded += 1;
            reclaimed_total = reclaimed_total.saturating_add(item_res.reclaimed_bytes);
        } else {
            failed += 1;
        }
        results.push(item_res);
    }

    on_progress(DeleteProgressEvent {
        label: "彻底删除完成".to_string(),
        current: total,
        total,
        current_name: String::new(),
        current_path: String::new(),
        reclaimed_bytes: reclaimed_total,
        succeeded,
        failed,
        done: true,
    });

    results
}

/// Permanently delete validated paths (strictly inside `$HOME` and never critical roots)
/// to immediately free APFS disk space without leaving files in Trash.
pub fn permanent_delete_paths(paths: &[String]) -> Vec<TrashItemResult> {
    permanent_delete_paths_with_progress(paths, |_| {})
}

/// Measure current `~/.Trash` size in bytes.
pub fn trash_size_bytes() -> u64 {
    let trash_dir = home_dir().join(".Trash");
    if trash_dir.exists() {
        dir_size_fast(&trash_dir).0
    } else {
        0
    }
}

/// Empty `~/.Trash/*` with live per-item progress callbacks.
pub fn empty_user_trash_with_progress<F>(mut on_progress: F) -> Result<u64, String>
where
    F: FnMut(DeleteProgressEvent),
{
    let trash_dir = home_dir().join(".Trash");
    if !trash_dir.exists() {
        return Ok(0);
    }
    let before = dir_size_fast(&trash_dir).0;
    let rd = fs::read_dir(&trash_dir)
        .map_err(|e| format!("无法访问废纸篓（请确保已授完全磁盘访问权限）: {e}"))?;

    let entries: Vec<fs::DirEntry> = rd.flatten().collect();
    let total = entries.len();
    let mut first_err: Option<String> = None;
    let mut succeeded = 0usize;
    let mut failed = 0usize;
    let mut reclaimed_est = 0u64;

    for (idx, entry) in entries.into_iter().enumerate() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        on_progress(DeleteProgressEvent {
            label: "正在清空废纸篓".to_string(),
            current: idx + 1,
            total,
            current_name: name,
            current_path: p.to_string_lossy().into_owned(),
            reclaimed_bytes: reclaimed_est,
            succeeded,
            failed,
            done: false,
        });

        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let sz = if ft.is_symlink() {
            0
        } else {
            dir_size_fast(&p).0
        };
        let res = if ft.is_symlink() || !ft.is_dir() {
            fs::remove_file(&p)
        } else {
            fs::remove_dir_all(&p)
        };
        match res {
            Ok(()) => {
                succeeded += 1;
                reclaimed_est = reclaimed_est.saturating_add(sz);
            }
            Err(e) => {
                failed += 1;
                if first_err.is_none() {
                    first_err = Some(format!("{}: {e}", p.display()));
                }
            }
        }
    }

    let after = dir_size_fast(&trash_dir).0;
    let reclaimed = before.saturating_sub(after);
    on_progress(DeleteProgressEvent {
        label: "废纸篓已清空".to_string(),
        current: total,
        total,
        current_name: String::new(),
        current_path: String::new(),
        reclaimed_bytes: reclaimed,
        succeeded,
        failed,
        done: true,
    });

    if let Some(err) = first_err
        && reclaimed == 0
    {
        return Err(err);
    }
    Ok(reclaimed)
}

/// Empty the current user's macOS Trash (`~/.Trash/*`) and return reclaimed bytes.
pub fn empty_user_trash() -> Result<u64, String> {
    empty_user_trash_with_progress(|_| {})
}

/// Fast 128-bit dual-lane FNV-1a hash helper (zero extra crate dependencies).
#[inline]
fn fnv1a_128_update(mut h1: u64, mut h2: u64, data: &[u8]) -> (u64, u64) {
    for &b in data {
        h1 ^= b as u64;
        h1 = h1.wrapping_mul(0x0000_0100_0000_01B3);
        h2 ^= (b as u64).wrapping_add(0x9E);
        h2 = h2.wrapping_mul(0x0000_0100_0000_01B3).rotate_left(13);
    }
    (h1, h2)
}

fn partial_file_hash(path: &Path, size: u64) -> Option<(u64, u64)> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = fs::File::open(path).ok()?;
    let mut buf = [0u8; 4096];
    let n1 = f.read(&mut buf).ok()?;
    let (mut h1, mut h2) = fnv1a_128_update(0xcbf2_9ce4_8422_2325, 0x8422_2325_cbf2_9ce4, &buf[..n1]);
    if size > 8192 {
        f.seek(SeekFrom::End(-4096)).ok()?;
        let n2 = f.read(&mut buf).ok()?;
        (h1, h2) = fnv1a_128_update(h1, h2, &buf[..n2]);
    }
    Some((h1, h2))
}

/// Hardware-accelerated macOS CommonCrypto SHA-256 bindings (built into libSystem, zero crate deps).
#[repr(C)]
struct CcSha256Ctx {
    count: [u32; 2],
    hash: [u32; 8],
    wbuf: [u32; 16],
}

unsafe extern "C" {
    fn CC_SHA256_Init(c: *mut CcSha256Ctx) -> libc::c_int;
    fn CC_SHA256_Update(c: *mut CcSha256Ctx, data: *const libc::c_void, len: u32) -> libc::c_int;
    fn CC_SHA256_Final(md: *mut u8, c: *mut CcSha256Ctx) -> libc::c_int;
}

/// Cryptographic SHA-256 full-file streaming hash (Apple Silicon hardware accelerated).
/// Eliminates any risk of hash-collision false positives when identifying duplicate files.
fn full_file_hash(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = fs::File::open(path).ok()?;
    let mut buf = [0u8; 65536];
    let mut ctx = CcSha256Ctx {
        count: [0; 2],
        hash: [0; 8],
        wbuf: [0; 16],
    };
    // SAFETY: `ctx` is a valid properly aligned `CC_SHA256_CTX` struct.
    unsafe {
        CC_SHA256_Init(&mut ctx);
    }
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        // SAFETY: `buf[..n]` is valid readable memory and `n <= 65536 <= u32::MAX`.
        unsafe {
            CC_SHA256_Update(&mut ctx, buf.as_ptr() as *const libc::c_void, n as u32);
        }
    }
    let mut digest = [0u8; 32];
    // SAFETY: `digest` has exact size `CC_SHA256_DIGEST_LENGTH` (32 bytes).
    unsafe {
        CC_SHA256_Final(digest.as_mut_ptr(), &mut ctx);
    }
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Some(hex)
}

/// 3-Stage Ultra-Fast Duplicate File Finder powered by `getattrlistbulk(2)` + Rayon:
/// - Stage 1: Group files `>= min_bytes` by exact byte size (drops unique sizes with ZERO reads)
/// - Stage 2: Parallel 4KB head + 4KB tail partial hash (eliminates 99.9% of same-size non-dupes)
/// - Stage 3: Parallel full-file streaming hash (guarantees byte-identical duplicates)
pub fn find_duplicate_files(
    target: &Path,
    min_bytes: u64,
    include_library: bool,
    limit_groups: usize,
) -> Result<DuplicateScanResult, String> {
    use std::collections::HashMap;

    let start = Instant::now();
    let canonical = fs::canonicalize(target)
        .map_err(|e| format!("Cannot access {}: {e}", target.display()))?;
    let meta = fs::symlink_metadata(&canonical)
        .map_err(|e| format!("Cannot stat {}: {e}", canonical.display()))?;
    if !meta.is_dir() {
        return Err(format!("{} is not a directory", canonical.display()));
    }

    let stats = WalkStats::new(meta.dev());
    let home = fs::canonicalize(home_dir()).unwrap_or_else(|_| home_dir());
    let scanning_home = canonical == home;
    let skip_tcc = scanning_home && !has_full_disk_access();
    let skip_library = scanning_home && !include_library;
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    // Stage 1: Collect candidate `(exact_logical_len, path, name, days_ago)` skipping hardlinks to same inode!
    #[derive(Clone)]
    struct Cand {
        size: u64,
        name: String,
        path: PathBuf,
        days: Option<u64>,
    }

    fn walk_dupes(
        dir: &Path,
        min_bytes: u64,
        skip_library: bool,
        skip_tcc: bool,
        now_secs: u64,
        depth: usize,
        stats: &WalkStats,
    ) -> Vec<Cand> {
        const TCC_DIRS: &[&str] = &[
            "Desktop",
            "Documents",
            "Downloads",
            "Pictures",
            "Movies",
            "Music",
        ];
        const SKIP_DEV_DIRS: &[&str] = &[
            ".Trash",
            ".git",
            "node_modules",
            ".cargo",
            ".rustup",
            ".pnpm-store",
        ];

        let mut subdirs = Vec::new();
        let mut found = Vec::new();

        let _ = read_dir_bulk(dir, |e| {
            if e.dev != 0 && e.dev != stats.root_dev {
                return;
            }
            match e.kind {
                BulkObjKind::Dir => {
                    if SKIP_DEV_DIRS.contains(&e.name.as_str())
                        || (skip_library && depth == 0 && e.name == "Library")
                        || (skip_tcc && depth == 0 && TCC_DIRS.contains(&e.name.as_str()))
                    {
                        return;
                    }
                    subdirs.push(dir.join(&e.name));
                }
                BulkObjKind::File => {
                    stats.total_files.fetch_add(1, Ordering::Relaxed);
                    // Skip hardlink duplicates pointing to the exact same inode (already deduplicated on APFS!)
                    if !stats.should_count_raw(e.dev, e.ino, e.nlink) {
                        return;
                    }
                    if e.size_bytes >= min_bytes {
                        let p = dir.join(&e.name);
                        let days = if e.mtime_secs > 0 {
                            Some(now_secs.saturating_sub(e.mtime_secs as u64) / 86_400)
                        } else {
                            None
                        };
                        found.push(Cand {
                            size: e.size_bytes,
                            name: e.name,
                            path: p,
                            days,
                        });
                    }
                }
                _ => {}
            }
        });

        if !subdirs.is_empty() {
            if depth < 3 && subdirs.len() > 1 {
                let nested: Vec<Cand> = subdirs
                    .par_iter()
                    .flat_map(|d| {
                        walk_dupes(d, min_bytes, skip_library, skip_tcc, now_secs, depth + 1, stats)
                    })
                    .collect();
                found.extend(nested);
            } else {
                for d in &subdirs {
                    found.extend(walk_dupes(
                        d,
                        min_bytes,
                        skip_library,
                        skip_tcc,
                        now_secs,
                        depth + 1,
                        stats,
                    ));
                }
            }
        }
        found
    }

    let candidates = walk_dupes(
        &canonical,
        min_bytes.max(1024),
        skip_library,
        skip_tcc,
        now_unix_secs,
        0,
        &stats,
    );

    // Group by exact logical length (for candidates that passed physical min_bytes threshold)
    let mut by_size: HashMap<u64, Vec<Cand>> = HashMap::new();
    for mut c in candidates {
        if let Ok(m) = fs::symlink_metadata(&c.path) {
            let exact_len = m.len();
            if exact_len >= min_bytes {
                c.size = exact_len;
                by_size.entry(exact_len).or_default().push(c);
            }
        }
    }

    let size_buckets: Vec<(u64, Vec<Cand>)> = by_size
        .into_iter()
        .filter(|(_, v)| v.len() >= 2)
        .collect();

    // Stage 2: Parallel 4KB head + 4KB tail partial hash
    let partial_buckets: Vec<(u64, Vec<Cand>)> = size_buckets
        .into_par_iter()
        .flat_map(|(sz, list)| {
            let mut by_partial: HashMap<(u64, u64), Vec<Cand>> = HashMap::new();
            for c in list {
                if let Some(ph) = partial_file_hash(&c.path, sz) {
                    by_partial.entry(ph).or_default().push(c);
                }
            }
            by_partial
                .into_values()
                .filter(|v| v.len() >= 2)
                .map(move |v| (sz, v))
                .collect::<Vec<_>>()
        })
        .collect();

    // Stage 3: Parallel full streaming hash
    let mut groups: Vec<DuplicateGroup> = partial_buckets
        .into_par_iter()
        .flat_map(|(sz, list)| {
            let mut by_full: HashMap<String, Vec<Cand>> = HashMap::new();
            for c in list {
                if let Some(fh) = full_file_hash(&c.path) {
                    by_full.entry(fh).or_default().push(c);
                }
            }
            by_full
                .into_iter()
                .filter(|(_, v)| v.len() >= 2)
                .map(move |(hash, mut v)| {
                    // Put oldest/shortest path first as the "keep" copy
                    v.sort_by(|a, b| {
                        a.path
                            .as_os_str()
                            .len()
                            .cmp(&b.path.as_os_str().len())
                            .then_with(|| a.path.cmp(&b.path))
                    });
                    let wasted = sz.saturating_mul((v.len() - 1) as u64);
                    let files = v
                        .into_iter()
                        .map(|c| DuplicateFileEntry {
                            name: c.name,
                            path: c.path.to_string_lossy().into_owned(),
                            modified_days_ago: c.days,
                        })
                        .collect();
                    DuplicateGroup {
                        hash,
                        size_bytes: sz,
                        wasted_bytes: wasted,
                        files,
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect();

    groups.sort_by(|a, b| b.wasted_bytes.cmp(&a.wasted_bytes));
    let total_wasted_bytes: u64 = groups.iter().map(|g| g.wasted_bytes).sum();
    let duplicate_file_count: usize = groups.iter().map(|g| g.files.len() - 1).sum();
    groups.truncate(limit_groups.clamp(10, 200));

    Ok(DuplicateScanResult {
        root_path: canonical.to_string_lossy().into_owned(),
        min_bytes,
        groups,
        total_wasted_bytes,
        duplicate_file_count,
        scanned_files: stats.total_files.load(Ordering::Relaxed),
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_critical_paths() {
        assert!(is_safe_to_trash(Path::new("/")).is_err());
        assert!(is_safe_to_trash(&home_dir()).is_err());
        let lib = home_dir().join("Library");
        if lib.exists() {
            assert!(is_safe_to_trash(&lib).is_err());
        }
        let caches = home_dir().join("Library/Caches");
        if caches.exists() {
            assert!(is_safe_to_trash(&caches).is_err());
        }
        let logs = home_dir().join("Library/Logs");
        if logs.exists() {
            assert!(is_safe_to_trash(&logs).is_err());
        }
        let keychains = home_dir().join("Library/Keychains");
        if keychains.exists() {
            assert!(is_safe_to_trash(&keychains).is_err());
        }
        let ssh = home_dir().join(".ssh");
        if ssh.exists() {
            assert!(is_safe_to_trash(&ssh).is_err());
        }
    }

    #[test]
    fn permanent_delete_unlinks_symlink_without_touching_target() {
        let base = home_dir().join(".macpulse_symlink_safety_test");
        let _ = fs::remove_dir_all(&base);
        let real_dir = base.join("important_real_dir");
        let secret = real_dir.join("keep_me.txt");
        fs::create_dir_all(&real_dir).unwrap();
        fs::write(&secret, b"precious user data").unwrap();

        let link_path = base.join("link_to_important");
        std::os::unix::fs::symlink(&real_dir, &link_path).unwrap();

        let res = permanent_delete_paths(&[link_path.to_string_lossy().into_owned()]);
        assert_eq!(res.len(), 1);
        assert!(res[0].success, "expected symlink unlink to succeed: {:?}", res[0].error);
        assert!(!link_path.exists() && fs::symlink_metadata(&link_path).is_err());
        assert!(secret.exists(), "CRITICAL: symlink target must remain untouched!");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn full_file_hash_matches_standard_sha256() {
        let f = std::env::temp_dir().join("macpulse_sha256_test.txt");
        fs::write(&f, b"hello").unwrap();
        let digest = full_file_hash(&f).expect("sha256 hash");
        let _ = fs::remove_file(&f);
        assert_eq!(
            digest,
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }

    #[test]
    fn scans_temp_directory_accurately() {
        let dir = std::env::temp_dir().join("macpulse_disk_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("a.bin"), vec![1u8; 8192]).unwrap();
        fs::write(dir.join("sub/b.bin"), vec![2u8; 16384]).unwrap();

        let res = scan_directory(&dir, 3, 20).unwrap();
        assert_eq!(res.total_files, 2);
        assert!(res.total_bytes >= 16384);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_large_and_fragmented_files() {
        let dir = std::env::temp_dir().join("macpulse_frag_test");
        let _ = fs::remove_dir_all(&dir);
        let tiny_dir = dir.join("lots_of_tiny");
        fs::create_dir_all(&tiny_dir).unwrap();
        for i in 0..30 {
            fs::write(tiny_dir.join(format!("f_{i}.txt")), b"tiny").unwrap();
        }
        fs::write(dir.join("big.dmg"), vec![7u8; 256 * 1024]).unwrap();

        let large = scan_large_files(&dir, 100 * 1024, None, 20, false).unwrap();
        assert_eq!(large.files.len(), 1);
        assert_eq!(large.files[0].kind, "installer");

        let frag = scan_fragmented_dirs(&dir, 25, 64 * 1024, 20, false).unwrap();
        assert_eq!(frag.dirs.len(), 1);
        assert_eq!(frag.dirs[0].tiny_file_count, 30);

        let _ = fs::remove_dir_all(&dir);
    }
}
