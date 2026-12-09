use crate::process::{KillResult, extract_app_bundle, kill_pids};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::process::Command;
use sysinfo::{Pid, System};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortEntry {
    pub port: u16,
    pub protocol: String,
    pub address: String,
    pub pid: u32,
    pub process_name: String,
    pub app_name: Option<String>,
    pub cmd: String,
    pub cwd: Option<String>,
    pub memory_bytes: u64,
    pub cpu_percent: f32,
    pub is_dev: bool,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboundConn {
    pub pid: u32,
    pub process_name: String,
    pub app_name: Option<String>,
    pub local_addr: String,
    pub remote_addr: String,
    pub remote_port: u16,
    pub memory_bytes: u64,
    pub is_local_loopback: bool,
}

const DEV_PORT_PROCESSES: &[&str] = &[
    "node",
    "bun",
    "deno",
    "python",
    "python3",
    "uvicorn",
    "gunicorn",
    "ruby",
    "rails",
    "go",
    "java",
    "php",
    "cargo",
    "vite",
    "next",
    "postgres",
    "redis-server",
    "mongod",
    "mysqld",
    "docker",
    "com.docker.backend",
    "orbstack",
    "nginx",
    "caddy",
    "ollama",
    "beam.smp",
    "hugo",
    "trunk",
    "tauri",
];

fn parse_address_and_port(name_field: &str) -> Option<(String, u16)> {
    // Strip trailing "(LISTEN)" or similar state markers if present.
    let cleaned = name_field.split_whitespace().next().unwrap_or(name_field);

    // Handle IPv6 like "[::1]:3000" or "[fe80::1]:8080"
    if let Some(rest) = cleaned.strip_prefix('[') {
        let (addr, port_part) = rest.split_once("]:")?;
        let port = port_part.parse::<u16>().ok()?;
        return Some((addr.to_string(), port));
    }

    // Handle IPv4 or wildcard like "*:3000" or "127.0.0.1:8080"
    let (addr, port_part) = cleaned.rsplit_once(':')?;
    let port = port_part.parse::<u16>().ok()?;
    Some((addr.to_string(), port))
}

fn is_likely_dev(port: u16, proc_name: &str, cmd: &str) -> bool {
    let lower_proc = proc_name.to_ascii_lowercase();
    let lower_cmd = cmd.to_ascii_lowercase();

    if DEV_PORT_PROCESSES
        .iter()
        .any(|d| lower_proc == *d || lower_proc.starts_with(&format!("{d}.")))
    {
        return true;
    }

    // Check command tokens (basename of binary or script flags) rather than naive substring match.
    for token in lower_cmd.split_whitespace().take(4) {
        let base = token.rsplit('/').next().unwrap_or(token);
        if DEV_PORT_PROCESSES.contains(&base) || base.contains("jupyter") || base.contains("webpack") {
            return true;
        }
    }

    matches!(
        port,
        3000..=3010
            | 4000..=4010
            | 4200
            | 4321
            | 5000..=5010
            | 5173..=5180
            | 5432
            | 6379
            | 8000..=8010
            | 8080..=8090
            | 8888
            | 9000..=9010
            | 11434
            | 27017
    )
}

fn infer_http_url(port: u16, address: &str, proc_name: &str) -> Option<String> {
    let lower = proc_name.to_ascii_lowercase();
    if matches!(
        port,
        22 | 53 | 3306 | 5432 | 6379 | 27017 | 5000 if lower.contains("controlce")
    ) || lower.contains("postgres")
        || lower.contains("redis")
        || lower.contains("mysql")
        || lower.contains("mongo")
        || lower.contains("ssh")
    {
        return None;
    }

    let host = match address {
        "*" | "0.0.0.0" | "::" | "::1" | "127.0.0.1" => "localhost",
        other => other,
    };
    let scheme = if port == 443 || port == 8443 {
        "https"
    } else {
        "http"
    };
    Some(format!("{scheme}://{host}:{port}"))
}

/// List all listening TCP sockets on macOS using `lsof -nP -iTCP -sTCP:LISTEN -F pcPn`.
pub fn list_listening_ports(sys: &System, filter: Option<&str>) -> Result<Vec<PortEntry>, String> {
    let output = Command::new("/usr/sbin/lsof")
        .args(["-nP", "-iTCP", "-sTCP:LISTEN", "-F", "pcPn"])
        .output()
        .map_err(|e| format!("Failed to execute lsof: {e}"))?;

    // Note: lsof returns exit code 1 when there are zero matching sockets.
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut entries = Vec::new();
    let mut seen: HashSet<(u32, u16, String)> = HashSet::new();

    let mut current_pid: Option<u32> = None;
    let mut current_cmd = String::new();
    let mut current_proto = "TCP".to_string();

    for line in stdout.lines() {
        let Some(tag) = line.chars().next() else {
            continue;
        };
        let value = &line[1..];
        match tag {
            'p' => {
                current_pid = value.parse::<u32>().ok();
                current_cmd.clear();
            }
            'c' => {
                current_cmd = value.to_string();
            }
            'P' => {
                current_proto = value.to_string();
            }
            'n' => {
                let Some(pid) = current_pid else {
                    continue;
                };
                let Some((address, port)) = parse_address_and_port(value) else {
                    continue;
                };
                if !seen.insert((pid, port, address.clone())) {
                    continue;
                }

                let sys_proc = sys.process(Pid::from_u32(pid));
                let (process_name, app_name, cmd, cwd, memory_bytes, cpu_percent) =
                    if let Some(p) = sys_proc {
                        let pname = p.name().to_string_lossy().to_string();
                        let app = p.exe().and_then(extract_app_bundle).map(|(a, _)| a);
                        let full_cmd = if p.cmd().is_empty() {
                            pname.clone()
                        } else {
                            p.cmd()
                                .iter()
                                .map(|a| a.to_string_lossy())
                                .collect::<Vec<_>>()
                                .join(" ")
                        };
                        let cwd = p.cwd().map(|d| d.to_string_lossy().to_string());
                        (pname, app, full_cmd, cwd, p.memory(), p.cpu_usage())
                    } else {
                        (
                            current_cmd.clone(),
                            None,
                            current_cmd.clone(),
                            None,
                            0,
                            0.0,
                        )
                    };

                let is_dev = is_likely_dev(port, &process_name, &cmd);
                let url = infer_http_url(port, &address, &process_name);

                entries.push(PortEntry {
                    port,
                    protocol: current_proto.clone(),
                    address,
                    pid,
                    process_name,
                    app_name,
                    cmd,
                    cwd,
                    memory_bytes,
                    cpu_percent,
                    is_dev,
                    url,
                });
            }
            _ => {}
        }
    }

    if let Some(q) = filter.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()) {
        entries.retain(|e| {
            e.port.to_string().contains(&q)
                || e.process_name.to_ascii_lowercase().contains(&q)
                || e.cmd.to_ascii_lowercase().contains(&q)
                || e.app_name
                    .as_ref()
                    .is_some_and(|a| a.to_ascii_lowercase().contains(&q))
                || e.cwd
                    .as_ref()
                    .is_some_and(|c| c.to_ascii_lowercase().contains(&q))
                || e.pid.to_string().contains(&q)
        });
    }

    // Sort dev ports first, then ascending port number.
    entries.sort_by(|a, b| {
        b.is_dev
            .cmp(&a.is_dev)
            .then_with(|| a.port.cmp(&b.port))
            .then_with(|| a.pid.cmp(&b.pid))
    });

    Ok(entries)
}

/// Kill all processes currently listening on `port` (refuses protected macOS system daemons).
pub fn kill_by_port(sys: &System, port: u16, force: bool) -> Result<Vec<KillResult>, String> {
    let entries = list_listening_ports(sys, None)?;
    let matching: Vec<PortEntry> = entries.into_iter().filter(|e| e.port == port).collect();
    if matching.is_empty() {
        return Err(format!("No listening process found on port {port}"));
    }

    for e in &matching {
        if crate::process::is_protected_from_freeze(&e.process_name) {
            return Err(format!(
                "端口 :{port} 由系统核心进程 `{}` (PID {}) 占用，已拒绝自动结束",
                e.process_name, e.pid
            ));
        }
    }

    let mut pids: Vec<u32> = matching.into_iter().map(|e| e.pid).collect();
    pids.sort_unstable();
    pids.dedup();

    Ok(kill_pids(&pids, force))
}

/// List active ESTABLISHED TCP outbound connections using `lsof -nP -iTCP -sTCP:ESTABLISHED -F pcPn`.
pub fn list_outbound_connections(
    sys: &System,
    filter: Option<&str>,
) -> Result<Vec<OutboundConn>, String> {
    let output = Command::new("/usr/sbin/lsof")
        .args(["-nP", "-iTCP", "-sTCP:ESTABLISHED", "-F", "pcPn"])
        .output()
        .map_err(|e| format!("Failed to execute lsof: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut conns = Vec::new();
    let mut seen: HashSet<(u32, String)> = HashSet::new();

    let mut current_pid: Option<u32> = None;
    let mut current_cmd = String::new();

    for line in stdout.lines() {
        let Some(tag) = line.chars().next() else { continue };
        let value = &line[1..];
        match tag {
            'p' => {
                current_pid = value.parse::<u32>().ok();
                current_cmd.clear();
            }
            'c' => {
                current_cmd = value.to_string();
            }
            'n' => {
                let Some(pid) = current_pid else { continue };
                let Some((local_part, remote_part)) = value.split_once("->") else {
                    continue;
                };
                if !seen.insert((pid, remote_part.to_string())) {
                    continue;
                }
                let Some((remote_host, remote_port)) = parse_address_and_port(remote_part) else {
                    continue;
                };
                let is_local_loopback = remote_host == "127.0.0.1"
                    || remote_host == "::1"
                    || remote_host == "localhost";

                let sys_proc = sys.process(Pid::from_u32(pid));
                let (process_name, app_name, memory_bytes) = if let Some(p) = sys_proc {
                    let pname = p.name().to_string_lossy().to_string();
                    let app = p.exe().and_then(extract_app_bundle).map(|(a, _)| a);
                    (pname, app, p.memory())
                } else {
                    (current_cmd.clone(), None, 0)
                };

                conns.push(OutboundConn {
                    pid,
                    process_name,
                    app_name,
                    local_addr: local_part.to_string(),
                    remote_addr: remote_host,
                    remote_port,
                    memory_bytes,
                    is_local_loopback,
                });
            }
            _ => {}
        }
    }

    if let Some(q) = filter.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()) {
        conns.retain(|c| {
            c.process_name.to_ascii_lowercase().contains(&q)
                || c.app_name
                    .as_ref()
                    .is_some_and(|a| a.to_ascii_lowercase().contains(&q))
                || c.remote_addr.to_ascii_lowercase().contains(&q)
                || c.remote_port.to_string().contains(&q)
                || c.pid.to_string().contains(&q)
        });
    }

    // External connections first, grouped by app/process name
    conns.sort_by(|a, b| {
        a.is_local_loopback
            .cmp(&b.is_local_loopback)
            .then_with(|| {
                let an = a.app_name.as_deref().unwrap_or(&a.process_name);
                let bn = b.app_name.as_deref().unwrap_or(&b.process_name);
                an.to_ascii_lowercase().cmp(&bn.to_ascii_lowercase())
            })
            .then_with(|| a.remote_addr.cmp(&b.remote_addr))
    });

    Ok(conns)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ipv4_ipv6_and_wildcard() {
        assert_eq!(parse_address_and_port("*:3000"), Some(("*".into(), 3000)));
        assert_eq!(
            parse_address_and_port("127.0.0.1:5173"),
            Some(("127.0.0.1".into(), 5173))
        );
        assert_eq!(
            parse_address_and_port("[::1]:8080"),
            Some(("::1".into(), 8080))
        );
    }
}
