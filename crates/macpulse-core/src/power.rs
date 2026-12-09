use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SleepGuardStatus {
    pub active: bool,
    pub pid: Option<u32>,
    pub elapsed_secs: Option<u64>,
    pub remaining_secs: Option<u64>,
    pub duration_secs: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SleepBlocker {
    pub pid: u32,
    pub process_name: String,
    pub assertion_type: String,
    pub reason: String,
    pub duration_text: String,
    pub duration_secs: u64,
    pub blocks_sleep: bool,
    pub is_system: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WakeEvent {
    pub timestamp: String,
    /// "dark_wake" | "wake" | "sleep"
    pub kind: String,
    pub reason_raw: String,
    pub reason_label: String,
    pub power_source: String,
    pub charge_percent: Option<u8>,
    pub duration_secs: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WakeCulprit {
    pub label: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SleepAuditReport {
    pub blockers: Vec<SleepBlocker>,
    pub active_sleep_blocker_count: usize,
    pub recent_events: Vec<WakeEvent>,
    pub dark_wake_count: usize,
    pub full_wake_count: usize,
    pub last_cycle_dark_wakes: Option<u32>,
    pub top_culprits: Vec<WakeCulprit>,
    pub elapsed_ms: u64,
}

/// Manages a macOS `caffeinate -di` child process to keep the display & system awake.
pub struct SleepGuard {
    child: Option<Child>,
    started_at: Option<Instant>,
    duration: Option<Duration>,
}

impl Default for SleepGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl SleepGuard {
    pub fn new() -> Self {
        Self {
            child: None,
            started_at: None,
            duration: None,
        }
    }

    /// Enable prevent-sleep mode, optionally for `duration_secs`.
    pub fn enable(&mut self, duration_secs: Option<u64>) -> Result<SleepGuardStatus, String> {
        self.disable();

        let mut cmd = Command::new("/usr/bin/caffeinate");
        cmd.arg("-di")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        if let Some(secs) = duration_secs {
            cmd.arg("-t").arg(secs.to_string());
        }

        let child = cmd
            .spawn()
            .map_err(|e| format!("Failed to start caffeinate: {e}"))?;

        self.child = Some(child);
        self.started_at = Some(Instant::now());
        self.duration = duration_secs.map(Duration::from_secs);

        Ok(self.status())
    }

    /// Disable prevent-sleep mode if active.
    pub fn disable(&mut self) -> SleepGuardStatus {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.started_at = None;
        self.duration = None;
        self.status()
    }

    /// Toggle prevent-sleep mode.
    pub fn toggle(&mut self, duration_secs: Option<u64>) -> Result<SleepGuardStatus, String> {
        if self.is_running() {
            Ok(self.disable())
        } else {
            self.enable(duration_secs)
        }
    }

    fn is_running(&mut self) -> bool {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(Some(_)) => {
                    self.child = None;
                    self.started_at = None;
                    self.duration = None;
                    false
                }
                Ok(None) => true,
                Err(_) => false,
            }
        } else {
            false
        }
    }

    pub fn status(&mut self) -> SleepGuardStatus {
        if !self.is_running() {
            return SleepGuardStatus {
                active: false,
                pid: None,
                elapsed_secs: None,
                remaining_secs: None,
                duration_secs: None,
            };
        }

        let pid = self.child.as_ref().map(|c| c.id());
        let elapsed = self.started_at.map(|t| t.elapsed().as_secs());
        let duration_secs = self.duration.map(|d| d.as_secs());
        let remaining_secs = match (duration_secs, elapsed) {
            (Some(d), Some(e)) => Some(d.saturating_sub(e)),
            _ => None,
        };

        SleepGuardStatus {
            active: true,
            pid,
            elapsed_secs: elapsed,
            remaining_secs,
            duration_secs,
        }
    }
}

impl Drop for SleepGuard {
    fn drop(&mut self) {
        self.disable();
    }
}

const SYSTEM_ASSERTION_PROCS: &[&str] = &[
    "powerd",
    "windowserver",
    "coreaudiod",
    "nsurlsessiond",
    "backupd",
    "mds",
    "mds_stores",
    "bluetoothd",
    "sharingd",
    "apsd",
    "softwareupdated",
    "cloudd",
    "dasd",
    "hidd",
];

fn parse_hms_to_secs(hms: &str) -> u64 {
    let parts: Vec<&str> = hms.split(':').collect();
    if parts.len() != 3 {
        return 0;
    }
    let h: u64 = parts[0].parse().unwrap_or(0);
    let m: u64 = parts[1].parse().unwrap_or(0);
    let s: u64 = parts[2].parse().unwrap_or(0);
    h.saturating_mul(3600)
        .saturating_add(m.saturating_mul(60))
        .saturating_add(s)
}

fn is_sleep_blocking_assertion(kind: &str) -> bool {
    matches!(
        kind,
        "PreventUserIdleSystemSleep"
            | "PreventUserIdleDisplaySleep"
            | "NoIdleSleepAssertion"
            | "NoDisplaySleepAssertion"
            | "PreventSystemSleep"
            | "ExternalMedia"
    )
}

/// Parse lines from `pmset -g assertions` into structured `SleepBlocker` entries.
pub fn parse_pmset_assertions(text: &str) -> Vec<SleepBlocker> {
    let mut out = Vec::new();
    let mut in_owned = false;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with("Listed by owning process:") {
            in_owned = true;
            continue;
        }
        if line.starts_with("Kernel Assertions:") || line.starts_with("Idle sleep preventers:") {
            in_owned = false;
            continue;
        }
        if !in_owned || !line.starts_with("pid ") {
            continue;
        }

        // Format:
        // pid 6230(Claude): [0x0018b8e000019f9f] 06:52:00 NoIdleSleepAssertion named: "Electron"
        let rest = &line[4..];
        let Some(open_paren) = rest.find('(') else {
            continue;
        };
        let Some(close_paren) = rest[open_paren..].find("):") else {
            continue;
        };
        let pid: u32 = match rest[..open_paren].trim().parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let process_name = rest[open_paren + 1..open_paren + close_paren].to_string();
        let after_header = rest[open_paren + close_paren + 2..].trim();

        // Skip `[0x...]` bracket
        let after_bracket = match after_header.find(']') {
            Some(idx) => after_header[idx + 1..].trim(),
            None => after_header,
        };

        let mut tokens = after_bracket.split_whitespace();
        let Some(duration_text) = tokens.next() else {
            continue;
        };
        let Some(assertion_type) = tokens.next() else {
            continue;
        };

        // Ignore transient `UserIsActive` and background download assertions unless blocking sleep
        if assertion_type == "UserIsActive" || assertion_type == "BackgroundTask" {
            continue;
        }

        let reason = if let Some(named_idx) = after_bracket.find("named:") {
            after_bracket[named_idx + 6..]
                .trim()
                .trim_matches('"')
                .to_string()
        } else {
            String::new()
        };

        let blocks_sleep = is_sleep_blocking_assertion(assertion_type);
        let is_system = SYSTEM_ASSERTION_PROCS
            .iter()
            .any(|p| process_name.eq_ignore_ascii_case(p));

        out.push(SleepBlocker {
            pid,
            process_name,
            assertion_type: assertion_type.to_string(),
            reason,
            duration_text: duration_text.to_string(),
            duration_secs: parse_hms_to_secs(duration_text),
            blocks_sleep,
            is_system,
        });
    }

    // Sort: user apps blocking sleep first, then by longest duration
    out.sort_by(|a, b| {
        b.blocks_sleep
            .cmp(&a.blocks_sleep)
            .then_with(|| a.is_system.cmp(&b.is_system))
            .then_with(|| b.duration_secs.cmp(&a.duration_secs))
    });
    out
}

fn translate_wake_reason(raw: &str, kind: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("wifibt") || lower.contains("outboxnotempty") || lower.contains("wlan") {
        return "Wi-Fi / 蓝牙网络唤醒".to_string();
    }
    if lower.contains("bluetooth") || lower.contains("bt") {
        return "蓝牙外设唤醒".to_string();
    }
    if lower.contains("rtc") || lower.contains("alarm") {
        return "定时计划 / 闹钟唤醒 (RTC)".to_string();
    }
    if lower.contains("tcpkeepalive") || lower.contains("network") {
        return "后台网络保活 (TCPKeepAlive)".to_string();
    }
    if lower.contains("maintenance") {
        return "macOS 后台维护任务 (Power Nap)".to_string();
    }
    if lower.contains("clamshell") {
        return "合上笔记本盖休眠".to_string();
    }
    if lower.contains("lidopen") || lower.contains("lid") {
        return "开盖唤醒".to_string();
    }
    if lower.contains("useractivity") || lower.contains("hid") || lower.contains("powerbutton") {
        return "用户键鼠 / 电源键操作".to_string();
    }
    if lower.contains("notification") {
        return "系统推送通知唤醒".to_string();
    }
    if lower.contains("idle sleep") {
        return "闲置自动休眠".to_string();
    }
    if lower.contains("software") || lower.contains("update") {
        return "系统更新检查".to_string();
    }
    if lower.contains("usb") || lower.contains("xhc") || lower.contains("thunderbolt") {
        return "USB / 雷电外设唤醒".to_string();
    }
    if kind == "sleep" {
        "进入休眠".to_string()
    } else if kind == "dark_wake" {
        "后台静默唤醒 (DarkWake)".to_string()
    } else {
        "正常唤醒".to_string()
    }
}

fn parse_charge_percent(text: &str) -> Option<u8> {
    let idx = text.find("Charge:")?;
    let rest = &text[idx + 7..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u8>().ok()
}

fn parse_duration_tail(text: &str) -> Option<u64> {
    let trimmed = text.trim();
    if let Some(before_secs) = trimmed.strip_suffix(" secs") {
        let tok = before_secs.split_whitespace().last()?;
        return tok.parse::<u64>().ok();
    }
    None
}

fn parse_wake_log_line(line: &str) -> Option<WakeEvent> {
    // Example:
    // 2026-12-09 09:43:46 +0800 DarkWake            	DarkWake from Deep Idle [CDNP] : due to smc.sysState.Wake(0x70070000) wifibt SMC.OutboxNotEmpty/ Using BATT (Charge:11%) 45 secs
    if line.len() < 28 || !line.as_bytes()[0].is_ascii_digit() {
        return None;
    }
    let timestamp = line.get(0..19)?.to_string();
    let after_tz = line.get(26..)?;
    let (domain_part, detail_part) = after_tz.split_once('\t')?;
    let domain = domain_part.trim();
    let kind = match domain {
        "DarkWake" => "dark_wake",
        "Wake" => "wake",
        "Sleep" => "sleep",
        _ => return None,
    };

    let detail = detail_part.trim();
    let power_source = if detail.contains("Using AC") {
        "AC".to_string()
    } else if detail.contains("Using BATT") || detail.contains("Using Batt") {
        "Battery".to_string()
    } else {
        "Unknown".to_string()
    };

    let charge_percent = parse_charge_percent(detail);
    let duration_secs = parse_duration_tail(detail);

    // Extract raw reason snippet
    let reason_raw = if let Some(idx) = detail.find("due to ") {
        let sub = &detail[idx + 7..];
        let cut = sub
            .find(" Using ")
            .or_else(|| sub.find(" (Charge:"))
            .unwrap_or(sub.len());
        sub[..cut].trim().trim_matches('\'').to_string()
    } else {
        detail.chars().take(80).collect()
    };

    let reason_label = translate_wake_reason(&reason_raw, kind);

    Some(WakeEvent {
        timestamp,
        kind: kind.to_string(),
        reason_raw,
        reason_label,
        power_source,
        charge_percent,
        duration_secs,
    })
}

/// Inspect active sleep-blocking assertions (`pmset -g assertions`) and recent
/// sleep / DarkWake / wake history (`pmset -g log`) in a single streaming pass.
pub fn audit_sleep(max_events: usize) -> SleepAuditReport {
    let start = Instant::now();
    let cap = max_events.clamp(10, 120);

    // 1) Active assertions
    let blockers = Command::new("/usr/bin/pmset")
        .args(["-g", "assertions"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| parse_pmset_assertions(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default();

    let active_sleep_blocker_count = blockers
        .iter()
        .filter(|b| b.blocks_sleep && !b.is_system)
        .count();

    // 2) Streaming parse of `pmset -g log` so large logs use negligible RAM
    let mut ring: VecDeque<WakeEvent> = VecDeque::with_capacity(cap + 1);
    let mut last_cycle_dark_wakes: Option<u32> = None;

    if let Ok(mut child) = Command::new("/usr/bin/pmset")
        .args(["-g", "log"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(stdout) = child.stdout.take() {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                if let Some(idx) = line.find("Dark Wake Count in this sleep cycle:") {
                    let tail = line[idx + 36..].trim();
                    if let Ok(n) = tail.parse::<u32>() {
                        last_cycle_dark_wakes = Some(n);
                    }
                    continue;
                }
                if let Some(ev) = parse_wake_log_line(&line) {
                    if ring.len() >= cap {
                        ring.pop_front();
                    }
                    ring.push_back(ev);
                }
            }
        }
        let _ = child.wait();
    }

    let mut recent_events: Vec<WakeEvent> = ring.into_iter().collect();
    recent_events.reverse(); // newest first

    let dark_wake_count = recent_events
        .iter()
        .filter(|e| e.kind == "dark_wake")
        .count();
    let full_wake_count = recent_events.iter().filter(|e| e.kind == "wake").count();

    let mut culprit_counts: HashMap<String, usize> = HashMap::new();
    for ev in &recent_events {
        if ev.kind == "dark_wake" || ev.kind == "wake" {
            *culprit_counts.entry(ev.reason_label.clone()).or_insert(0) += 1;
        }
    }
    let mut top_culprits: Vec<WakeCulprit> = culprit_counts
        .into_iter()
        .map(|(label, count)| WakeCulprit { label, count })
        .collect();
    top_culprits.sort_by(|a, b| b.count.cmp(&a.count));
    top_culprits.truncate(6);

    SleepAuditReport {
        blockers,
        active_sleep_blocker_count,
        recent_events,
        dark_wake_count,
        full_wake_count,
        last_cycle_dark_wakes,
        top_culprits,
        elapsed_ms: start.elapsed().as_millis() as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_pmset_assertions() {
        let sample = r#"2026-12-09 17:17:34 +0800
Listed by owning process:
   pid 6230(Claude): [0x0018b8e000019f9f] 06:52:00 NoIdleSleepAssertion named: "Electron"
   pid 350(powerd): [0x0018f8e10001810d] 02:18:55 PreventUserIdleSystemSleep named: "Powerd - Prevent sleep while display is on"
   pid 39421(Netdisk_iPad): [0x0014936b0001971b] 184:48:27 PreventUserIdleSystemSleep named: "cameracaptured"
Kernel Assertions: 0x100=MAGICWAKE
"#;
        let blockers = parse_pmset_assertions(sample);
        assert_eq!(blockers.len(), 3);
        // User app with longest duration comes first
        assert_eq!(blockers[0].pid, 39421);
        assert_eq!(blockers[0].process_name, "Netdisk_iPad");
        assert!(blockers[0].blocks_sleep);
        assert!(!blockers[0].is_system);
        assert_eq!(blockers[1].pid, 6230);
        assert!(blockers[2].is_system);
    }

    #[test]
    fn parses_darkwake_log_line() {
        let line = "2026-12-09 09:43:46 +0800 DarkWake            \tDarkWake from Deep Idle [CDNP] : due to smc.sysState.Wake(0x70070000) wifibt SMC.OutboxNotEmpty/ Using BATT (Charge:11%) 45 secs";
        let ev = parse_wake_log_line(line).expect("should parse DarkWake");
        assert_eq!(ev.kind, "dark_wake");
        assert_eq!(ev.power_source, "Battery");
        assert_eq!(ev.charge_percent, Some(11));
        assert_eq!(ev.duration_secs, Some(45));
        assert_eq!(ev.reason_label, "Wi-Fi / 蓝牙网络唤醒");
    }
}
