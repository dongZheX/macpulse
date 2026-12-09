//! System Data X-Ray: decodes macOS's opaque "System Data" storage bar into
//! concrete, actionable culprits (APFS local snapshots, IM container bloat,
//! virtualization/Docker/Xcode hidden stores, and system caches/backups).

use crate::disk::{expand_tilde, home_dir};
use crate::fastwalk::{BulkObjKind, read_dir_bulk};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum XrayCategory {
    Snapshot,
    ImContainer,
    DevVm,
    BackupSystem,
    ContainerBloat,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApfsSnapshotItem {
    pub name: String,
    pub uuid: Option<String>,
    /// "time_machine" | "os_update" | "other"
    pub kind: String,
    pub date_tag: Option<String>,
    pub purgeable: bool,
    pub deletable: bool,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XrayCulprit {
    pub id: String,
    pub name: String,
    pub category: XrayCategory,
    pub path: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub explanation: String,
    pub action_hint: String,
    pub can_trash: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemDataXrayResult {
    pub snapshots: Vec<ApfsSnapshotItem>,
    pub tm_snapshot_count: usize,
    pub os_snapshot_count: usize,
    pub items: Vec<XrayCulprit>,
    pub total_decoded_bytes: u64,
    pub im_bytes: u64,
    pub dev_vm_bytes: u64,
    pub backup_system_bytes: u64,
    pub container_bloat_bytes: u64,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotActionResult {
    pub success: bool,
    pub message: String,
}

/// Fast APFS directory size & file count using `getattrlistbulk(2)` with parallel
/// top-level subtree fan-out so massive directories like `~/Library/Caches` finish in seconds.
pub(crate) fn fast_dir_stats(root: &Path) -> (u64, u64) {
    if !root.exists() {
        return (0, 0);
    }
    if root.is_file() {
        let sz = root.metadata().map(|m| m.len()).unwrap_or(0);
        return (sz, 1);
    }

    let mut top_bytes = 0u64;
    let mut top_files = 0u64;
    let mut subdirs: Vec<PathBuf> = Vec::new();

    let _ = read_dir_bulk(root, |entry| match entry.kind {
        BulkObjKind::File => {
            top_bytes = top_bytes.saturating_add(entry.size_bytes);
            top_files += 1;
        }
        BulkObjKind::Dir => {
            subdirs.push(root.join(entry.name));
        }
        _ => {}
    });

    let (sub_bytes, sub_files) = subdirs
        .par_iter()
        .map(|sub| fast_dir_stats_single(sub))
        .reduce(|| (0, 0), |(ab, af), (bb, bf)| (ab.saturating_add(bb), af + bf));

    (top_bytes.saturating_add(sub_bytes), top_files + sub_files)
}

fn fast_dir_stats_single(root: &Path) -> (u64, u64) {
    let mut total_bytes = 0u64;
    let mut total_files = 0u64;
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    let mut seen_inodes: HashSet<(u64, u64)> = HashSet::new();

    while let Some(dir) = stack.pop() {
        let _ = read_dir_bulk(&dir, |entry| match entry.kind {
            BulkObjKind::File => {
                if entry.nlink > 1 && !seen_inodes.insert((entry.dev, entry.ino)) {
                    return;
                }
                total_bytes = total_bytes.saturating_add(entry.size_bytes);
                total_files += 1;
            }
            BulkObjKind::Dir => {
                stack.push(dir.join(entry.name));
            }
            _ => {}
        });
    }

    (total_bytes, total_files)
}

/// Resolve cryptic UUID container directories (e.g. Apple Silicon iPad/iOS apps) via
/// `.com.apple.containermanagerd.metadata.plist` (`MCMMetadataIdentifier`).
fn resolve_container_display_name(dir: &Path, fallback: &str) -> String {
    let meta_plist = dir.join(".com.apple.containermanagerd.metadata.plist");
    if !meta_plist.exists() {
        return fallback.to_string();
    }
    if let Ok(out) = Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", "Print :MCMMetadataIdentifier"])
        .arg(&meta_plist)
        .output()
        && out.status.success()
    {
        let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !id.is_empty() {
            return id;
        }
    }
    fallback.to_string()
}

fn parse_apfs_snapshots() -> Vec<ApfsSnapshotItem> {
    let mut snapshots = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();

    if let Ok(out) = Command::new("/usr/sbin/diskutil")
        .args(["apfs", "listSnapshots", "/"])
        .output()
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut cur_uuid: Option<String> = None;
        let mut cur_name: Option<String> = None;
        let mut cur_purgeable = false;
        let mut cur_note: Option<String> = None;

        let flush = |snapshots: &mut Vec<ApfsSnapshotItem>,
                     seen: &mut HashSet<String>,
                     uuid: &mut Option<String>,
                     name: &mut Option<String>,
                     purgeable: &mut bool,
                     note: &mut Option<String>| {
            if let Some(n) = name.take() {
                if seen.insert(n.clone()) {
                    snapshots.push(classify_snapshot(n, uuid.take(), *purgeable, note.take()));
                } else {
                    *uuid = None;
                    *note = None;
                }
            }
            *purgeable = false;
        };

        for line in stdout.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("+-- ") {
                flush(
                    &mut snapshots,
                    &mut seen_names,
                    &mut cur_uuid,
                    &mut cur_name,
                    &mut cur_purgeable,
                    &mut cur_note,
                );
                cur_uuid = Some(rest.trim().to_string());
            } else if let Some(rest) = trimmed.strip_prefix("|   Name:") {
                cur_name = Some(rest.trim().to_string());
            } else if let Some(rest) = trimmed.strip_prefix("Name:") {
                cur_name = Some(rest.trim().to_string());
            } else if trimmed.contains("Purgeable:") {
                cur_purgeable = trimmed.to_ascii_lowercase().contains("yes");
            } else if let Some(idx) = trimmed.find("NOTE:") {
                cur_note = Some(trimmed[idx + 5..].trim().to_string());
            }
        }
        flush(
            &mut snapshots,
            &mut seen_names,
            &mut cur_uuid,
            &mut cur_name,
            &mut cur_purgeable,
            &mut cur_note,
        );
    }

    // Supplement with `tmutil listlocalsnapshots /` (catches Data volume TM snapshots)
    if let Ok(out) = Command::new("/usr/bin/tmutil")
        .args(["listlocalsnapshots", "/"])
        .output()
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        for line in stdout.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("com.apple.") && seen_names.insert(trimmed.to_string()) {
                snapshots.push(classify_snapshot(trimmed.to_string(), None, true, None));
            }
        }
    }

    snapshots
}

fn classify_snapshot(
    name: String,
    uuid: Option<String>,
    purgeable: bool,
    note: Option<String>,
) -> ApfsSnapshotItem {
    if let Some(rest) = name.strip_prefix("com.apple.TimeMachine.") {
        // e.g. com.apple.TimeMachine.2026-12-09-120000.local -> date_tag = 2026-12-09-120000
        let date_tag = rest.strip_suffix(".local").unwrap_or(rest).to_string();
        ApfsSnapshotItem {
            name,
            uuid,
            kind: "time_machine".to_string(),
            date_tag: Some(date_tag),
            purgeable: true,
            deletable: true,
            note: note.or_else(|| {
                Some("时间机器本地快照会锁住已删除文件的 APFS 空间，可安全瘦身释放".to_string())
            }),
        }
    } else if name.starts_with("com.apple.os.update") {
        ApfsSnapshotItem {
            name,
            uuid,
            kind: "os_update".to_string(),
            date_tag: None,
            purgeable,
            deletable: false,
            note: note.or_else(|| {
                Some("macOS 系统更新/启动快照（只读受保护），完成系统更新或重启后由系统自动回收".to_string())
            }),
        }
    } else {
        ApfsSnapshotItem {
            name,
            uuid,
            kind: "other".to_string(),
            date_tag: None,
            purgeable,
            deletable: false,
            note,
        }
    }
}

struct KnownProbe {
    id: &'static str,
    name: &'static str,
    category: XrayCategory,
    rel_or_abs: &'static str,
    explanation: &'static str,
    action_hint: &'static str,
    can_trash: bool,
}

const KNOWN_PROBES: &[KnownProbe] = &[
    // IM & Chat Containers
    KnownProbe {
        id: "im-wechat",
        name: "微信 (WeChat) 容器与聊天媒体",
        category: XrayCategory::ImContainer,
        rel_or_abs: "~/Library/Containers/com.tencent.xinWeChat",
        explanation: "微信接收的图片、视频、文件全部堆积在隐藏沙盒容器，被 macOS 归类为「系统数据」",
        action_hint: "建议在微信「设置 → 存储空间管理」清理，或进入目录定位大视频文件",
        can_trash: false,
    },
    KnownProbe {
        id: "im-qq",
        name: "QQ 容器与聊天缓存",
        category: XrayCategory::ImContainer,
        rel_or_abs: "~/Library/Containers/com.tencent.qq",
        explanation: "QQ 群图片、视频与接收文件隐藏在沙盒容器中",
        action_hint: "可在 QQ 设置清理缓存或打开目录选择性删除",
        can_trash: false,
    },
    KnownProbe {
        id: "im-wecom",
        name: "企业微信 (WeCom) 容器",
        category: XrayCategory::ImContainer,
        rel_or_abs: "~/Library/Containers/com.tencent.WeWorkMac",
        explanation: "企业微信办公文件、视频和缓存默认存放在用户沙盒目录",
        action_hint: "建议在企业微信设置中清理，或进入目录按大小清理",
        can_trash: false,
    },
    KnownProbe {
        id: "im-telegram",
        name: "Telegram 媒体缓存",
        category: XrayCategory::ImContainer,
        rel_or_abs: "~/Library/Group Containers/6N38VWS5BX.ru.keepcoder.Telegram",
        explanation: "Telegram 频道自动下载的大量视频与图片缓存",
        action_hint: "可安全在 Telegram 设置中降低缓存上限，或清理 postbox/media",
        can_trash: false,
    },
    KnownProbe {
        id: "im-feishu",
        name: "飞书 / Lark 缓存与数据",
        category: XrayCategory::ImContainer,
        rel_or_abs: "~/Library/Application Support/LarkShell",
        explanation: "飞书客户端离线缓存、图片与历史版本更新包",
        action_hint: "可在飞书设置清理缓存，或打开目录查看 Cache 子目录",
        can_trash: false,
    },
    KnownProbe {
        id: "im-dingtalk",
        name: "钉钉容器数据",
        category: XrayCategory::ImContainer,
        rel_or_abs: "~/Library/Containers/com.alibaba.DingTalkMac",
        explanation: "钉钉聊天记录缓存、会议录音与附件",
        action_hint: "建议在钉钉内清理或定位大附件",
        can_trash: false,
    },
    KnownProbe {
        id: "im-slack",
        name: "Slack 缓存与离线数据",
        category: XrayCategory::ImContainer,
        rel_or_abs: "~/Library/Application Support/Slack",
        explanation: "Electron 缓存与频道历史媒体文件",
        action_hint: "可安全清理其中的 Cache / Service Worker 子目录",
        can_trash: false,
    },
    KnownProbe {
        id: "im-discord",
        name: "Discord 缓存",
        category: XrayCategory::ImContainer,
        rel_or_abs: "~/Library/Application Support/discord/Cache",
        explanation: "Discord 图片/视频浏览缓存，删后自动重建",
        action_hint: "可直接移入废纸篓释放空间",
        can_trash: true,
    },
    // Dev & Virtualization VMs
    KnownProbe {
        id: "vm-docker",
        name: "Docker Desktop 虚拟磁盘 (Docker.raw)",
        category: XrayCategory::DevVm,
        rel_or_abs: "~/Library/Containers/com.docker.docker/Data/vms",
        explanation: "Docker 镜像与容器底层 raw 磁盘，删镜像后常常不会自动缩小",
        action_hint: "运行 `docker system prune -a` 或在 Docker Settings 中压缩磁盘",
        can_trash: false,
    },
    KnownProbe {
        id: "vm-orbstack",
        name: "OrbStack Linux / Docker 虚拟存储",
        category: XrayCategory::DevVm,
        rel_or_abs: "~/OrbStack",
        explanation: "OrbStack 管理的容器镜像与 Linux 虚拟机数据",
        action_hint: "运行 `docker system prune` 或在 OrbStack 界面清理未用镜像",
        can_trash: false,
    },
    KnownProbe {
        id: "vm-colima",
        name: "Colima 虚拟机磁盘",
        category: XrayCategory::DevVm,
        rel_or_abs: "~/.colima",
        explanation: "Colima Lima VM 磁盘镜像与容器层数据",
        action_hint: "确认不需要后可通过 `colima delete` 回收空间",
        can_trash: false,
    },
    KnownProbe {
        id: "dev-xcode-derived",
        name: "Xcode DerivedData 编译产物",
        category: XrayCategory::DevVm,
        rel_or_abs: "~/Library/Developer/Xcode/DerivedData",
        explanation: "Xcode 历史项目编译索引与中间产物，最常见的系统数据大户",
        action_hint: "可 100% 安全移入废纸篓，下次编译自动重建",
        can_trash: true,
    },
    KnownProbe {
        id: "dev-xcode-simulators",
        name: "iOS / watchOS 模拟器设备数据",
        category: XrayCategory::DevVm,
        rel_or_abs: "~/Library/Developer/CoreSimulator/Devices",
        explanation: "各版本 iOS 模拟器磁盘映像与安装的调试 App",
        action_hint: "可运行 `xcrun simctl delete unavailable` 清理旧版模拟器",
        can_trash: false,
    },
    KnownProbe {
        id: "dev-xcode-runtimes",
        name: "CoreSimulator 系统镜像 (Runtimes)",
        category: XrayCategory::DevVm,
        rel_or_abs: "/Library/Developer/CoreSimulator/Volumes",
        explanation: "每个 iOS 模拟器系统镜像占用 6–10 GB，被算进系统数据",
        action_hint: "在 Xcode → Settings → Components 中移除旧版 Simulator Runtime",
        can_trash: false,
    },
    KnownProbe {
        id: "dev-xcode-devicesupport",
        name: "Xcode 真机调试符号 (iOS DeviceSupport)",
        category: XrayCategory::DevVm,
        rel_or_abs: "~/Library/Developer/Xcode/iOS DeviceSupport",
        explanation: "连接过的历史 iPhone 系统版本的调试符号，每版 2–5 GB",
        action_hint: "可安全移入废纸篓，连真机时会按需重新提取",
        can_trash: true,
    },
    KnownProbe {
        id: "dev-android-sdk",
        name: "Android SDK & 模拟器镜像",
        category: XrayCategory::DevVm,
        rel_or_abs: "~/Library/Android/sdk",
        explanation: "Android 系统镜像、NDK 与旧版构建工具",
        action_hint: "在 Android Studio SDK Manager 中卸载旧版镜像",
        can_trash: false,
    },
    // Backups & macOS System Data
    KnownProbe {
        id: "sys-ios-backups",
        name: "iPhone / iPad 本地整机备份 (MobileSync)",
        category: XrayCategory::BackupSystem,
        rel_or_abs: "~/Library/Application Support/MobileSync/Backup",
        explanation: "Finder / iTunes 留下的手机整机备份，单份可达 30–150 GB",
        action_hint: "如已使用 iCloud 备份或不再需要旧备份，可前往目录删除",
        can_trash: false,
    },
    KnownProbe {
        id: "sys-user-caches",
        name: "用户应用缓存总库 (~/Library/Caches)",
        category: XrayCategory::BackupSystem,
        rel_or_abs: "~/Library/Caches",
        explanation: "各类 App 堆积的临时缓存文件，建议到「智能清理」中按安全等级逐项清理",
        action_hint: "切勿整目录删除，可在「智能清理」中展开内部精准勾选",
        can_trash: false,
    },
    KnownProbe {
        id: "sys-user-logs",
        name: "应用与诊断日志 (~/Library/Logs)",
        category: XrayCategory::BackupSystem,
        rel_or_abs: "~/Library/Logs",
        explanation: "长期积累的崩溃日志、运行日志与诊断报告",
        action_hint: "点击在 Finder 中打开，选择性删除内部陈年日志文件（已保护根目录本身）",
        can_trash: false,
    },
    KnownProbe {
        id: "sys-trash",
        name: "废纸篓未倾倒文件 (~/.Trash)",
        category: XrayCategory::BackupSystem,
        rel_or_abs: "~/.Trash",
        explanation: "已删除但仍停留在废纸篓中的文件会继续占用磁盘",
        action_hint: "点击右上角「清空废纸篓」立即释放",
        can_trash: false,
    },
    KnownProbe {
        id: "sys-aerials",
        name: "macOS 动态航拍壁纸缓存",
        category: XrayCategory::BackupSystem,
        rel_or_abs: "/Library/Application Support/com.apple.idleassetsd",
        explanation: "macOS Sonoma/Sequoia/Tahoe 下载的 4K 动态航拍屏保视频（常占 5–25 GB）",
        action_hint: "需要管理员权限，可在系统设置减少下载的动态屏保或打开目录查看",
        can_trash: false,
    },
    KnownProbe {
        id: "sys-updates",
        name: "macOS 系统更新安装包残留 (/Library/Updates)",
        category: XrayCategory::BackupSystem,
        rel_or_abs: "/Library/Updates",
        explanation: "未完成或残留的 macOS 更新缓存",
        action_hint: "完成系统更新重启后通常会自动清理",
        can_trash: false,
    },
];

/// Run System Data X-Ray: decodes APFS snapshots + known System Data culprits +
/// unexpected top-heavy `~/Library/Containers` & `Group Containers`.
pub fn scan_system_data_xray(min_size_bytes: u64) -> SystemDataXrayResult {
    let start = Instant::now();
    let home = home_dir();

    // 1) APFS Snapshots
    let snapshots = parse_apfs_snapshots();
    let tm_snapshot_count = snapshots.iter().filter(|s| s.kind == "time_machine").count();
    let os_snapshot_count = snapshots.iter().filter(|s| s.kind == "os_update").count();

    // Track already-covered paths so Container Bloat scan doesn't duplicate them
    let mut covered_paths: HashSet<PathBuf> = HashSet::new();
    for p in KNOWN_PROBES {
        covered_paths.insert(expand_tilde(p.rel_or_abs));
    }

    // 2) Parallel scan of known System Data culprits
    let mut items: Vec<XrayCulprit> = KNOWN_PROBES
        .par_iter()
        .filter_map(|probe| {
            let full = expand_tilde(probe.rel_or_abs);
            if !full.exists() {
                return None;
            }
            let (size_bytes, file_count) = fast_dir_stats(&full);
            if size_bytes < min_size_bytes {
                return None;
            }
            Some(XrayCulprit {
                id: probe.id.to_string(),
                name: probe.name.to_string(),
                category: probe.category,
                path: full.to_string_lossy().into_owned(),
                size_bytes,
                file_count,
                explanation: probe.explanation.to_string(),
                action_hint: probe.action_hint.to_string(),
                can_trash: probe.can_trash,
            })
        })
        .collect();

    // Also probe current user's `/private/var/folders` via `TMPDIR` parent (`C/` + `T/`)
    if let Ok(tmpdir) = std::env::var("TMPDIR") {
        let tmp_p = PathBuf::from(&tmpdir);
        let is_var_folders = tmp_p
            .parent()
            .is_some_and(|p| p.starts_with("/var/folders") || p.starts_with("/private/var/folders"))
            || tmp_p.starts_with("/private/var/folders");
        if is_var_folders {
            let target = tmp_p.parent().unwrap_or(&tmp_p);
            let (sz, fc) = fast_dir_stats(target);
            if sz >= min_size_bytes {
                items.push(XrayCulprit {
                    id: "sys-var-folders".to_string(),
                    name: "系统临时目录 (/var/folders 缓存)".to_string(),
                    category: XrayCategory::BackupSystem,
                    path: target.to_string_lossy().into_owned(),
                    size_bytes: sz,
                    file_count: fc,
                    explanation: "macOS 按用户分配的底层临时缓存与编译临时文件（重启会自动清理大部分）"
                        .to_string(),
                    action_hint: "通常重启 Mac 即可安全回收，无需手动强删".to_string(),
                    can_trash: false,
                });
            }
        }
    }

    // 3) Auto-discover top unexpected heavy Containers & Group Containers (>= 300 MB)
    let container_threshold = min_size_bytes.max(300 * 1024 * 1024);
    let container_roots = [
        ("沙盒容器", home.join("Library/Containers")),
        ("共享容器", home.join("Library/Group Containers")),
    ];

    let mut candidate_dirs: Vec<(&'static str, String, PathBuf)> = Vec::new();
    for (label, root) in container_roots {
        if let Ok(entries) = std::fs::read_dir(&root) {
            for entry in entries.flatten() {
                let p = entry.path();
                let already_covered =
                    covered_paths.contains(&p) || covered_paths.iter().any(|c| c.starts_with(&p));
                if p.is_dir() && !already_covered {
                    let raw_name = entry.file_name().to_string_lossy().into_owned();
                    let name = resolve_container_display_name(&p, &raw_name);
                    candidate_dirs.push((label, name, p));
                }
            }
        }
    }

    let mut extra_containers: Vec<XrayCulprit> = candidate_dirs
        .par_iter()
        .filter_map(|(label, name, p)| {
            let (size_bytes, file_count) = fast_dir_stats(p);
            if size_bytes < container_threshold {
                return None;
            }
            Some(XrayCulprit {
                id: format!("container-{name}"),
                name: format!("{name}（{label}）"),
                category: XrayCategory::ContainerBloat,
                path: p.to_string_lossy().into_owned(),
                size_bytes,
                file_count,
                explanation: format!("该应用的{label}占用了较大隐藏空间，通常被 macOS 计入「系统数据」"),
                action_hint: "点击在 Finder 中查看内部大文件或缓存后再决定是否清理".to_string(),
                can_trash: false,
            })
        })
        .collect();

    extra_containers.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    extra_containers.truncate(8);
    items.extend(extra_containers);

    items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));

    let mut im_bytes = 0u64;
    let mut dev_vm_bytes = 0u64;
    let mut backup_system_bytes = 0u64;
    let mut container_bloat_bytes = 0u64;

    for it in &items {
        match it.category {
            XrayCategory::ImContainer => im_bytes = im_bytes.saturating_add(it.size_bytes),
            XrayCategory::DevVm => dev_vm_bytes = dev_vm_bytes.saturating_add(it.size_bytes),
            XrayCategory::BackupSystem => {
                backup_system_bytes = backup_system_bytes.saturating_add(it.size_bytes)
            }
            XrayCategory::ContainerBloat => {
                container_bloat_bytes = container_bloat_bytes.saturating_add(it.size_bytes)
            }
            XrayCategory::Snapshot => {}
        }
    }

    let total_decoded_bytes = im_bytes
        .saturating_add(dev_vm_bytes)
        .saturating_add(backup_system_bytes)
        .saturating_add(container_bloat_bytes);

    SystemDataXrayResult {
        snapshots,
        tm_snapshot_count,
        os_snapshot_count,
        items,
        total_decoded_bytes,
        im_bytes,
        dev_vm_bytes,
        backup_system_bytes,
        container_bloat_bytes,
        elapsed_ms: start.elapsed().as_millis() as u64,
    }
}

/// Safely ask macOS Time Machine to thin purgeable local APFS snapshots (up to 20 GB).
pub fn thin_local_snapshots() -> SnapshotActionResult {
    match Command::new("/usr/bin/tmutil")
        .args(["thinlocalsnapshots", "/", "20000000000", "4"])
        .output()
    {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            SnapshotActionResult {
                success: true,
                message: if stdout.is_empty() {
                    "已请求 macOS 瘦身本地时间机器快照".to_string()
                } else {
                    stdout
                },
            }
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            SnapshotActionResult {
                success: false,
                message: if stderr.is_empty() {
                    "tmutil 执行失败（可能需要管理员权限）".to_string()
                } else {
                    stderr
                },
            }
        }
        Err(e) => SnapshotActionResult {
            success: false,
            message: format!("无法执行 tmutil: {e}"),
        },
    }
}

/// Delete a specific Time Machine local snapshot by its date tag (e.g. `2026-12-09-120000`).
pub fn delete_tm_snapshot(date_tag: &str) -> SnapshotActionResult {
    let clean = date_tag.trim();
    if clean.is_empty()
        || !clean
            .chars()
            .all(|c| c.is_ascii_digit() || c == '-')
    {
        return SnapshotActionResult {
            success: false,
            message: "无效的时间机器快照日期标识".to_string(),
        };
    }

    match Command::new("/usr/bin/tmutil")
        .args(["deletelocalsnapshots", clean])
        .output()
    {
        Ok(out) if out.status.success() => SnapshotActionResult {
            success: true,
            message: format!("已删除本地快照 {clean}"),
        },
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            SnapshotActionResult {
                success: false,
                message: if stderr.is_empty() {
                    format!("删除快照 {clean} 失败")
                } else {
                    stderr
                },
            }
        }
        Err(e) => SnapshotActionResult {
            success: false,
            message: format!("无法执行 tmutil: {e}"),
        },
    }
}
