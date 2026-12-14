use crate::disk::{DeleteProgressEvent, dir_size_fast, home_dir};
use crate::process::{extract_app_bundle, kill_pids};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read};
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

fn shell_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn is_io_permission_error(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::PermissionDenied
        || matches!(err.raw_os_error(), Some(libc::EACCES | libc::EPERM))
}

fn is_permission_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("code=513")
        || lower.contains("code=-5000")
        || lower.contains("afpaccessdenied")
        || lower.contains("permission denied")
        || lower.contains("don't have permission")
        || lower.contains("don\u{2019}t have permission")
        || lower.contains("operation not permitted")
        || lower.contains("insufficient access privileges")
        || lower.contains("eacces")
        || lower.contains("eperm")
        || lower.contains("os error 13")
        || lower.contains("os error 1)")
        || msg.contains("没有权限")
        || msg.contains("权限不足")
        || msg.contains("操作不被允许")
        || msg.contains("管理员权限")
}

fn split_trash_filename(name: &str) -> (String, String) {
    if let Some(dot) = name.rfind('.')
        && dot > 0
        && dot < name.len() - 1
    {
        (name[..dot].to_string(), name[dot..].to_string())
    } else {
        (name.to_string(), String::new())
    }
}

struct PendingAdminUninstall {
    result_idx: usize,
    canonical: PathBuf,
    size_bytes: u64,
    fallback_error: String,
}

fn build_admin_uninstall_script(
    items: &[PendingAdminUninstall],
    permanent: bool,
    trash_dir: &Path,
    uid: u32,
    gid: u32,
) -> String {
    let mut script = String::from("set -u\n");
    if !permanent {
        let qtrash = shell_single_quote(&trash_dir.to_string_lossy());
        script.push_str(&format!(
            "_mp_trash={qtrash}\n\
             if [ ! -d \"$_mp_trash\" ]; then /bin/mkdir -p -- \"$_mp_trash\" && /usr/sbin/chown {uid}:{gid} \"$_mp_trash\" 2>/dev/null || true; fi\n"
        ));
    }

    for item in items {
        let idx = item.result_idx;
        let qsrc = shell_single_quote(&item.canonical.to_string_lossy());
        if permanent {
            script.push_str(&format!(
                "_mp_src={qsrc}\n\
                 _mp_err=$( {{\n\
                   if [ ! -L \"$_mp_src\" ]; then /usr/bin/chflags -R nouchg \"$_mp_src\" 2>/dev/null || true; fi\n\
                   if [ -L \"$_mp_src\" ]; then /bin/rm -f -- \"$_mp_src\"; else /bin/rm -rf -- \"$_mp_src\"; fi\n\
                 }} 2>&1 )\n\
                 _mp_rc=$?\n\
                 if [ $_mp_rc -eq 0 ] && [ ! -e \"$_mp_src\" ] && [ ! -L \"$_mp_src\" ]; then\n\
                   printf 'MACPULSE_OK:%d\\n' {idx}\n\
                 else\n\
                   printf 'MACPULSE_ERR:%d:%s\\n' {idx} \"$(printf '%s' \"$_mp_err\" | /usr/bin/tr '\\r\\n' '  ')\"\n\
                 fi\n"
            ));
        } else {
            let base = item
                .canonical
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| format!("item-{idx}"));
            let (stem, ext) = split_trash_filename(&base);
            let qbase = shell_single_quote(&base);
            let qstem = shell_single_quote(&stem);
            let qext = shell_single_quote(&ext);
            script.push_str(&format!(
                "_mp_src={qsrc}\n\
                 _mp_base={qbase}\n\
                 _mp_stem={qstem}\n\
                 _mp_ext={qext}\n\
                 _mp_err=$( {{\n\
                   _mp_dest=\"$_mp_trash/$_mp_base\"\n\
                   if [ -e \"$_mp_dest\" ] || [ -L \"$_mp_dest\" ]; then\n\
                     _mp_n=1\n\
                     while [ -e \"$_mp_trash/$_mp_stem $_mp_n$_mp_ext\" ] || [ -L \"$_mp_trash/$_mp_stem $_mp_n$_mp_ext\" ]; do\n\
                       _mp_n=$((_mp_n + 1))\n\
                     done\n\
                     _mp_dest=\"$_mp_trash/$_mp_stem $_mp_n$_mp_ext\"\n\
                   fi\n\
                   if [ ! -L \"$_mp_src\" ]; then /usr/bin/chflags -R nouchg \"$_mp_src\" 2>/dev/null || true; fi\n\
                   if /bin/mv -f -- \"$_mp_src\" \"$_mp_dest\"; then\n\
                     if [ -L \"$_mp_dest\" ]; then\n\
                       /usr/sbin/chown -h {uid}:{gid} \"$_mp_dest\" 2>/dev/null || true\n\
                     else\n\
                       /usr/sbin/chown -Rh {uid}:{gid} \"$_mp_dest\" 2>/dev/null || true\n\
                     fi\n\
                   else\n\
                     /usr/bin/trash -s \"$_mp_src\"\n\
                   fi\n\
                 }} 2>&1 )\n\
                 _mp_rc=$?\n\
                 if [ $_mp_rc -eq 0 ] && [ ! -e \"$_mp_src\" ] && [ ! -L \"$_mp_src\" ]; then\n\
                   printf 'MACPULSE_OK:%d\\n' {idx}\n\
                 else\n\
                   printf 'MACPULSE_ERR:%d:%s\\n' {idx} \"$(printf '%s' \"$_mp_err\" | /usr/bin/tr '\\r\\n' '  ')\"\n\
                 fi\n"
            ));
        }
    }

    script
}

fn parse_admin_uninstall_output(stdout: &str) -> HashMap<usize, Result<(), String>> {
    let mut map = HashMap::new();
    for line in stdout.split(['\n', '\r']) {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("MACPULSE_OK:") {
            if let Ok(idx) = rest.trim().parse::<usize>() {
                map.insert(idx, Ok(()));
            }
        } else if let Some(rest) = trimmed.strip_prefix("MACPULSE_ERR:")
            && let Some((idx_str, err_msg)) = rest.split_once(':')
            && let Ok(idx) = idx_str.trim().parse::<usize>()
        {
            map.insert(idx, Err(err_msg.trim().to_string()));
        }
    }
    map
}

fn run_admin_shell_capture(shell_cmd: &str) -> Result<String, String> {
    let out = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "do shell script (item 1 of argv) with administrator privileges without altering line endings",
            "-e",
            "end run",
            "--",
            shell_cmd,
        ])
        .output()
        .map_err(|e| format!("无法拉起 macOS 管理员授权框: {e}"))?;

    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if stderr.contains("-128") || stderr.to_ascii_lowercase().contains("cancel") {
            Err("已取消管理员授权（卸载受保护的应用或文件需要管理员权限）".to_string())
        } else {
            Err(if stderr.is_empty() {
                "管理员卸载命令执行失败".to_string()
            } else {
                stderr
            })
        }
    }
}

/// Uninstall paths with live per-item progress reporting.
/// Automatically falls back to a single native macOS administrator authorization prompt
/// (Touch ID / password) when uninstalling root-owned or permission-protected `.app` bundles.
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
    let mut pending_admin: Vec<PendingAdminUninstall> = Vec::new();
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

        let mut queued_for_admin = false;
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
                        Err(e) => {
                            let err_str = e.to_string();
                            if is_io_permission_error(&e) || is_permission_error(&err_str) {
                                queued_for_admin = true;
                                pending_admin.push(PendingAdminUninstall {
                                    result_idx: idx,
                                    canonical,
                                    size_bytes: sz,
                                    fallback_error: err_str.clone(),
                                });
                            }
                            UninstallItemResult {
                                path: raw.clone(),
                                reclaimed_bytes: 0,
                                success: false,
                                error: Some(err_str),
                            }
                        }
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
                            let err_msg = if stderr.is_empty() {
                                "需要管理员权限或应用正在运行中".to_string()
                            } else {
                                stderr
                            };
                            if is_permission_error(&err_msg) {
                                queued_for_admin = true;
                                pending_admin.push(PendingAdminUninstall {
                                    result_idx: idx,
                                    canonical,
                                    size_bytes: sz,
                                    fallback_error: err_msg.clone(),
                                });
                            }
                            UninstallItemResult {
                                path: raw.clone(),
                                reclaimed_bytes: 0,
                                success: false,
                                error: Some(err_msg),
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
        } else if !queued_for_admin {
            failed += 1;
        }
        results.push(res_item);
    }

    if !pending_admin.is_empty() {
        let first_name = pending_admin[0]
            .canonical
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let display_name = if pending_admin.len() == 1 {
            first_name
        } else {
            format!("{first_name} 等 {} 项", pending_admin.len())
        };
        on_progress(DeleteProgressEvent {
            label: "正在请求管理员权限...".to_string(),
            current: total,
            total,
            current_name: display_name,
            current_path: pending_admin[0].canonical.to_string_lossy().into_owned(),
            reclaimed_bytes: reclaimed_total,
            succeeded,
            failed,
            done: false,
        });

        let trash_dir = home_dir().join(".Trash");
        // SAFETY: `libc::getuid` / `libc::getgid` are always safe on POSIX.
        let uid = unsafe { libc::getuid() };
        let gid = unsafe { libc::getgid() };
        let script = build_admin_uninstall_script(&pending_admin, permanent, &trash_dir, uid, gid);

        match run_admin_shell_capture(&script) {
            Ok(stdout) => {
                let parsed = parse_admin_uninstall_output(&stdout);
                for item in pending_admin {
                    let gone = fs::symlink_metadata(&item.canonical)
                        .is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
                    match parsed.get(&item.result_idx) {
                        Some(Ok(())) if gone => {
                            let r = &mut results[item.result_idx];
                            r.success = true;
                            r.reclaimed_bytes = item.size_bytes;
                            r.error = None;
                            succeeded += 1;
                            reclaimed_total = reclaimed_total.saturating_add(item.size_bytes);
                        }
                        Some(Err(err)) => {
                            let r = &mut results[item.result_idx];
                            r.success = false;
                            r.reclaimed_bytes = 0;
                            r.error = Some(if err.is_empty() {
                                item.fallback_error
                            } else {
                                err.clone()
                            });
                            failed += 1;
                        }
                        _ if gone => {
                            let r = &mut results[item.result_idx];
                            r.success = true;
                            r.reclaimed_bytes = item.size_bytes;
                            r.error = None;
                            succeeded += 1;
                            reclaimed_total = reclaimed_total.saturating_add(item.size_bytes);
                        }
                        _ => {
                            let r = &mut results[item.result_idx];
                            r.success = false;
                            r.reclaimed_bytes = 0;
                            r.error = Some(item.fallback_error);
                            failed += 1;
                        }
                    }
                }
            }
            Err(admin_err) => {
                for item in pending_admin {
                    let r = &mut results[item.result_idx];
                    r.success = false;
                    r.reclaimed_bytes = 0;
                    r.error = Some(admin_err.clone());
                    failed += 1;
                }
            }
        }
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

    #[test]
    fn detects_macos_trash_and_io_permission_errors() {
        let trash_err = r#"2026-12-13 18:55:09.570 trash[28593:101170197] # Error attempting to move /Applications/CCleaner.app to the trash folder, Error Domain=NSCocoaErrorDomain Code=513 "“CCleaner” couldn’t be moved to the trash because you don’t have permission to access it." UserInfo={NSURL=file:///Applications/CCleaner.app, NSUserStringVariant=Trash, NSUnderlyingError=0x600001c1c720 {Error Domain=NSOSStatusErrorDomain Code=-5000 "afpAccessDenied: Insufficient access privileges for operation"}}"#;
        assert!(is_permission_error(trash_err));
        assert!(is_permission_error("Operation not permitted (os error 1)"));
        assert!(is_permission_error("Permission denied (os error 13)"));
        assert!(is_permission_error("需要管理员权限或应用正在运行中"));
        assert!(!is_permission_error(
            "Error Domain=NSCocoaErrorDomain Code=4 \"The file doesn’t exist.\""
        ));

        let perm_io = io::Error::new(io::ErrorKind::PermissionDenied, "denied");
        let not_found_io = io::Error::new(io::ErrorKind::NotFound, "missing");
        assert!(is_io_permission_error(&perm_io));
        assert!(!is_io_permission_error(&not_found_io));
    }

    #[test]
    fn splits_trash_filenames_safely() {
        assert_eq!(
            split_trash_filename("CCleaner.app"),
            ("CCleaner".to_string(), ".app".to_string())
        );
        assert_eq!(
            split_trash_filename("com.foo.bar.plist"),
            ("com.foo.bar".to_string(), ".plist".to_string())
        );
        assert_eq!(
            split_trash_filename("My App"),
            ("My App".to_string(), String::new())
        );
        assert_eq!(
            split_trash_filename(".hidden"),
            (".hidden".to_string(), String::new())
        );
    }

    #[test]
    fn executes_admin_uninstall_script_for_trash_and_permanent() {
        let unique = format!(
            "macpulse-admin-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let root = std::env::temp_dir().join(unique);
        let trash_dir = root.join("Trash");
        let app_dir = root.join("My 'App' $1.app");
        let collision_dir = trash_dir.join("My 'App' $1.app");
        let perm_dir = root.join("Permanent 'Target'.app");
        let sym_target = root.join("keep_me");
        let sym_link = root.join("Link.app");

        fs::create_dir_all(app_dir.join("Contents")).unwrap();
        fs::write(app_dir.join("Contents/Info.plist"), "plist").unwrap();
        fs::create_dir_all(&collision_dir).unwrap();
        fs::create_dir_all(perm_dir.join("Contents")).unwrap();
        fs::create_dir_all(&sym_target).unwrap();
        std::os::unix::fs::symlink(&sym_target, &sym_link).unwrap();

        let uid = unsafe { libc::getuid() };
        let gid = unsafe { libc::getgid() };

        // 1) Trash mode with existing collision + special characters + symlink
        let trash_items = vec![
            PendingAdminUninstall {
                result_idx: 0,
                canonical: app_dir.clone(),
                size_bytes: 123,
                fallback_error: "perm".to_string(),
            },
            PendingAdminUninstall {
                result_idx: 2,
                canonical: sym_link.clone(),
                size_bytes: 0,
                fallback_error: "perm".to_string(),
            },
        ];
        let trash_script =
            build_admin_uninstall_script(&trash_items, false, &trash_dir, uid, gid);
        let out = Command::new("/bin/sh")
            .args(["-c", &trash_script])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "trash script failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let parsed = parse_admin_uninstall_output(&String::from_utf8_lossy(&out.stdout));
        assert_eq!(parsed.get(&0), Some(&Ok(())));
        assert_eq!(parsed.get(&2), Some(&Ok(())));
        assert!(!app_dir.exists());
        assert!(trash_dir.join("My 'App' $1 1.app/Contents/Info.plist").exists());
        assert!(fs::symlink_metadata(&sym_link).is_err());
        assert!(sym_target.exists(), "symlink target must not be deleted");

        // 2) Permanent delete mode
        let perm_items = vec![PendingAdminUninstall {
            result_idx: 1,
            canonical: perm_dir.clone(),
            size_bytes: 456,
            fallback_error: "perm".to_string(),
        }];
        let perm_script = build_admin_uninstall_script(&perm_items, true, &trash_dir, uid, gid);
        let out2 = Command::new("/bin/sh")
            .args(["-c", &perm_script])
            .output()
            .unwrap();
        assert!(out2.status.success());
        let parsed2 = parse_admin_uninstall_output(&String::from_utf8_lossy(&out2.stdout));
        assert_eq!(parsed2.get(&1), Some(&Ok(())));
        assert!(!perm_dir.exists());

        let _ = fs::remove_dir_all(&root);
    }
}
