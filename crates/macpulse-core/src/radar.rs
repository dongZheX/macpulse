//! AI Model & Zombie Build Radar:
//! 1) Discovers dormant developer project build directories (`node_modules`, Rust `target`,
//!    `.venv`, `Pods`, `.next`, `.gradle`, `build`) ranked by size & project inactivity days.
//! 2) Discovers local LLM / AI model weights scattered across Ollama, HuggingFace Hub,
//!    LM Studio, Whisper, PyTorch, and MLX caches.

use crate::disk::{expand_tilde, has_full_disk_access, home_dir};
use crate::fastwalk::{BulkObjKind, read_dir_bulk};
use crate::xray::fast_dir_stats;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ZombieBuildItem {
    pub id: String,
    pub project_name: String,
    pub project_path: String,
    pub artifact_name: String,
    pub artifact_kind: String,
    pub path: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub days_stale: u64,
    pub is_zombie: bool,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiModelItem {
    pub id: String,
    pub provider: String,
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub modified_days_ago: Option<u64>,
    pub hint: String,
    pub can_trash: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevAiRadarResult {
    pub scanned_roots: Vec<String>,
    pub stale_days_threshold: u64,
    pub zombie_builds: Vec<ZombieBuildItem>,
    pub ai_models: Vec<AiModelItem>,
    pub total_builds_bytes: u64,
    pub total_zombie_bytes: u64,
    pub zombie_count: usize,
    pub total_ai_bytes: u64,
    pub elapsed_ms: u64,
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn mtime_days_ago(path: &Path, now: i64) -> Option<u64> {
    let m = fs::metadata(path).ok()?;
    let mtime = m.mtime();
    if mtime <= 0 {
        return None;
    }
    Some(now.saturating_sub(mtime) as u64 / 86_400)
}

/// Estimate how many days have elapsed since the project was last actively worked on
/// by checking `.git/index`, `.git/HEAD`, `.git/logs/HEAD`, manifests, and project root mtime.
fn project_days_stale(project_dir: &Path, now: i64) -> u64 {
    let probes = [
        project_dir.join(".git/index"),
        project_dir.join(".git/logs/HEAD"),
        project_dir.join(".git/HEAD"),
        project_dir.join("package.json"),
        project_dir.join("Cargo.toml"),
        project_dir.join("pyproject.toml"),
        project_dir.join("go.mod"),
        project_dir.join("Podfile"),
        project_dir.join("src"),
        project_dir.to_path_buf(),
    ];

    let mut newest_mtime: i64 = 0;
    for p in probes {
        if let Ok(m) = fs::metadata(&p) {
            let t = m.mtime();
            if t > newest_mtime {
                newest_mtime = t;
            }
        }
    }

    if newest_mtime <= 0 {
        return 0;
    }
    now.saturating_sub(newest_mtime) as u64 / 86_400
}

fn classify_artifact(dir_name: &str, parent: &Path) -> Option<(&'static str, &'static str)> {
    match dir_name {
        "node_modules" => Some((
            "Node.js 依赖",
            "安全可删：随时可用 npm/pnpm/yarn install 恢复，绝不影响源码",
        )),
        "target" => {
            let target_dir = parent.join("target");
            let looks_like_cargo_or_maven = target_dir.join("CACHEDIR.TAG").exists()
                || target_dir.join("debug").is_dir()
                || target_dir.join("release").is_dir()
                || target_dir.join("classes").is_dir()
                || target_dir.join("maven-status").is_dir();
            if looks_like_cargo_or_maven
                && (parent.join("Cargo.toml").exists() || parent.join("pom.xml").exists())
            {
                Some((
                    "Rust / Maven 编译产物",
                    "安全可删：下次 cargo/mvn build 自动重建，通常单项目占 1–10 GB",
                ))
            } else {
                None
            }
        }
        ".build" => {
            if parent.join("Package.swift").exists() {
                Some((
                    "SwiftPM 编译产物",
                    "安全可删：下次 swift build 自动重建",
                ))
            } else {
                None
            }
        }
        ".venv" | "venv" => {
            if parent.join("pyproject.toml").exists()
                || parent.join("requirements.txt").exists()
                || parent.join(dir_name).join("pyvenv.cfg").exists()
            {
                Some((
                    "Python 虚拟环境",
                    "安全可删：可随时通过 uv/pip/venv 重建依赖",
                ))
            } else {
                None
            }
        }
        ".next" | ".nuxt" | ".svelte-kit" | ".turbo" => Some((
            "前端框架构建缓存",
            "安全可删：开发/构建时自动重新生成",
        )),
        "Pods" => {
            if parent.join("Podfile").exists() {
                Some((
                    "CocoaPods 依赖",
                    "安全可删：可通过 pod install 一键恢复",
                ))
            } else {
                None
            }
        }
        ".gradle" => Some((
            "Gradle 本地构建缓存",
            "安全可删：下次 Gradle 构建自动生成",
        )),
        "build" | "DerivedData" => {
            let build_dir = parent.join(dir_name);
            let verified_build_output = dir_name == "DerivedData"
                || build_dir.join("CMakeCache.txt").exists()
                || build_dir.join("build.ninja").exists()
                || (parent.join("build.gradle").exists() || parent.join("build.gradle.kts").exists())
                || (parent.join("pubspec.yaml").exists() && build_dir.join("flutter_assets").exists());
            if verified_build_output {
                Some((
                    "项目编译输出目录",
                    "安全可删：纯编译产物，下次构建重新生成",
                ))
            } else {
                None
            }
        }
        _ => None,
    }
}

const SKIP_WALK_DIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "Library",
    "Applications",
    ".Trash",
    ".cargo",
    ".rustup",
    ".npm",
    ".pnpm-store",
    ".cache",
    ".ollama",
    ".lmstudio",
    ".colima",
    "OrbStack",
    "Movies",
    "Music",
    "Pictures",
    "Public",
];

fn collect_artifact_candidates(
    root: &Path,
    max_depth: usize,
) -> Vec<(PathBuf, PathBuf, String, &'static str, &'static str)> {
    let mut found = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];

    while let Some((dir, depth)) = stack.pop() {
        if depth > max_depth {
            continue;
        }
        let mut subdirs: Vec<(String, PathBuf)> = Vec::new();
        let _ = read_dir_bulk(&dir, |entry| {
            if entry.kind == BulkObjKind::Dir {
                subdirs.push((entry.name.clone(), dir.join(&entry.name)));
            }
        });

        for (name, child_path) in subdirs {
            if SKIP_WALK_DIRS.contains(&name.as_str()) || name.ends_with(".app") {
                continue;
            }
            if let Some((kind, hint)) = classify_artifact(&name, &dir) {
                found.push((dir.clone(), child_path, name, kind, hint));
                // Never recurse inside node_modules / target / .venv / Pods!
                continue;
            }
            if name.starts_with('.') {
                continue;
            }
            if depth < max_depth {
                stack.push((child_path, depth + 1));
            }
        }
    }

    found
}

fn default_dev_roots() -> Vec<PathBuf> {
    let home = home_dir();
    let fda = has_full_disk_access();
    let mut candidates = vec![
        "Projects",
        "projects",
        "Code",
        "code",
        "Developer",
        "Workspace",
        "workspace",
        "Work",
        "work",
        "src",
        "dev",
    ];
    if fda {
        candidates.push("Documents");
        candidates.push("Desktop");
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for rel in candidates {
        let p = home.join(rel);
        if p.is_dir()
            && let Ok(canon) = fs::canonicalize(&p)
            && seen.insert(canon)
        {
            out.push(p);
        }
    }
    out
}

/// Scan Ollama local models by reading `~/.ollama/models/manifests` and summing blob sizes.
fn scan_ollama_models(home: &Path, now: i64) -> Vec<AiModelItem> {
    let manifests_root = home.join(".ollama/models/manifests");
    let blobs_root = home.join(".ollama/models/blobs");
    if !manifests_root.is_dir() {
        return Vec::new();
    }

    let mut manifest_files: Vec<(String, PathBuf)> = Vec::new();
    let mut stack = vec![manifests_root.clone()];
    while let Some(dir) = stack.pop() {
        if let Ok(rd) = fs::read_dir(&dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.is_file() {
                    // Format relative path like `registry.ollama.ai/library/qwen2.5/14b` -> `qwen2.5:14b`
                    if let Ok(rel) = p.strip_prefix(&manifests_root) {
                        let parts: Vec<String> = rel
                            .components()
                            .map(|c| c.as_os_str().to_string_lossy().into_owned())
                            .collect();
                        let display_name = if parts.len() >= 2 {
                            let tag = &parts[parts.len() - 1];
                            let model = &parts[parts.len() - 2];
                            let ns = if parts.len() >= 3 && parts[parts.len() - 3] != "library" {
                                format!("{}/", parts[parts.len() - 3])
                            } else {
                                String::new()
                            };
                            format!("{ns}{model}:{tag}")
                        } else {
                            rel.to_string_lossy().into_owned()
                        };
                        manifest_files.push((display_name, p));
                    }
                }
            }
        }
    }

    let mut out = Vec::new();
    for (model_name, manifest_path) in manifest_files {
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };

        let mut total_size = 0u64;
        let mut blob_count = 0u64;
        let mut seen_digests = HashSet::new();

        let mut add_layer = |val: &serde_json::Value| {
            if let Some(digest) = val.get("digest").and_then(|d| d.as_str())
                && seen_digests.insert(digest.to_string())
            {
                let blob_file = blobs_root.join(digest.replace(':', "-"));
                if let Ok(meta) = fs::metadata(&blob_file) {
                    total_size = total_size.saturating_add(meta.len());
                    blob_count += 1;
                } else if let Some(sz) = val.get("size").and_then(|s| s.as_u64()) {
                    total_size = total_size.saturating_add(sz);
                    blob_count += 1;
                }
            }
        };

        if let Some(cfg) = json.get("config") {
            add_layer(cfg);
        }
        if let Some(layers) = json.get("layers").and_then(|l| l.as_array()) {
            for layer in layers {
                add_layer(layer);
            }
        }

        if total_size == 0 {
            continue;
        }

        out.push(AiModelItem {
            id: format!("ollama-{model_name}"),
            provider: "Ollama".to_string(),
            name: model_name.clone(),
            path: manifest_path.to_string_lossy().into_owned(),
            size_bytes: total_size,
            file_count: blob_count,
            modified_days_ago: mtime_days_ago(&manifest_path, now),
            hint: format!("建议在终端运行 `ollama rm {model_name}` 安全卸载模型并释放 Blob 空间"),
            can_trash: false,
        });
    }

    out
}

/// Scan HuggingFace Hub, LM Studio, Whisper, PyTorch, and MLX local model caches.
fn scan_other_ai_models(home: &Path, now: i64, min_bytes: u64) -> Vec<AiModelItem> {
    let mut candidates: Vec<(String, String, PathBuf, String, bool)> = Vec::new();

    // 1) HuggingFace Hub (`~/.cache/huggingface/hub/models--org--repo`)
    let hf_hub = home.join(".cache/huggingface/hub");
    if let Ok(rd) = fs::read_dir(&hf_hub) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() {
                let fname = ent.file_name().to_string_lossy().into_owned();
                if let Some(rest) = fname.strip_prefix("models--") {
                    let pretty = rest.replace("--", "/");
                    candidates.push((
                        "HuggingFace".to_string(),
                        pretty,
                        p,
                        "HuggingFace 本地缓存权重，可安全移入废纸篓（需要时会重新下载）".to_string(),
                        true,
                    ));
                } else if let Some(rest) = fname.strip_prefix("datasets--") {
                    let pretty = format!("[dataset] {}", rest.replace("--", "/"));
                    candidates.push((
                        "HuggingFace".to_string(),
                        pretty,
                        p,
                        "HuggingFace 本地缓存数据集，可安全移入废纸篓".to_string(),
                        true,
                    ));
                }
            }
        }
    }

    // 2) LM Studio (`~/.lmstudio/models` & `~/.cache/lm-studio/models`)
    for lm_root in [
        home.join(".lmstudio/models"),
        home.join(".cache/lm-studio/models"),
    ] {
        if let Ok(rd) = fs::read_dir(&lm_root) {
            for publisher in rd.flatten() {
                let pub_path = publisher.path();
                if !pub_path.is_dir() {
                    continue;
                }
                let pub_name = publisher.file_name().to_string_lossy().into_owned();
                if let Ok(models) = fs::read_dir(&pub_path) {
                    for m in models.flatten() {
                        let mp = m.path();
                        let mname = m.file_name().to_string_lossy().into_owned();
                        candidates.push((
                            "LM Studio".to_string(),
                            format!("{pub_name}/{mname}"),
                            mp,
                            "LM Studio 本地量化模型权重（GGUF/MLX），可安全移入废纸篓".to_string(),
                            true,
                        ));
                    }
                }
            }
        }
    }

    // 3) Single-folder caches (Whisper, PyTorch Hub, MLX, Diffusers, GPT4All, Jan)
    let single_caches = [
        ("Whisper", "Whisper 语音识别模型缓存", ".cache/whisper"),
        ("PyTorch", "PyTorch Hub 模型权重缓存", ".cache/torch/hub"),
        ("MLX", "Apple MLX 模型缓存", ".cache/mlx"),
        ("ModelScope", "ModelScope 魔搭模型缓存", ".cache/modelscope/hub"),
        ("Jan AI", "Jan 本地大模型存储", "jan/models"),
    ];
    for (provider, label, rel) in single_caches {
        let p = home.join(rel);
        if p.is_dir() {
            candidates.push((
                provider.to_string(),
                label.to_string(),
                p,
                format!("{provider} 本地模型缓存，可安全移入废纸篓释放空间"),
                true,
            ));
        }
    }

    candidates
        .par_iter()
        .filter_map(|(provider, name, path, hint, can_trash)| {
            let (size_bytes, file_count) = fast_dir_stats(path);
            if size_bytes < min_bytes {
                return None;
            }
            Some(AiModelItem {
                id: format!("ai-{}-{}", provider.to_ascii_lowercase(), name),
                provider: provider.clone(),
                name: name.clone(),
                path: path.to_string_lossy().into_owned(),
                size_bytes,
                file_count,
                modified_days_ago: mtime_days_ago(path, now),
                hint: hint.clone(),
                can_trash: *can_trash,
            })
        })
        .collect()
}

/// Run the AI Model & Zombie Build Radar.
/// If `custom_root` is `None`, automatically scans common developer workspace directories under `~`.
pub fn scan_dev_ai_radar(
    custom_root: Option<&str>,
    stale_days_threshold: u64,
    min_size_bytes: u64,
) -> DevAiRadarResult {
    let start = Instant::now();
    let now = now_secs();
    let home = home_dir();

    let roots: Vec<PathBuf> = match custom_root {
        Some(r) if !r.trim().is_empty() => vec![expand_tilde(r)],
        _ => default_dev_roots(),
    };
    let scanned_roots: Vec<String> = roots
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();

    // 1) Discover candidate build artifacts across roots
    let candidates: Vec<(PathBuf, PathBuf, String, &'static str, &'static str)> = roots
        .par_iter()
        .flat_map(|r| collect_artifact_candidates(r, 5))
        .collect();

    // 2) Measure exact APFS size & project staleness in parallel
    let mut zombie_builds: Vec<ZombieBuildItem> = candidates
        .par_iter()
        .filter_map(|(project_dir, artifact_path, artifact_name, kind, hint)| {
            let (size_bytes, file_count) = fast_dir_stats(artifact_path);
            if size_bytes < min_size_bytes {
                return None;
            }
            let days_stale = project_days_stale(project_dir, now);
            let project_name = project_dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| project_dir.to_string_lossy().into_owned());
            let path_str = artifact_path.to_string_lossy().into_owned();
            Some(ZombieBuildItem {
                id: format!("zb-{path_str}"),
                project_name,
                project_path: project_dir.to_string_lossy().into_owned(),
                artifact_name: artifact_name.clone(),
                artifact_kind: (*kind).to_string(),
                path: path_str,
                size_bytes,
                file_count,
                days_stale,
                is_zombie: days_stale >= stale_days_threshold,
                hint: (*hint).to_string(),
            })
        })
        .collect();

    // Sort zombies first, then by size descending
    zombie_builds.sort_by(|a, b| {
        b.is_zombie
            .cmp(&a.is_zombie)
            .then_with(|| b.size_bytes.cmp(&a.size_bytes))
    });

    // 3) Scan local AI models
    let mut ai_models = scan_ollama_models(&home, now);
    ai_models.extend(scan_other_ai_models(&home, now, min_size_bytes));
    ai_models.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));

    let total_builds_bytes = zombie_builds
        .iter()
        .fold(0u64, |acc, b| acc.saturating_add(b.size_bytes));
    let total_zombie_bytes = zombie_builds
        .iter()
        .filter(|b| b.is_zombie)
        .fold(0u64, |acc, b| acc.saturating_add(b.size_bytes));
    let zombie_count = zombie_builds.iter().filter(|b| b.is_zombie).count();
    let total_ai_bytes = ai_models
        .iter()
        .fold(0u64, |acc, m| acc.saturating_add(m.size_bytes));

    DevAiRadarResult {
        scanned_roots,
        stale_days_threshold,
        zombie_builds,
        ai_models,
        total_builds_bytes,
        total_zombie_bytes,
        zombie_count,
        total_ai_bytes,
        elapsed_ms: start.elapsed().as_millis() as u64,
    }
}
