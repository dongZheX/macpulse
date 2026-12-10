use crate::disk::{DeleteProgressEvent, dir_size_fast, home_dir};
use crate::process::{extract_app_bundle, kill_pids};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledApp {
    pub id: String,
    pub name: String,
    pub bundle_id: Option<String>,
    pub version: Option<String>,
    pub arch: String,
    pub path: String,
    pub size_bytes: u64,
    pub modified_days_ago: Option<u64>,
    pub running: bool,
    pub running_pids: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppLeftover {
    pub name: String,
    pub path: String,
    pub kind: String,
    pub size_bytes: u64,
    pub requires_admin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppUninstallPlan {
    pub app: InstalledApp,
    pub leftovers: Vec<AppLeftover>,
    pub total_size_bytes: u64,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledAppsResult {
    pub apps: Vec<InstalledApp>,
    pub total_size_bytes: u64,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrphanLeftover {
    pub name: String,
    pub path: String,
    pub kind: String,
    pub size_bytes: u64,
    pub modified_days_ago: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrphanScanResult {
    pub items: Vec<OrphanLeftover>,
    pub total_bytes: u64,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UninstallItemResult {
    pub path: String,
    pub reclaimed_bytes: u64,
    pub success: bool,
    pub error: Option<String>,
}

fn modified_days(meta: &fs::Metadata) -> Option<u64> {
    let mtime = meta.modified().ok()?;
    let elapsed = SystemTime::now().duration_since(mtime).ok()?;
    Some(elapsed.as_secs() / 86_400)
}

/// Detect Mach-O architecture (Apple Silicon / Universal / Intel) in microseconds by reading header bytes.
fn detect_macho_arch(app_dir: &Path, exec_name: Option<&str>) -> String {
    let macos_dir = app_dir.join("Contents/MacOS");
    let bin_path = match exec_name {
        Some(name) => macos_dir.join(name),
        None => match fs::read_dir(&macos_dir).ok().and_then(|mut rd| rd.next()) {
            Some(Ok(e)) => e.path(),
            _ => return "Unknown".to_string(),
        },
    };

    let Ok(mut f) = fs::File::open(&bin_path) else {
        return "Unknown".to_string();
    };
    let mut hdr = [0u8; 16];
    if f.read(&mut hdr).unwrap_or(0) < 8 {
        return "Unknown".to_string();
    }

    let magic = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    match magic {
        // Fat/Universal Mach-O binary (`0xCAFEBABE` or `0xCAFEBABF`)
        0xCAFE_BABE | 0xCAFE_BABF => "Universal".to_string(),
        // Little-endian 64-bit Mach-O (`0xCFFAEDFE` in BE bytes == `0xFEEDFACF` in LE)
        0xCFFA_EDFE => {
            let cputype = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
            match cputype {
                0x0100_000C => "Apple Silicon".to_string(),
                0x0100_0007 => "Intel".to_string(),
                _ => "64-bit".to_string(),
            }
        }
        0xCEFA_EDFE => "Intel (32)".to_string(),
        _ => "Script".to_string(),
    }
}

struct PlistMeta {
    display_name: Option<String>,
    bundle_id: Option<String>,
    version: Option<String>,
    executable: Option<String>,
}

/// Fast XML Info.plist string extractor; falls back to `plutil` for binary plists.
fn read_plist_fields(info_plist: &Path) -> PlistMeta {
    let empty = PlistMeta {
        display_name: None,
        bundle_id: None,
        version: None,
        executable: None,
    };
    let Ok(bytes) = fs::read(info_plist) else {
        return empty;
    };

    let parse_xml = |text: &str| PlistMeta {
        bundle_id: extract_xml_plist_string(text, "CFBundleIdentifier"),
        display_name: extract_xml_plist_string(text, "CFBundleDisplayName")
            .or_else(|| extract_xml_plist_string(text, "CFBundleName")),
        version: extract_xml_plist_string(text, "CFBundleShortVersionString")
            .or_else(|| extract_xml_plist_string(text, "CFBundleVersion")),
        executable: extract_xml_plist_string(text, "CFBundleExecutable"),
    };

    if (bytes.starts_with(b"<?xml") || bytes.starts_with(b"<!DOCTYPE"))
        && let Ok(text) = std::str::from_utf8(&bytes)
    {
        return parse_xml(text);
    }

    if let Ok(out) = Command::new("/usr/bin/plutil")
        .args(["-convert", "xml1", "-o", "-"])
        .arg(info_plist)
        .output()
        && out.status.success()
        && let Ok(text) = std::str::from_utf8(&out.stdout)
    {
        return parse_xml(text);
    }

    empty
}

fn extract_xml_plist_string(xml: &str, key: &str) -> Option<String> {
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

/// Build a quick map from `.app` bundle path -> running PIDs so the Uninstaller shows live running status.
fn running_app_pids() -> HashMap<String, Vec<u32>> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        false,
        ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::OnlyIfNotSet),
    );
    let mut map: HashMap<String, Vec<u32>> = HashMap::new();
    for (pid, proc) in sys.processes() {
        if let Some(exe) = proc.exe()
            && let Some((_, bundle_path)) = extract_app_bundle(exe)
        {
            map.entry(bundle_path).or_default().push(pid.as_u32());
        }
    }
    map
}

fn discover_app_bundles(include_system: bool) -> Vec<PathBuf> {
    let home = home_dir();
    let mut roots = vec![PathBuf::from("/Applications"), home.join("Applications")];
    if include_system {
        roots.push(PathBuf::from("/System/Applications"));
        roots.push(PathBuf::from("/Library/Input Methods"));
        roots.push(home.join("Library/Input Methods"));
    }

    let mut bundle_paths = Vec::new();
    for root in roots {
        let Ok(rd) = fs::read_dir(&root) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if name.ends_with(".app") {
                    bundle_paths.push(p);
                } else if entry.file_type().is_ok_and(|ft| ft.is_dir()) && name != "Utilities" {
                    if let Ok(sub_rd) = fs::read_dir(&p) {
                        for sub in sub_rd.flatten() {
                            let sp = sub.path();
                            if sp
                                .file_name()
                                .and_then(|n| n.to_str())
                                .is_some_and(|n| n.ends_with(".app"))
                            {
                                bundle_paths.push(sp);
                            }
                        }
                    }
                }
            }
        }
    }
    bundle_paths
}

/// List user-installed macOS applications from `/Applications` and `~/Applications`
/// with architecture (Apple Silicon/Universal/Intel) and live running status.
pub fn list_installed_apps() -> InstalledAppsResult {
    let start = Instant::now();
    let bundle_paths = discover_app_bundles(false);
    let running_map = running_app_pids();

    let mut apps: Vec<InstalledApp> = bundle_paths
        .into_par_iter()
        .filter_map(|p| {
            let meta = fs::symlink_metadata(&p).ok()?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return None;
            }
            let stem = p
                .file_name()?
                .to_string_lossy()
                .trim_end_matches(".app")
                .to_string();
            let info_plist = p.join("Contents/Info.plist");
            let pm = read_plist_fields(&info_plist);
            let arch = detect_macho_arch(&p, pm.executable.as_deref());
            let (size_bytes, _) = dir_size_fast(&p);
            let path_str = p.to_string_lossy().to_string();
            let name = pm.display_name.unwrap_or(stem);
            let pids = running_map.get(&path_str).cloned().unwrap_or_default();
            let running = !pids.is_empty();

            Some(InstalledApp {
                id: path_str.clone(),
                name,
                bundle_id: pm.bundle_id,
                version: pm.version,
                arch,
                path: path_str,
                size_bytes,
                modified_days_ago: modified_days(&meta),
                running,
                running_pids: pids,
            })
        })
        .collect();

    apps.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    let total_size_bytes: u64 = apps.iter().map(|a| a.size_bytes).sum();

    InstalledAppsResult {
        apps,
        total_size_bytes,
        elapsed_ms: start.elapsed().as_millis() as u64,
    }
}

fn normalize_token(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

const PROTECTED_LIBRARY_NAMES: &[&str] = &[
    "apple",
    "keychains",
    "mail",
    "messages",
    "safari",
    "mobilesync",
    "clouddocs",
    "accounts",
    "passwords",
    "contacts",
    "calendars",
    "addressbook",
    "cookies",
    "cloudkit",
    "fileprovider",
    "dock",
    "spotlight",
];

fn entry_matches_app(
    entry_name: &str,
    app_name: &str,
    app_stem: &str,
    bundle_id: Option<&str>,
) -> bool {
    let lower = entry_name.to_ascii_lowercase();
    if lower.starts_with("com.apple.") || PROTECTED_LIBRARY_NAMES.contains(&lower.as_str()) {
        return false;
    }

    if let Some(bid) = bundle_id {
        let bid_lower = bid.to_ascii_lowercase();
        if bid_lower.len() >= 6
            && (lower == bid_lower
                || lower.starts_with(&format!("{bid_lower}."))
                || lower.starts_with(&format!("{bid_lower}-"))
                || lower.contains(&format!(".{bid_lower}")))
        {
            return true;
        }
    }

    let base_no_ext = lower
        .trim_end_matches(".plist")
        .trim_end_matches(".savedstate")
        .trim_end_matches(".binarycookies")
        .trim_end_matches(".log");
    let norm_entry = normalize_token(base_no_ext);

    for candidate in [app_name, app_stem] {
        let cand_lower = candidate.to_ascii_lowercase();
        let cand_norm = normalize_token(candidate);
        if cand_norm.len() >= 4 && (base_no_ext == cand_lower || norm_entry == cand_norm) {
            return true;
        }
    }

    false
}

/// Deep Pearcleaner-style leftover discovery across 14 `~/Library/*` + system `/Library/*` locations.
pub fn inspect_app_uninstall(app_path: &Path) -> Result<AppUninstallPlan, String> {
    let start = Instant::now();
    let canonical = fs::canonicalize(app_path)
        .map_err(|e| format!("Cannot access {}: {e}", app_path.display()))?;
    let meta = fs::symlink_metadata(&canonical)
        .map_err(|e| format!("Cannot stat {}: {e}", canonical.display()))?;

    let stem = canonical
        .file_name()
        .map(|n| n.to_string_lossy().trim_end_matches(".app").to_string())
        .unwrap_or_else(|| "App".to_string());
    let info_plist = canonical.join("Contents/Info.plist");
    let pm = read_plist_fields(&info_plist);
    let arch = detect_macho_arch(&canonical, pm.executable.as_deref());
    let name = pm.display_name.unwrap_or_else(|| stem.clone());
    let (app_size, _) = dir_size_fast(&canonical);
    let path_str = canonical.to_string_lossy().to_string();
    let running_map = running_app_pids();
    let pids = running_map.get(&path_str).cloned().unwrap_or_default();

    let app = InstalledApp {
        id: path_str.clone(),
        name: name.clone(),
        bundle_id: pm.bundle_id.clone(),
        version: pm.version,
        arch,
        path: path_str,
        size_bytes: app_size,
        modified_days_ago: modified_days(&meta),
        running: !pids.is_empty(),
        running_pids: pids,
    };

    let home = home_dir();
    let lib = home.join("Library");
    let scan_locations: [(&str, PathBuf, bool); 17] = [
        ("App Support", lib.join("Application Support"), false),
        ("Caches", lib.join("Caches"), false),
        ("Preferences", lib.join("Preferences"), false),
        ("ByHost Prefs", lib.join("Preferences/ByHost"), false),
        ("Containers", lib.join("Containers"), false),
        ("Group Containers", lib.join("Group Containers"), false),
        ("Logs", lib.join("Logs"), false),
        ("Saved State", lib.join("Saved Application State"), false),
        ("HTTP Storage", lib.join("HTTPStorages"), false),
        ("WebKit", lib.join("WebKit"), false),
        ("Cookies", lib.join("Cookies"), false),
        ("Launch Agents", lib.join("LaunchAgents"), false),
        ("App Scripts", lib.join("Application Scripts"), false),
        ("Sys Support", PathBuf::from("/Library/Application Support"), true),
        ("Sys Caches", PathBuf::from("/Library/Caches"), true),
        ("Sys LaunchAgents", PathBuf::from("/Library/LaunchAgents"), true),
        ("Sys LaunchDaemons", PathBuf::from("/Library/LaunchDaemons"), true),
    ];

    let matched_paths: Vec<(String, PathBuf, bool)> = scan_locations
        .iter()
        .flat_map(|(kind, dir, req_admin)| {
            let Ok(rd) = fs::read_dir(dir) else {
                return Vec::new();
            };
            rd.flatten()
                .filter_map(|e| {
                    let p = e.path();
                    let ename = p.file_name()?.to_string_lossy().to_string();
                    if entry_matches_app(&ename, &name, &stem, pm.bundle_id.as_deref()) {
                        Some(((*kind).to_string(), p, *req_admin))
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect();

    let mut seen = HashSet::new();
    let unique_matches: Vec<(String, PathBuf, bool)> = matched_paths
        .into_iter()
        .filter(|(_, p, _)| seen.insert(p.clone()))
        .collect();

    let mut leftovers: Vec<AppLeftover> = unique_matches
        .into_par_iter()
        .map(|(kind, p, requires_admin)| {
            let (sz, _) = dir_size_fast(&p);
            let ename = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            AppLeftover {
                name: ename,
                path: p.to_string_lossy().to_string(),
                kind,
                size_bytes: sz,
                requires_admin,
            }
        })
        .collect();

    leftovers.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    let leftovers_total: u64 = leftovers.iter().map(|l| l.size_bytes).sum();

    Ok(AppUninstallPlan {
        total_size_bytes: app_size.saturating_add(leftovers_total),
        app,
        leftovers,
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}

/// Returns true if `name` looks like a 36-char UUID (e.g. Apple Silicon iOS/iPadOS App containers).
fn is_uuid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() == 36
        && bytes[8] == b'-'
        && bytes[13] == b'-'
        && bytes[18] == b'-'
        && bytes[23] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, &b)| matches!(i, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit())
}

/// Resolve the real bundle ID of a UUID container via `.com.apple.containermanagerd.metadata.plist`.
fn container_metadata_bundle_id(dir: &Path) -> Option<String> {
    let plist = dir.join(".com.apple.containermanagerd.metadata.plist");
    if !plist.exists() {
        return None;
    }
    let out = Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", "Print :MCMMetadataIdentifier"])
        .arg(&plist)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if id.is_empty() { None } else { Some(id) }
}

/// Pearcleaner-style Orphaned Leftover Hunter:
/// Discovers `~/Library/*` folders/caches whose parent app is NO LONGER installed.
pub fn scan_orphaned_leftovers(min_size_bytes: u64) -> OrphanScanResult {
    let start = Instant::now();
    let installed_bundles = discover_app_bundles(true);

    // Collect normalized names & bundle IDs of ALL installed apps (including /System/Applications)
    let mut known_tokens: HashSet<String> = HashSet::new();
    let mut known_bundle_ids: Vec<String> = Vec::new();

    for b in &installed_bundles {
        if let Some(stem) = b.file_name().and_then(|n| n.to_str()) {
            let s = stem.trim_end_matches(".app");
            known_tokens.insert(normalize_token(s));
        }
        let pm = read_plist_fields(&b.join("Contents/Info.plist"));
        if let Some(dn) = pm.display_name {
            known_tokens.insert(normalize_token(&dn));
        }
        if let Some(bid) = pm.bundle_id {
            let bl = bid.to_ascii_lowercase();
            // Add vendor + product segments too (e.g. `com.google.Chrome` -> `google`, `chrome`)
            for seg in bl.split('.') {
                if seg.len() >= 4 && seg != "com" && seg != "org" && seg != "net" && seg != "app" {
                    known_tokens.insert(normalize_token(seg));
                }
            }
            known_bundle_ids.push(bl);
        }
    }

    // Never flag macOS infrastructure, developer CLI tools, or runtime ecosystems as orphans
    const PROTECTED_ORPHAN_PREFIXES: &[&str] = &[
        "com.apple.",
        "apple",
        "cloudkit",
        "clouddocs",
        "mobilesync",
        "addressbook",
        "calendars",
        "contacts",
        "crashreporter",
        "diagnosticreports",
        "dock",
        "fileprovider",
        "icloud",
        "knowledge",
        "mail",
        "messages",
        "safari",
        "spotlight",
        "syncservices",
        "system",
        "homebrew",
        "pip",
        "uv",
        "yarn",
        "pnpm",
        "npm",
        "cargo",
        "rust",
        "go-build",
        "node",
        "python",
        "ruby",
        "java",
        "gradle",
        "maven",
        "docker",
        "orbstack",
        "colima",
        "lima",
        "git",
        "ssh",
        "gnupg",
        "google",
        "microsoft",
        "adobe",
        "jetbrains",
        "mozilla",
        "baidu",
        "tencent",
        "antigravity",
        "claude",
        "openai",
        "cursor",
        "code",
        "vscode",
        "playwright",
        "ms-playwright",
        "puccinialin",
        "macpulse",
        "cef",
        "electron",
        "siri",
        "geoservices",
        "passkit",
        "coredata",
        "coresimulator",
        "developer",
        "xcode",
        "org.swift.",
        "swiftpm",
        "typescript",
        "askpermissiond",
        "libcachedimagedata",
        "caches",
    ];

    let home = home_dir();
    let lib = home.join("Library");
    let scan_dirs: [(&str, PathBuf); 4] = [
        ("App Support", lib.join("Application Support")),
        ("Caches", lib.join("Caches")),
        ("Containers", lib.join("Containers")),
        ("Saved State", lib.join("Saved Application State")),
    ];

    let mut candidates: Vec<(String, PathBuf)> = Vec::new();
    for (kind, dir) in &scan_dirs {
        let Ok(rd) = fs::read_dir(dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if !entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                continue;
            }
            let Some(ename) = p.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            // On Apple Silicon, iOS/iPadOS apps store live data in UUID folders under ~/Library/Containers.
            // Never blindly flag UUID containers as orphans — resolve their real bundle ID or skip safely!
            let effective_name = if is_uuid_name(ename) {
                match container_metadata_bundle_id(&p) {
                    Some(real_bid) => real_bid,
                    None => continue,
                }
            } else {
                ename.to_string()
            };
            let lower = effective_name.to_ascii_lowercase();
            if PROTECTED_ORPHAN_PREFIXES
                .iter()
                .any(|pref| lower == *pref || lower.starts_with(pref))
            {
                continue;
            }

            let base = lower
                .trim_end_matches(".savedstate")
                .trim_end_matches(".shipit");
            let norm = normalize_token(base);

            // Check if this entry belongs to any currently installed app
            let matched_installed = known_bundle_ids.iter().any(|bid| {
                base == bid
                    || base.starts_with(&format!("{bid}."))
                    || bid.starts_with(&format!("{base}."))
            }) || known_tokens.contains(&norm)
                || base.split('.').any(|seg| {
                    let ns = normalize_token(seg);
                    ns.len() >= 4 && known_tokens.contains(&ns)
                });

            if !matched_installed {
                candidates.push(((*kind).to_string(), p));
            }
        }
    }

    let mut items: Vec<OrphanLeftover> = candidates
        .into_par_iter()
        .filter_map(|(kind, p)| {
            let (sz, _) = dir_size_fast(&p);
            if sz < min_size_bytes {
                return None;
            }
            let name = p.file_name()?.to_string_lossy().to_string();
            let mod_days = fs::symlink_metadata(&p).ok().and_then(|m| modified_days(&m));
            Some(OrphanLeftover {
                name,
                path: p.to_string_lossy().to_string(),
                kind,
                size_bytes: sz,
                modified_days_ago: mod_days,
            })
        })
        .collect();

    items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    let total_bytes: u64 = items.iter().map(|i| i.size_bytes).sum();

    OrphanScanResult {
        items,
        total_bytes,
        elapsed_ms: start.elapsed().as_millis() as u64,
    }
}

fn validate_uninstall_target(raw: &str) -> Result<PathBuf, String> {
    let raw_path = Path::new(raw);
    let lmeta = fs::symlink_metadata(raw_path).map_err(|e| format!("Path not found: {e}"))?;
    let home = fs::canonicalize(home_dir()).unwrap_or_else(|_| home_dir());
    let user_apps = home.join("Applications");
    let user_lib = home.join("Library");
    let sys_apps = Path::new("/Applications");

    // Never resolve through symlinks so deleting a symlink can never delete its target directory!
    let resolved = if lmeta.file_type().is_symlink() {
        let parent = raw_path
            .parent()
            .ok_or_else(|| "Invalid symlink path".to_string())?;
        let fname = raw_path
            .file_name()
            .ok_or_else(|| "Invalid symlink filename".to_string())?;
        fs::canonicalize(parent)
            .map_err(|e| format!("Parent path not found: {e}"))?
            .join(fname)
    } else {
        fs::canonicalize(raw_path).map_err(|e| format!("Path not found: {e}"))?
    };

    if resolved.starts_with("/System") {
        return Err("Refusing to remove protected macOS system application".to_string());
    }

    let is_app_bundle = resolved
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with(".app"));
    if is_app_bundle && (resolved.starts_with(sys_apps) || resolved.starts_with(&user_apps)) {
        if resolved
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("MacPulse.app"))
        {
            return Err("为避免运行中自删异常，请退出 MacPulse 后再移除本体".to_string());
        }
        return Ok(resolved);
    }

    const FORBIDDEN_UNINSTALL_LIB_ROOTS: &[&str] = &[
        "Keychains",
        "Mail",
        "Messages",
        "MobileSync",
        "Safari",
        "Accounts",
        "Passwords",
        "Contacts",
        "Calendars",
        "AddressBook",
        "Mobile Documents",
    ];

    if let Ok(rel) = resolved.strip_prefix(&user_lib) {
        let comps: Vec<String> = rel
            .components()
            .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_string()))
            .collect();
        if comps.len() >= 2 {
            if FORBIDDEN_UNINSTALL_LIB_ROOTS
                .iter()
                .any(|f| comps[0].eq_ignore_ascii_case(f))
            {
                return Err(format!(
                    "为保护个人核心数据，已禁止卸载器删除 ~/Library/{} 下的文件",
                    comps[0]
                ));
            }
            return Ok(resolved);
        }
    }

    Err(format!(
        "Refusing to uninstall non-app/non-leftover path: {}",
        resolved.display()
    ))
}

/// Uninstall paths with live per-item progress reporting.
pub fn uninstall_paths_with_progress<F>(
    paths: &[String],
    quit_pids: &[u32],
    force_quit: bool,
    permanent: bool,
    mut on_progress: F,
) -> Vec<UninstallItemResult>
where
    F: FnMut(DeleteProgressEvent),
{
    if !quit_pids.is_empty() {
        let _ = kill_pids(quit_pids, force_quit);
        std::thread::sleep(Duration::from_millis(450));
    }

    let total = paths.len();
    let mut reclaimed_total = 0u64;
    let mut succeeded = 0usize;
    let mut failed = 0usize;
    let mut results = Vec::with_capacity(total);
    let action_label = if permanent {
        "正在彻底卸载并删除"
    } else {
        "正在卸载并移入废纸篓"
    };

    for (idx, raw) in paths.iter().enumerate() {
        let item_name = Path::new(raw)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| raw.clone());

        on_progress(DeleteProgressEvent {
            label: action_label.to_string(),
            current: idx + 1,
            total,
            current_name: item_name,
            current_path: raw.clone(),
            reclaimed_bytes: reclaimed_total,
            succeeded,
            failed,
            done: false,
        });

        let res_item = match validate_uninstall_target(raw) {
            Err(e) => UninstallItemResult {
                path: raw.clone(),
                reclaimed_bytes: 0,
                success: false,
                error: Some(e),
            },
            Ok(canonical) => {
                let is_symlink = fs::symlink_metadata(&canonical)
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(false);
                let (sz, _) = if is_symlink {
                    (0, 1)
                } else {
                    dir_size_fast(&canonical)
                };

                if permanent {
                    let res = if !is_symlink && canonical.is_dir() {
                        fs::remove_dir_all(&canonical)
                    } else {
                        fs::remove_file(&canonical)
                    };
                    match res {
                        Ok(()) => UninstallItemResult {
                            path: raw.clone(),
                            reclaimed_bytes: sz,
                            success: true,
                            error: None,
                        },
                        Err(e) => UninstallItemResult {
                            path: raw.clone(),
                            reclaimed_bytes: 0,
                            success: false,
                            error: Some(e.to_string()),
                        },
                    }
                } else {
                    match Command::new("/usr/bin/trash").arg(&canonical).output() {
                        Ok(out) if out.status.success() => UninstallItemResult {
                            path: raw.clone(),
                            reclaimed_bytes: sz,
                            success: true,
                            error: None,
                        },
                        Ok(out) => {
                            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                            UninstallItemResult {
                                path: raw.clone(),
                                reclaimed_bytes: 0,
                                success: false,
                                error: Some(if stderr.is_empty() {
                                    "需要管理员权限或应用正在运行中".to_string()
                                } else {
                                    stderr
                                }),
                            }
                        }
                        Err(e) => UninstallItemResult {
                            path: raw.clone(),
                            reclaimed_bytes: 0,
                            success: false,
                            error: Some(format!("Failed to execute /usr/bin/trash: {e}")),
                        },
                    }
                }
            }
        };

        if res_item.success {
            succeeded += 1;
            reclaimed_total = reclaimed_total.saturating_add(res_item.reclaimed_bytes);
        } else {
            failed += 1;
        }
        results.push(res_item);
    }

    on_progress(DeleteProgressEvent {
        label: "卸载完成".to_string(),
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

/// Safely move an app bundle and/or its selected leftovers to macOS Trash,
/// OR permanently delete them when `permanent` is true (strictly validated against `/System`).
/// If `quit_pids` is non-empty, terminates running processes first (Geek Uninstaller style).
pub fn uninstall_paths_with_options(
    paths: &[String],
    quit_pids: &[u32],
    force_quit: bool,
    permanent: bool,
) -> Vec<UninstallItemResult> {
    uninstall_paths_with_progress(paths, quit_pids, force_quit, permanent, |_| {})
}

pub fn uninstall_paths_with_quit(
    paths: &[String],
    quit_pids: &[u32],
    force_quit: bool,
) -> Vec<UninstallItemResult> {
    uninstall_paths_with_options(paths, quit_pids, force_quit, false)
}

pub fn uninstall_paths(paths: &[String]) -> Vec<UninstallItemResult> {
    uninstall_paths_with_options(paths, &[], false, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xml_plist_fields() {
        let xml = r#"<?xml version="1.0"?>
        <plist><dict>
            <key>CFBundleIdentifier</key>
            <string>dev.macpulse.desktop</string>
            <key>CFBundleDisplayName</key>
            <string>MacPulse</string>
            <key>CFBundleShortVersionString</key>
            <string>0.1.0</string>
        </dict></plist>"#;
        assert_eq!(
            extract_xml_plist_string(xml, "CFBundleIdentifier"),
            Some("dev.macpulse.desktop".into())
        );
        assert_eq!(
            extract_xml_plist_string(xml, "CFBundleDisplayName"),
            Some("MacPulse".into())
        );
        assert_eq!(
            extract_xml_plist_string(xml, "CFBundleShortVersionString"),
            Some("0.1.0".into())
        );
    }

    #[test]
    fn matches_leftovers_conservatively() {
        assert!(entry_matches_app(
            "com.tencent.xinWeChat.plist",
            "WeChat",
            "WeChat",
            Some("com.tencent.xinWeChat")
        ));
        assert!(entry_matches_app("WeChat", "WeChat", "WeChat", None));
        assert!(!entry_matches_app(
            "com.apple.Safari.plist",
            "Safari",
            "Safari",
            Some("com.apple.Safari")
        ));
        assert!(!entry_matches_app("Keychains", "Keychains", "Keychains", None));
        assert!(!entry_matches_app("Mail", "Mail", "Mail", None));
        assert!(is_uuid_name("C7FF0B62-BCD3-4D68-AF95-CB19EAAF1234"));
        assert!(!is_uuid_name("com.tencent.xinWeChat"));
    }
}
