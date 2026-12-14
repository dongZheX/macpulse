use crate::disk::{DeleteProgressEvent, dir_size_fast, home_dir};
use crate::process::{extract_app_bundle, kill_pids};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledApp {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub localized_name: Option<String>,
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

/// Resolve the actual bundle root containing `Info.plist`.
/// Handles both standard macOS `.app` (`Contents/Info.plist`) and Apple Silicon wrapped
/// iOS/iPadOS apps (`Wrapper/<App>.app/Info.plist`).
fn resolve_bundle_root(app_dir: &Path) -> (PathBuf, PathBuf) {
    let std_plist = app_dir.join("Contents/Info.plist");
    if std_plist.exists() {
        return (app_dir.to_path_buf(), std_plist);
    }
    let wrapper_dir = app_dir.join("Wrapper");
    if let Ok(rd) = fs::read_dir(&wrapper_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".app"))
            {
                let wrapped_plist = p.join("Info.plist");
                if wrapped_plist.exists() {
                    return (p, wrapped_plist);
                }
            }
        }
    }
    (app_dir.to_path_buf(), std_plist)
}

/// Detect Mach-O architecture (Apple Silicon / Universal / Intel) in microseconds by reading header bytes.
fn detect_macho_arch(app_dir: &Path, exec_name: Option<&str>) -> String {
    let (bundle_root, _) = resolve_bundle_root(app_dir);
    let macos_dir = if bundle_root == app_dir {
        app_dir.join("Contents/MacOS")
    } else {
        bundle_root.clone()
    };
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
    bundle_name: Option<String>,
    bundle_id: Option<String>,
    version: Option<String>,
    executable: Option<String>,
}

/// Fast XML Info.plist string extractor; falls back to `plutil` for binary plists.
fn read_plist_fields(info_plist: &Path) -> PlistMeta {
    let empty = PlistMeta {
        display_name: None,
        bundle_name: None,
        bundle_id: None,
        version: None,
        executable: None,
    };
    let Ok(bytes) = fs::read(info_plist) else {
        return empty;
    };

    let parse_xml = |text: &str| {
        let dn = extract_xml_plist_string(text, "CFBundleDisplayName");
        let bn = extract_xml_plist_string(text, "CFBundleName");
        PlistMeta {
            bundle_id: extract_xml_plist_string(text, "CFBundleIdentifier"),
            display_name: dn.or_else(|| bn.clone()),
            bundle_name: bn,
            version: extract_xml_plist_string(text, "CFBundleShortVersionString")
                .or_else(|| extract_xml_plist_string(text, "CFBundleVersion")),
            executable: extract_xml_plist_string(text, "CFBundleExecutable"),
        }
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

fn parse_strings_file_value(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        let trimmed = line.trim();
        let rest = trimmed
            .strip_prefix(&format!("\"{key}\""))
            .or_else(|| trimmed.strip_prefix(key))?;
        let after_eq = rest.trim_start().strip_prefix('=')?.trim_start();
        let after_quote = after_eq.strip_prefix('"')?;
        let mut out = String::new();
        let mut escaped = false;
        for ch in after_quote.chars() {
            if escaped {
                out.push(ch);
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                let v = out.trim();
                return if v.is_empty() {
                    None
                } else {
                    Some(v.to_string())
                };
            } else {
                out.push(ch);
            }
        }
    }
    None
}

fn decode_strings_bytes(bytes: &[u8]) -> Option<String> {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16(&units).ok()
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16(&units).ok()
    } else {
        std::str::from_utf8(bytes).ok().map(|s| s.to_string())
    }
}

/// Read localized app display name from `zh-Hans.lproj/InfoPlist.strings` (or `zh_CN.lproj`)
/// so bilingual search (e.g. "网易云音乐" / "微信" / "腾讯会议") always works.
fn read_localized_display_name(app_dir: &Path, primary_name: &str, alt_bundle_name: Option<&str>) -> Option<String> {
    let (bundle_root, _) = resolve_bundle_root(app_dir);
    let res_dir = if bundle_root == app_dir {
        app_dir.join("Contents/Resources")
    } else {
        bundle_root
    };

    for lproj in ["zh-Hans.lproj", "zh_CN.lproj", "zh-Hans-CN.lproj"] {
        let p = res_dir.join(lproj).join("InfoPlist.strings");
        let Ok(bytes) = fs::read(&p) else {
            continue;
        };
        let found = if bytes.starts_with(b"bplist") {
            Command::new("/usr/bin/plutil")
                .args(["-convert", "xml1", "-o", "-"])
                .arg(&p)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|xml| {
                    extract_xml_plist_string(&xml, "CFBundleDisplayName")
                        .or_else(|| extract_xml_plist_string(&xml, "CFBundleName"))
                })
        } else if (bytes.starts_with(b"<?xml") || bytes.starts_with(b"<!DOCTYPE"))
            && let Ok(xml) = std::str::from_utf8(&bytes)
        {
            extract_xml_plist_string(xml, "CFBundleDisplayName")
                .or_else(|| extract_xml_plist_string(xml, "CFBundleName"))
        } else {
            decode_strings_bytes(&bytes).and_then(|text| {
                parse_strings_file_value(&text, "CFBundleDisplayName")
                    .or_else(|| parse_strings_file_value(&text, "CFBundleName"))
            })
        };

        if let Some(val) = found
            && !val.eq_ignore_ascii_case(primary_name)
        {
            return Some(val);
        }
    }

    if let Some(alt) = alt_bundle_name
        && !alt.is_empty()
        && !alt.eq_ignore_ascii_case(primary_name)
    {
        return Some(alt.to_string());
    }

    None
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

fn is_opaque_bundle_dir(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".app")
        || lower.ends_with(".bundle")
        || lower.ends_with(".framework")
        || lower.ends_with(".plugin")
        || lower.ends_with(".prefpane")
        || lower.ends_with(".kext")
        || lower.ends_with(".xpc")
        || lower.ends_with(".appex")
        || lower.ends_with(".qlgenerator")
        || lower.ends_with(".mdimporter")
        || lower.ends_with(".saver")
}

fn walk_app_bundles(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    include_system: bool,
    seen_canonical: &mut HashSet<PathBuf>,
    out: &mut Vec<PathBuf>,
) {
    if depth > max_depth {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if name.ends_with(".app") {
            let Ok(canonical) = fs::canonicalize(&p) else {
                continue;
            };
            if !canonical.is_dir() {
                continue;
            }
            if !include_system && canonical.starts_with("/System") {
                continue;
            }
            if seen_canonical.insert(canonical) {
                out.push(p);
            }
        } else if entry
            .file_type()
            .is_ok_and(|ft| ft.is_dir() && !ft.is_symlink())
            && !is_opaque_bundle_dir(name)
        {
            walk_app_bundles(&p, depth + 1, max_depth, include_system, seen_canonical, out);
        }
    }
}

fn discover_app_bundles(include_system: bool) -> Vec<PathBuf> {
    let home = home_dir();
    let mut roots = vec![PathBuf::from("/Applications"), home.join("Applications")];
    if include_system {
        roots.push(PathBuf::from("/System/Applications"));
        roots.push(PathBuf::from("/Library/Input Methods"));
        roots.push(home.join("Library/Input Methods"));
    }

    let mut seen_canonical = HashSet::new();
    let mut bundle_paths = Vec::new();
    for root in roots {
        walk_app_bundles(&root, 0, 4, include_system, &mut seen_canonical, &mut bundle_paths);
    }
    bundle_paths
}

/// List user-installed macOS applications from `/Applications` and `~/Applications`
/// (recursively including subfolders, symlinked Homebrew/Anaconda/Toolbox apps, and wrapped iOS apps)
/// with architecture (Apple Silicon/Universal/Intel), localized display name, and live running status.
pub fn list_installed_apps() -> InstalledAppsResult {
    let start = Instant::now();
    let bundle_paths = discover_app_bundles(false);
    let running_map = running_app_pids();

    let mut apps: Vec<InstalledApp> = bundle_paths
        .into_par_iter()
        .filter_map(|p| {
            let canonical = fs::canonicalize(&p).ok()?;
            if canonical.starts_with("/System") || !canonical.is_dir() {
                return None;
            }
            let meta = fs::symlink_metadata(&canonical).ok()?;
            let stem = p
                .file_name()?
                .to_string_lossy()
                .trim_end_matches(".app")
                .to_string();
            let (_, info_plist) = resolve_bundle_root(&canonical);
            let pm = read_plist_fields(&info_plist);
            let arch = detect_macho_arch(&canonical, pm.executable.as_deref());
            let (size_bytes, _) = dir_size_fast(&canonical);
            let path_str = p.to_string_lossy().to_string();
            let canonical_str = canonical.to_string_lossy().to_string();
            let name = pm.display_name.unwrap_or_else(|| stem.clone());
            let localized_name =
                read_localized_display_name(&canonical, &name, pm.bundle_name.as_deref());
            let pids = running_map
                .get(&path_str)
                .or_else(|| running_map.get(&canonical_str))
                .cloned()
                .unwrap_or_default();
            let running = !pids.is_empty();

            Some(InstalledApp {
                id: path_str.clone(),
                name,
                localized_name,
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
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Strip trailing version numbers from app names (Pearcleaner-style: "Alfred 4" -> "Alfred", "Firefox 120.0" -> "Firefox").
fn strip_trailing_version(s: &str) -> Option<String> {
    let trimmed = s.trim();
    let (head, tail) = trimmed.rsplit_once(char::is_whitespace)?;
    if !tail.is_empty()
        && tail.chars().all(|c| c.is_ascii_digit() || c == '.')
        && tail.chars().any(|c| c.is_ascii_digit())
    {
        let cleaned = head.trim();
        if !cleaned.is_empty() {
            return Some(cleaned.to_string());
        }
    }
    None
}

fn darwin_user_dirs() -> (Option<PathBuf>, Option<PathBuf>) {
    static CACHE: OnceLock<(Option<PathBuf>, Option<PathBuf>)> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let read_conf = |key: &str| {
                Command::new("/usr/bin/getconf")
                    .arg(key)
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .and_then(|o| String::from_utf8(o.stdout).ok())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .filter(|p| p.is_dir())
            };
            (
                read_conf("DARWIN_USER_CACHE_DIR"),
                read_conf("DARWIN_USER_TEMP_DIR"),
            )
        })
        .clone()
}

/// Extract `TeamIdentifier` and `com.apple.security.application-groups` entitlements from an app bundle
/// via a single lightweight `codesign -dv --entitlements - --xml` invocation (~12ms).
fn extract_codesign_identity(bundle_path: &Path) -> (Option<String>, Vec<String>) {
    let Ok(out) = Command::new("/usr/bin/codesign")
        .args(["-dv", "--entitlements", "-", "--xml"])
        .arg(bundle_path)
        .output()
    else {
        return (None, Vec::new());
    };

    let stderr = String::from_utf8_lossy(&out.stderr);
    let team_id = stderr.lines().find_map(|line| {
        let val = line.trim().strip_prefix("TeamIdentifier=")?.trim();
        if val.is_empty() || val.eq_ignore_ascii_case("not set") || val.len() < 6 {
            None
        } else {
            Some(val.to_string())
        }
    });

    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut app_groups = Vec::new();
    if let Some(key_pos) = stdout.find("<key>com.apple.security.application-groups</key>") {
        let rest = &stdout[key_pos..];
        if let Some(arr_start) = rest.find("<array>")
            && let Some(arr_end) = rest[arr_start..].find("</array>")
        {
            let mut slice = &rest[arr_start..arr_start + arr_end];
            while let Some(s_open) = slice.find("<string>") {
                let val_start = s_open + "<string>".len();
                let Some(s_close) = slice[val_start..].find("</string>") else {
                    break;
                };
                let grp = slice[val_start..val_start + s_close].trim();
                if grp.len() >= 6 {
                    app_groups.push(grp.to_string());
                }
                slice = &slice[val_start + s_close + "</string>".len()..];
            }
        }
    }

    (team_id, app_groups)
}

struct SpecialCondition {
    extra_includes: Vec<&'static str>,
    extra_excludes: Vec<&'static str>,
    force_paths: Vec<PathBuf>,
}

/// Pearcleaner-inspired per-app conditions for multi-name / vendor-grouped apps.
fn app_special_conditions(bundle_id: Option<&str>, home: &Path) -> SpecialCondition {
    let mut cond = SpecialCondition {
        extra_includes: Vec::new(),
        extra_excludes: Vec::new(),
        force_paths: Vec::new(),
    };
    let Some(bid) = bundle_id else {
        return cond;
    };
    let lower = bid.to_ascii_lowercase();
    let lib = home.join("Library");

    match lower.as_str() {
        "com.microsoft.vscode" => {
            cond.extra_includes.extend(["vscode", "code"]);
            cond.extra_excludes.extend(["vscodeinsiders", "insiders"]);
            cond.force_paths.push(lib.join("Application Support/Code"));
        }
        "com.microsoft.vscodeinsiders" => {
            cond.extra_includes.extend(["vscodeinsiders"]);
            cond.force_paths
                .push(lib.join("Application Support/Code - Insiders"));
        }
        "com.google.chrome" => {
            cond.extra_includes.extend(["chrome"]);
            cond.extra_excludes
                .extend(["iterm", "chromefeaturestate", "monochrome", "chromedriver"]);
            cond.force_paths
                .push(lib.join("Application Support/Google/Chrome"));
            cond.force_paths.push(lib.join("Caches/Google/Chrome"));
        }
        "com.microsoft.edgemac" => {
            cond.extra_excludes
                .extend(["vscode", "rdc", "appcenter", "office", "oneauth"]);
            cond.force_paths
                .push(lib.join("Application Support/Microsoft Edge"));
            cond.force_paths.push(lib.join("Caches/Microsoft Edge"));
        }
        "org.mozilla.firefox" => {
            cond.extra_includes.extend(["firefox"]);
            cond.extra_excludes.extend(["thunderbird"]);
            cond.force_paths
                .push(lib.join("Application Support/Firefox"));
            cond.force_paths.push(lib.join("Caches/Firefox"));
        }
        "company.thebrowser.browser" => {
            cond.force_paths.push(lib.join("Application Support/Arc"));
            cond.force_paths.push(lib.join("Caches/Arc"));
        }
        "us.zoom.xos" => {
            cond.extra_includes.extend(["zoom"]);
        }
        "com.logi.optionsplus" => {
            cond.extra_includes.extend(["logioptionsplus", "logipluginservice"]);
            cond.extra_excludes.extend(["login", "logic"]);
        }
        "com.tencent.xinwechat" => {
            cond.extra_includes.extend(["weixin", "wechat"]);
        }
        "com.netease.163music" => {
            cond.extra_includes.extend(["163music", "neteasemusic"]);
        }
        "com.alibaba.dingtalkmac" => {
            cond.extra_includes.extend(["dingtalk"]);
        }
        "com.piriform.ccleaner" => {
            cond.extra_includes.extend(["piriform", "ccleaner"]);
        }
        "com.electron.lark" | "com.bytedance.lark" => {
            cond.extra_includes.extend(["lark", "feishu"]);
        }
        "com.baidu.baidunetdisk-mac" | "com.baidu.netdisk" => {
            cond.extra_includes.extend(["baidunetdisk"]);
        }
        _ => {}
    }

    cond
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
    "syncservices",
    "crashreporter",
    "diagnosticreports",
    "com.apple.sharedfilelist",
];

fn contains_delimited_token(haystack: &str, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let bytes = haystack.as_bytes();
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(token) {
        let pos = start + rel;
        let end = pos + token.len();
        let left_ok = pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric();
        let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = pos + 1;
    }
    false
}

struct AppSearchProfile {
    bundle_ids_lower: Vec<String>,
    vendor_product_pairs: Vec<(String, String)>,
    team_id_lower: Option<String>,
    team_tokens: Vec<String>,
    app_groups_lower: Vec<String>,
    name_candidates: Vec<(String, String)>,
    extra_includes: Vec<String>,
    extra_excludes: Vec<String>,
}

impl AppSearchProfile {
    fn new(
        app_name: &str,
        app_stem: &str,
        localized_name: Option<&str>,
        bundle_id: Option<&str>,
        team_id: Option<String>,
        app_groups: Vec<String>,
        extra_includes: Vec<&str>,
        extra_excludes: Vec<&str>,
    ) -> Self {
        let mut bundle_ids_lower = Vec::new();
        let mut vendor_product_pairs = Vec::new();
        let mut team_tokens = Vec::new();

        if let Some(bid) = bundle_id {
            let bl = bid.trim().to_ascii_lowercase();
            if bl.len() >= 6 {
                bundle_ids_lower.push(bl.clone());
                let parts: Vec<&str> = bl.split('.').filter(|s| !s.is_empty()).collect();
                if parts.len() >= 4 {
                    const STRIP_SUFFIXES: &[&str] = &[
                        "helper", "agent", "launcher", "daemon", "service", "mac", "macos",
                        "desktop", "app", "osx",
                    ];
                    if let Some(last) = parts.last()
                        && STRIP_SUFFIXES.contains(last)
                    {
                        let base = parts[..parts.len() - 1].join(".");
                        if base.len() >= 8 {
                            bundle_ids_lower.push(base);
                        }
                    }
                }
                if parts.len() >= 3 {
                    let vendor = normalize_token(parts[1]);
                    let product = normalize_token(parts[parts.len() - 1]);
                    if vendor.len() >= 4 && product.len() >= 4 && vendor != product {
                        vendor_product_pairs.push((vendor.clone(), product.clone()));
                    }
                    if product.len() >= 4 {
                        team_tokens.push(product);
                    }
                    if vendor.len() >= 5 {
                        team_tokens.push(vendor);
                    }
                }
            }
        }

        let mut raw_names = vec![app_name.to_string(), app_stem.to_string()];
        if let Some(loc) = localized_name {
            raw_names.push(loc.to_string());
        }
        if let Some(s) = strip_trailing_version(app_name) {
            raw_names.push(s);
        }
        if let Some(s) = strip_trailing_version(app_stem) {
            raw_names.push(s);
        }

        let mut name_candidates = Vec::new();
        let mut seen_norm = HashSet::new();
        for n in raw_names {
            let lower = n.trim().to_lowercase();
            let norm = normalize_token(&lower);
            let min_len = if norm.is_ascii() { 4 } else { 2 };
            if norm.chars().count() >= min_len && seen_norm.insert(norm.clone()) {
                if norm.len() >= 4 {
                    team_tokens.push(norm.clone());
                }
                name_candidates.push((lower, norm));
            }
        }

        Self {
            bundle_ids_lower,
            vendor_product_pairs,
            team_id_lower: team_id.map(|t| t.to_ascii_lowercase()),
            team_tokens,
            app_groups_lower: app_groups
                .into_iter()
                .map(|g| g.to_ascii_lowercase())
                .collect(),
            name_candidates,
            extra_includes: extra_includes
                .into_iter()
                .map(|s| s.to_ascii_lowercase())
                .collect(),
            extra_excludes: extra_excludes
                .into_iter()
                .map(|s| s.to_ascii_lowercase())
                .collect(),
        }
    }

    fn matches(&self, entry_name: &str) -> bool {
        let lower = entry_name.to_lowercase();
        if lower.starts_with("com.apple.") || PROTECTED_LIBRARY_NAMES.contains(&lower.as_str()) {
            return false;
        }
        for ex in &self.extra_excludes {
            if lower.contains(ex.as_str()) {
                return false;
            }
        }

        // 1. Exact entitlement application-groups match (100% precision for Group Containers / App Scripts)
        for grp in &self.app_groups_lower {
            if lower == *grp
                || lower.starts_with(&format!("{grp}."))
                || lower.contains(&format!(".{grp}"))
            {
                return true;
            }
        }

        // 2. Bundle ID / Base Bundle ID match
        for bid in &self.bundle_ids_lower {
            if lower == *bid
                || lower.starts_with(&format!("{bid}."))
                || lower.starts_with(&format!("{bid}-"))
                || lower.starts_with(&format!("{bid}_"))
                || lower.contains(&format!(".{bid}"))
            {
                return true;
            }
        }

        let base_no_ext = lower
            .trim_end_matches(".plist")
            .trim_end_matches(".savedstate")
            .trim_end_matches(".binarycookies")
            .trim_end_matches(".log")
            .trim_end_matches(".bom")
            .trim_end_matches(".sfl4")
            .trim_end_matches(".sfl3")
            .trim_end_matches(".sfl2")
            .trim_end_matches(".sfl")
            .trim_end_matches(".crash")
            .trim_end_matches(".ips")
            .trim_end_matches(".diag")
            .trim_end_matches(".lockfile")
            .trim_end_matches(".shipit")
            .trim_end_matches(".app");
        let norm_entry = normalize_token(base_no_ext);

        // 3. Team ID + app/vendor token match (e.g. `8M34BTQQ45.group.com.piriform.osx.ccleaner`)
        if let Some(ref tid) = self.team_id_lower
            && lower.starts_with(&format!("{tid}."))
            && self
                .team_tokens
                .iter()
                .any(|tok| norm_entry.contains(tok.as_str()))
        {
            return true;
        }

        // 4. Both vendor & product tokens from bundle ID present (e.g. `piriform` + `ccleaner`)
        for (vendor, product) in &self.vendor_product_pairs {
            if norm_entry.contains(vendor.as_str()) && norm_entry.contains(product.as_str()) {
                return true;
            }
        }

        // 5. App name / stem / stripped-version / localized name match
        for (cand_lower, cand_norm) in &self.name_candidates {
            if base_no_ext == cand_lower.as_str() || norm_entry == cand_norm.as_str() {
                return true;
            }
            if cand_lower.is_ascii()
                && cand_lower.len() >= 5
                && contains_delimited_token(base_no_ext, cand_lower)
            {
                return true;
            }
        }

        // 6. Pearcleaner per-app explicit include tokens
        for inc in &self.extra_includes {
            if base_no_ext == inc.as_str()
                || (inc.len() >= 4 && contains_delimited_token(base_no_ext, inc))
            {
                return true;
            }
        }

        false
    }
}

#[cfg(test)]
fn entry_matches_app(
    entry_name: &str,
    app_name: &str,
    app_stem: &str,
    bundle_id: Option<&str>,
) -> bool {
    let profile = AppSearchProfile::new(
        app_name,
        app_stem,
        None,
        bundle_id,
        None,
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    profile.matches(entry_name)
}

/// Deep Pearcleaner-style leftover discovery across 35+ user & system locations
/// (including depth-2 vendor subdirectories, UUID containers, entitlements/Team ID matching,
/// PKG receipts, Darwin cache/temp dirs, and per-app conditions).
pub fn inspect_app_uninstall(app_path: &Path) -> Result<AppUninstallPlan, String> {
    let start = Instant::now();
    let lmeta = fs::symlink_metadata(app_path)
        .map_err(|e| format!("Cannot access {}: {e}", app_path.display()))?;
    let canonical = fs::canonicalize(app_path)
        .map_err(|e| format!("Cannot access {}: {e}", app_path.display()))?;
    let meta = fs::symlink_metadata(&canonical)
        .map_err(|e| format!("Cannot stat {}: {e}", canonical.display()))?;

    let display_path = if lmeta.file_type().is_symlink() {
        app_path.to_path_buf()
    } else {
        canonical.clone()
    };

    let stem = display_path
        .file_name()
        .map(|n| n.to_string_lossy().trim_end_matches(".app").to_string())
        .unwrap_or_else(|| "App".to_string());
    let (_, info_plist) = resolve_bundle_root(&canonical);
    let pm = read_plist_fields(&info_plist);
    let arch = detect_macho_arch(&canonical, pm.executable.as_deref());
    let name = pm.display_name.unwrap_or_else(|| stem.clone());
    let localized_name =
        read_localized_display_name(&canonical, &name, pm.bundle_name.as_deref());
    let (app_size, _) = dir_size_fast(&canonical);
    let path_str = display_path.to_string_lossy().to_string();
    let canonical_str = canonical.to_string_lossy().to_string();
    let running_map = running_app_pids();
    let pids = running_map
        .get(&path_str)
        .or_else(|| running_map.get(&canonical_str))
        .cloned()
        .unwrap_or_default();

    let (team_id, app_groups) = extract_codesign_identity(&canonical);
    let home = home_dir();
    let cond = app_special_conditions(pm.bundle_id.as_deref(), &home);

    let profile = AppSearchProfile::new(
        &name,
        &stem,
        localized_name.as_deref(),
        pm.bundle_id.as_deref(),
        team_id,
        app_groups,
        cond.extra_includes,
        cond.extra_excludes,
    );

    let app = InstalledApp {
        id: path_str.clone(),
        name: name.clone(),
        localized_name,
        bundle_id: pm.bundle_id.clone(),
        version: pm.version,
        arch,
        path: path_str,
        size_bytes: app_size,
        modified_days_ago: modified_days(&meta),
        running: !pids.is_empty(),
        running_pids: pids,
    };

    let lib = home.join("Library");
    let (darwin_cache, darwin_temp) = darwin_user_dirs();

    // (kind_label, directory, requires_admin, scan_vendor_depth2, resolve_uuid_containers)
    let mut scan_locations: Vec<(&str, PathBuf, bool, bool, bool)> = vec![
        ("Config", home.join(".config"), false, false, false),
        ("App Support", lib.join("Application Support"), false, true, false),
        ("Crash Reports", lib.join("Application Support/CrashReporter"), false, false, false),
        (
            "Recent Docs",
            lib.join("Application Support/com.apple.sharedfilelist/com.apple.LSSharedFileList.ApplicationRecentDocuments"),
            false,
            false,
            false,
        ),
        ("Caches", lib.join("Caches"), false, true, false),
        ("Sparkle Cache", lib.join("Caches/org.sparkle-project.Sparkle"), false, false, false),
        ("Crashlytics", lib.join("Caches/com.crashlytics"), false, false, false),
        ("Sentry Crash", lib.join("Caches/SentryCrash"), false, false, false),
        ("Help Cache", lib.join("Caches/com.apple.helpd/Generated"), false, false, false),
        ("Preferences", lib.join("Preferences"), false, false, false),
        ("ByHost Prefs", lib.join("Preferences/ByHost"), false, false, false),
        ("Containers", lib.join("Containers"), false, false, true),
        ("Group Containers", lib.join("Group Containers"), false, false, false),
        ("App Scripts", lib.join("Application Scripts"), false, false, false),
        ("Logs", lib.join("Logs"), false, true, false),
        ("Diagnostics", lib.join("Logs/DiagnosticReports"), false, false, false),
        ("Saved State", lib.join("Saved Application State"), false, false, false),
        ("HTTP Storage", lib.join("HTTPStorages"), false, false, false),
        ("WebKit", lib.join("WebKit"), false, false, false),
        ("Cookies", lib.join("Cookies"), false, false, false),
        ("Launch Agents", lib.join("LaunchAgents"), false, false, false),
        ("Internet Plugins", lib.join("Internet Plug-Ins"), false, false, false),
        ("Pref Panes", lib.join("PreferencePanes"), false, false, false),
        ("Services", lib.join("Services"), false, false, false),
        ("Extensions", lib.join("Extensions"), false, false, false),
        ("Sys Support", PathBuf::from("/Library/Application Support"), true, true, false),
        ("Sys Crash", PathBuf::from("/Library/Application Support/CrashReporter"), true, false, false),
        ("Sys Caches", PathBuf::from("/Library/Caches"), true, true, false),
        ("Sys Prefs", PathBuf::from("/Library/Preferences"), true, false, false),
        ("Sys Logs", PathBuf::from("/Library/Logs"), true, false, false),
        ("Sys Diagnostics", PathBuf::from("/Library/Logs/DiagnosticReports"), true, false, false),
        ("Sys LaunchAgents", PathBuf::from("/Library/LaunchAgents"), true, false, false),
        ("Sys LaunchDaemons", PathBuf::from("/Library/LaunchDaemons"), true, false, false),
        ("Helper Tools", PathBuf::from("/Library/PrivilegedHelperTools"), true, false, false),
        ("Sys Pref Panes", PathBuf::from("/Library/PreferencePanes"), true, false, false),
        ("Sys Plugins", PathBuf::from("/Library/Internet Plug-Ins"), true, false, false),
        ("Sys Extensions", PathBuf::from("/Library/Extensions"), true, false, false),
        ("PKG Receipts", PathBuf::from("/private/var/db/receipts"), true, false, false),
        ("Shared Data", PathBuf::from("/Users/Shared"), true, false, false),
        ("Shared Support", PathBuf::from("/Users/Shared/Library/Application Support"), true, false, false),
    ];

    if let Some(dc) = darwin_cache {
        scan_locations.push(("Darwin Cache", dc, false, false, false));
    }
    if let Some(dt) = darwin_temp {
        scan_locations.push(("Darwin Temp", dt, false, false, false));
    }

    let mut matched_paths: Vec<(String, PathBuf, bool)> = scan_locations
        .par_iter()
        .flat_map(|(kind, dir, req_admin, scan_depth2, resolve_uuid)| {
            let Ok(rd) = fs::read_dir(dir) else {
                return Vec::new();
            };
            let mut hits = Vec::new();
            for e in rd.flatten() {
                let p = e.path();
                let Some(ename) = p.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if ename.starts_with('.') {
                    continue;
                }

                let effective_name = if *resolve_uuid && is_uuid_name(ename) {
                    container_metadata_bundle_id(&p).unwrap_or_else(|| ename.to_string())
                } else {
                    ename.to_string()
                };

                if profile.matches(&effective_name) {
                    hits.push(((*kind).to_string(), p, *req_admin));
                } else if *scan_depth2
                    && e.file_type().is_ok_and(|ft| ft.is_dir() && !ft.is_symlink())
                    && !PROTECTED_LIBRARY_NAMES.contains(&ename.to_ascii_lowercase().as_str())
                    && !ename.to_ascii_lowercase().starts_with("com.apple.")
                    && ename != "Steam"
                    && let Ok(sub_rd) = fs::read_dir(&p)
                {
                    for sub in sub_rd.flatten() {
                        let sp = sub.path();
                        let Some(sname) = sp.file_name().and_then(|n| n.to_str()) else {
                            continue;
                        };
                        if !sname.starts_with('.') && profile.matches(sname) {
                            hits.push(((*kind).to_string(), sp, *req_admin));
                        }
                    }
                }
            }
            hits
        })
        .collect();

    // Include Pearcleaner forced paths when present on disk (e.g. VSCode -> ~/Library/Application Support/Code)
    for fp in cond.force_paths {
        if fp.exists() {
            let req_admin = !fp.starts_with(&home);
            matched_paths.push(("App Support".to_string(), fp, req_admin));
        }
    }

    let mut seen = HashSet::new();
    let unique_matches: Vec<(String, PathBuf, bool)> = matched_paths
        .into_iter()
        .filter(|(_, p, _)| {
            let key = fs::canonicalize(p).unwrap_or_else(|_| p.clone());
            key != canonical && seen.insert(key)
        })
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
        let canonical = fs::canonicalize(b).unwrap_or_else(|_| b.clone());
        if let Some(stem) = b.file_name().and_then(|n| n.to_str()) {
            let s = stem.trim_end_matches(".app");
            known_tokens.insert(normalize_token(s));
        }
        let (_, info_plist) = resolve_bundle_root(&canonical);
        let pm = read_plist_fields(&info_plist);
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

    // Allow `~/.config/<entry>`
    let user_config = home.join(".config");
    if let Ok(rel) = resolved.strip_prefix(&user_config) {
        let comps: Vec<String> = rel
            .components()
            .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_string()))
            .collect();
        if !comps.is_empty() && !comps[0].starts_with('.') {
            return Ok(resolved);
        }
    }

    // Allow Darwin user cache / temp entries
    let (darwin_cache, darwin_temp) = darwin_user_dirs();
    for base in [darwin_cache, darwin_temp].into_iter().flatten() {
        let base_canon = fs::canonicalize(&base).unwrap_or(base);
        if let Ok(rel) = resolved.strip_prefix(&base_canon)
            && rel.components().count() >= 1
        {
            return Ok(resolved);
        }
    }

    // Allow strictly allowlisted system leftover directories (never Apple / com.apple.* items)
    let file_name_lower = resolved
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !file_name_lower.starts_with("com.apple.") && file_name_lower != "apple" {
        const ALLOWED_SYS_ROOTS: &[&str] = &[
            "/Library/Application Support",
            "/Library/Caches",
            "/Library/Preferences",
            "/Library/Logs",
            "/Library/LaunchAgents",
            "/Library/LaunchDaemons",
            "/Library/PrivilegedHelperTools",
            "/Library/PreferencePanes",
            "/Library/Internet Plug-Ins",
            "/Library/Extensions",
            "/private/var/db/receipts",
        ];
        for root in ALLOWED_SYS_ROOTS {
            if let Ok(rel) = resolved.strip_prefix(root) {
                let comps: Vec<String> = rel
                    .components()
                    .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_string()))
                    .collect();
                if !comps.is_empty()
                    && !comps[0].eq_ignore_ascii_case("apple")
                    && !comps[0].to_ascii_lowercase().starts_with("com.apple.")
                {
                    return Ok(resolved);
                }
            }
        }

        if let Ok(rel) = resolved.strip_prefix("/Users/Shared") {
            let comps: Vec<String> = rel
                .components()
                .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_string()))
                .collect();
            if comps.len() == 1 && !comps[0].eq_ignore_ascii_case("Library") && !comps[0].starts_with('.') {
                return Ok(resolved);
            }
            if comps.len() >= 3
                && comps[0].eq_ignore_ascii_case("Library")
                && comps[1].eq_ignore_ascii_case("Application Support")
            {
                return Ok(resolved);
            }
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
        let path_str = item.canonical.to_string_lossy();
        let bootout_cmd = if path_str.starts_with("/Library/LaunchDaemons/")
            && path_str.ends_with(".plist")
        {
            "  /bin/launchctl bootout system \"$_mp_src\" 2>/dev/null || true\n".to_string()
        } else if path_str.starts_with("/Library/LaunchAgents/") && path_str.ends_with(".plist") {
            format!("  /bin/launchctl bootout gui/{uid} \"$_mp_src\" 2>/dev/null || true\n")
        } else {
            String::new()
        };
        if permanent {
            script.push_str(&format!(
                "_mp_src={qsrc}\n\
                 _mp_err=$( {{\n\
                 {bootout_cmd}\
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
                 {bootout_cmd}\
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

                // Unload user LaunchAgents cleanly before moving/deleting their plist.
                let user_launch_agents = home_dir().join("Library/LaunchAgents");
                if canonical.starts_with(&user_launch_agents)
                    && canonical
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("plist"))
                {
                    // SAFETY: `libc::getuid` is always safe on POSIX.
                    let uid = unsafe { libc::getuid() };
                    let _ = Command::new("/bin/launchctl")
                        .args(["bootout", &format!("gui/{uid}")])
                        .arg(&canonical)
                        .output();
                }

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

        // Pearcleaner-style Team ID + vendor/product + trailing version digit matching
        let ccleaner_profile = AppSearchProfile::new(
            "CCleaner",
            "CCleaner",
            None,
            Some("com.piriform.ccleaner"),
            Some("8M34BTQQ45".to_string()),
            Vec::new(),
            vec!["piriform", "ccleaner"],
            Vec::new(),
        );
        assert!(ccleaner_profile.matches("8M34BTQQ45.group.com.piriform.osx.ccleaner"));
        assert!(ccleaner_profile.matches("com.piriform.ccleaner.services.xpc.plist"));
        assert!(!ccleaner_profile.matches("8DKG4XB37M.group.com.nektony.MacCleaner-PRO-SIII"));

        assert_eq!(strip_trailing_version("Alfred 4"), Some("Alfred".to_string()));
        assert_eq!(
            strip_trailing_version("Firefox 120.0"),
            Some("Firefox".to_string())
        );
        assert_eq!(strip_trailing_version("WeChat"), None);

        let alfred_profile = AppSearchProfile::new(
            "Alfred 4",
            "Alfred 4",
            None,
            Some("com.runningwithcrayons.Alfred"),
            None,
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        assert!(alfred_profile.matches("Alfred"));
        assert!(alfred_profile.matches("com.runningwithcrayons.Alfred-Preferences.plist"));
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
