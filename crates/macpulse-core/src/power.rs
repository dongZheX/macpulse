use serde::{Deserialize, Serialize};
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
