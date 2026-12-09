//! Built-in Model Context Protocol (MCP) Server over stdio (`macpulse mcp`).
//!
//! Zero extra runtime dependencies — pure JSON-RPC 2.0 over newline-delimited stdin/stdout
//! so Claude Desktop, Cursor, Windsurf, and Antigravity can directly inspect Apple Silicon
//! vitals, listening dev ports, sleep blockers, System Data X-Ray, and AI/zombie builds.

use macpulse_core::{
    MacPulseEngine,
    process::{ProcessSort, is_protected_from_freeze},
};
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use std::time::Duration;

const PROTOCOL_VERSION: &str = "2024-11-05";

fn tool_definitions() -> Value {
    json!([
        {
            "name": "get_system_vitals",
            "description": "Get live Apple Silicon macOS system vitals: CPU total & P/E-core load, unified memory pressure & swap, APFS root disk usage, network throughput, and battery health/temperature.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "list_processes",
            "description": "List running macOS processes grouped by application bundle (collapsing helper processes), including frozen (SIGSTOP) status.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "sort": { "type": "string", "enum": ["cpu", "memory", "count", "name"], "default": "cpu" },
                    "filter": { "type": "string", "description": "Optional substring filter by app name, command, or PID" },
                    "limit": { "type": "integer", "default": 20, "minimum": 1, "maximum": 100 }
                }
            }
        },
        {
            "name": "freeze_or_thaw_process",
            "description": "Freeze (SIGSTOP) a heavy process to drop its CPU to 0% without losing memory/UI state, or thaw (SIGCONT) it back to normal execution.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "pid": { "type": "integer", "description": "Process ID to freeze or thaw" },
                    "action": { "type": "string", "enum": ["freeze", "thaw"] }
                },
                "required": ["pid", "action"]
            }
        },
        {
            "name": "list_listening_ports",
            "description": "List all listening TCP ports on macOS enriched with PID, process name, project working directory (cwd), and dev-port classification.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "filter": { "type": "string", "description": "Optional filter by port, process name, or cwd" },
                    "dev_only": { "type": "boolean", "default": false }
                }
            }
        },
        {
            "name": "kill_port",
            "description": "Terminate the process(es) listening on a specific TCP port (e.g. freeing port 3000).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "port": { "type": "integer", "minimum": 1, "maximum": 65535 },
                    "force": { "type": "boolean", "default": false, "description": "Use SIGKILL instead of SIGTERM" }
                },
                "required": ["port"]
            }
        },
        {
            "name": "audit_sleep",
            "description": "Detect which apps/processes are currently blocking macOS sleep (`pmset -g assertions`) and summarize recent DarkWake / Wake history (`pmset -g log`).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "max_events": { "type": "integer", "default": 40, "minimum": 10, "maximum": 100 }
                }
            }
        },
        {
            "name": "analyze_system_data",
            "description": "System Data X-Ray: decode macOS 'System Data' storage bloat into APFS snapshots, IM app containers (WeChat/QQ/Telegram/Slack), Docker/OrbStack/Xcode VMs, and system caches.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "min_mb": { "type": "integer", "default": 50, "minimum": 1 }
                }
            }
        },
        {
            "name": "scan_ai_and_zombie_builds",
            "description": "Scan developer workspaces for dormant/zombie build artifacts (node_modules, Rust target, .venv, Pods, .next) and local AI model weights (Ollama, HuggingFace, LM Studio, Whisper, MLX).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Optional directory to scan (defaults to common dev workspaces under ~)" },
                    "stale_days": { "type": "integer", "default": 14, "minimum": 1 },
                    "min_mb": { "type": "integer", "default": 20, "minimum": 1 }
                }
            }
        },
        {
            "name": "scan_cleanup_targets",
            "description": "Scan macOS caches and developer artifacts with 3-tier safety ratings (recommended/caution/review). Read-only dry-run report.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "min_mb": { "type": "integer", "default": 20, "minimum": 1 }
                }
            }
        },
        {
            "name": "list_startup_items",
            "description": "List macOS LaunchAgents and LaunchDaemons startup items, flagging orphaned agents whose binary no longer exists.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "orphans_only": { "type": "boolean", "default": false }
                }
            }
        }
    ])
}

fn call_tool(engine: &mut MacPulseEngine, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "get_system_vitals" => {
            let _ = engine.system_snapshot();
            std::thread::sleep(Duration::from_millis(150));
            let snap = engine.system_snapshot();
            let ports = engine.listening_ports(None).unwrap_or_default();
            let dev_ports = ports.iter().filter(|p| p.is_dev).count();
            Ok(json!({
                "system": snap,
                "listening_ports": ports.len(),
                "dev_ports": dev_ports
            }))
        }
        "list_processes" => {
            let sort = match args.get("sort").and_then(|v| v.as_str()) {
                Some("memory") => ProcessSort::Memory,
                Some("count") => ProcessSort::Count,
                Some("name") => ProcessSort::Name,
                _ => ProcessSort::Cpu,
            };
            let filter = args.get("filter").and_then(|v| v.as_str());
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(20)
                .clamp(1, 100) as usize;
            let _ = engine.process_snapshot(sort, filter);
            std::thread::sleep(Duration::from_millis(200));
            let mut snap = engine.process_snapshot(sort, filter);
            snap.groups.truncate(limit);
            Ok(serde_json::to_value(snap).unwrap_or_default())
        }
        "freeze_or_thaw_process" => {
            let pid = args
                .get("pid")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| "Missing required integer parameter `pid`".to_string())?
                as u32;
            let action = args
                .get("action")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing required parameter `action` (freeze|thaw)".to_string())?;
            let freeze = match action {
                "freeze" => true,
                "thaw" => false,
                other => return Err(format!("Invalid action `{other}`; expected `freeze` or `thaw`")),
            };

            if freeze {
                let snap = engine.process_snapshot(ProcessSort::Cpu, None);
                for g in &snap.groups {
                    if g.pids.contains(&pid) && is_protected_from_freeze(&g.name) {
                        return Err(format!(
                            "Refusing to freeze critical macOS process `{}` (PID {pid})",
                            g.name
                        ));
                    }
                }
            }

            let res = if freeze {
                engine.freeze_pid(pid)
            } else {
                engine.thaw_pid(pid)
            };
            Ok(serde_json::to_value(res).unwrap_or_default())
        }
        "list_listening_ports" => {
            let filter = args.get("filter").and_then(|v| v.as_str());
            let dev_only = args
                .get("dev_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let mut ports = engine.listening_ports(filter)?;
            if dev_only {
                ports.retain(|p| p.is_dev);
            }
            Ok(serde_json::to_value(ports).unwrap_or_default())
        }
        "kill_port" => {
            let port = args
                .get("port")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| "Missing required integer parameter `port`".to_string())?;
            if port == 0 || port > 65535 {
                return Err("Port must be between 1 and 65535".to_string());
            }
            let force = args.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
            let res = engine.kill_port(port as u16, force)?;
            Ok(serde_json::to_value(res).unwrap_or_default())
        }
        "audit_sleep" => {
            let max_events = args
                .get("max_events")
                .and_then(|v| v.as_u64())
                .unwrap_or(40) as usize;
            let report = engine.audit_sleep(max_events);
            Ok(serde_json::to_value(report).unwrap_or_default())
        }
        "analyze_system_data" => {
            let min_mb = args.get("min_mb").and_then(|v| v.as_u64()).unwrap_or(50);
            let res = engine.scan_system_data_xray(min_mb * 1024 * 1024);
            Ok(serde_json::to_value(res).unwrap_or_default())
        }
        "scan_ai_and_zombie_builds" => {
            let path = args.get("path").and_then(|v| v.as_str());
            let stale_days = args.get("stale_days").and_then(|v| v.as_u64()).unwrap_or(14);
            let min_mb = args.get("min_mb").and_then(|v| v.as_u64()).unwrap_or(20);
            let res = engine.scan_dev_ai_radar(path, stale_days, min_mb * 1024 * 1024);
            Ok(serde_json::to_value(res).unwrap_or_default())
        }
        "scan_cleanup_targets" => {
            let min_mb = args.get("min_mb").and_then(|v| v.as_u64()).unwrap_or(20);
            let res = engine.scan_cleanable(min_mb * 1024 * 1024);
            Ok(serde_json::to_value(res).unwrap_or_default())
        }
        "list_startup_items" => {
            let orphans_only = args
                .get("orphans_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let mut res = engine.list_startup_items();
            if orphans_only {
                res.items.retain(|i| i.is_orphan);
            }
            Ok(serde_json::to_value(res).unwrap_or_default())
        }
        other => Err(format!("Unknown MCP tool: {other}")),
    }
}

/// Run the stdio JSON-RPC 2.0 MCP server loop until EOF.
pub fn run_mcp_server(engine: &mut MacPulseEngine) -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line in stdin.lock().lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                });
                writeln!(out, "{err_resp}")?;
                out.flush()?;
                continue;
            }
        };

        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");

        // JSON-RPC notifications have no `id` and expect no response.
        if id.is_none() {
            continue;
        }
        let id = id.unwrap();

        let response = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {
                        "tools": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "macpulse",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            }),
            "ping" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {}
            }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "tools": tool_definitions()
                }
            }),
            "tools/call" => {
                let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
                let tool_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));

                match call_tool(engine, tool_name, &args) {
                    Ok(payload) => {
                        let text = serde_json::to_string_pretty(&payload).unwrap_or_default();
                        json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "content": [{ "type": "text", "text": text }],
                                "isError": false
                            }
                        })
                    }
                    Err(err_msg) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": err_msg }],
                            "isError": true
                        }
                    }),
                }
            }
            other => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32601,
                    "message": format!("Method not found: {other}")
                }
            }),
        };

        if let Err(e) = writeln!(out, "{response}").and_then(|_| out.flush()) {
            if e.kind() == io::ErrorKind::BrokenPipe {
                return Ok(());
            }
            return Err(e);
        }
    }

    Ok(())
}
