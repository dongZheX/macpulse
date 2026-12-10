mod mcp;
mod top;

use clap::{Parser, Subcommand, ValueEnum};
use colored::Colorize;
use macpulse_core::{
    MacPulseEngine,
    disk::CleanCategory,
    format::{format_bytes, format_speed, format_uptime},
    process::{ProcessCategory, ProcessSort},
    system::MemoryPressure,
};
use std::process::ExitCode;
use std::time::Duration;

#[derive(Parser)]
#[command(
    name = "macpulse",
    version,
    about = "Ultra-fast Rust system monitor, app-grouped task manager & developer port console for macOS"
)]
struct Cli {
    /// Output machine-readable JSON (great for scripts, Raycast, and AI agents)
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Clone, Copy, ValueEnum)]
enum SortArg {
    Cpu,
    Mem,
    Name,
    Count,
}

impl From<SortArg> for ProcessSort {
    fn from(value: SortArg) -> Self {
        match value {
            SortArg::Cpu => ProcessSort::Cpu,
            SortArg::Mem => ProcessSort::Memory,
            SortArg::Name => ProcessSort::Name,
            SortArg::Count => ProcessSort::Count,
        }
    }
}

#[derive(Subcommand)]
enum Commands {
    /// Show concise system vitals (CPU, memory pressure, network, disk, battery)
    Status,

    /// List running processes grouped by macOS Application (no more 50 Chrome Helpers)
    Ps {
        /// Sort order
        #[arg(short, long, value_enum, default_value_t = SortArg::Cpu)]
        sort: SortArg,

        /// Maximum number of groups/processes to show
        #[arg(short = 'n', long, default_value_t = 20)]
        top: usize,

        /// Filter by app name, process name, command, or PID
        #[arg(short, long)]
        filter: Option<String>,

        /// Show child processes under each application group
        #[arg(short, long)]
        expand: bool,
    },

    /// List all listening TCP ports with PID, process, and project directory
    Ports {
        /// Filter by port number, process name, command, or working directory
        #[arg(short, long)]
        filter: Option<String>,

        /// Show only developer-related listening ports
        #[arg(short, long)]
        dev: bool,
    },

    /// Terminate a process by PID or listening port (e.g. `macpulse kill -p 3000`)
    Kill {
        /// Process ID to terminate
        pid: Option<u32>,

        /// Kill process(es) listening on this TCP port
        #[arg(short, long)]
        port: Option<u16>,

        /// Send SIGKILL (-9) instead of graceful SIGTERM
        #[arg(short, long)]
        force: bool,
    },

    /// Interactive live terminal dashboard (Apps + Ports + Kill shortcuts)
    Top {
        /// Refresh interval in milliseconds
        #[arg(short, long, default_value_t = 1000)]
        interval: u64,
    },

    /// Prevent Mac display and system from sleeping (wraps macOS caffeinate)
    Awake {
        /// Optional duration in minutes (runs until Ctrl+C if omitted)
        #[arg(short, long)]
        minutes: Option<u64>,
    },

    /// Fast parallel APFS disk usage analyzer (e.g. `macpulse disk ~`)
    Disk {
        /// Directory to scan (defaults to ~)
        #[arg(default_value = "~")]
        path: String,

        /// Maximum tree depth to retain
        #[arg(short, long, default_value_t = 2)]
        depth: usize,

        /// Maximum items to display
        #[arg(short = 'n', long, default_value_t = 20)]
        top: usize,
    },

    /// Scan and safely trash developer build artifacts & macOS caches (dry-run by default)
    Clean {
        /// Minimum size in MB to report
        #[arg(long, default_value_t = 20)]
        min_mb: u64,

        /// Filter category: all, artifacts, pkg, xcode, app
        #[arg(short, long, default_value = "all")]
        category: String,

        /// Actually move matched SAFE items to macOS Trash (omit for dry-run preview)
        #[arg(long)]
        apply: bool,
    },

    /// Find largest individual files (e.g. `macpulse large ~ --min-mb 100`)
    Large {
        /// Directory to scan (defaults to ~)
        #[arg(default_value = "~")]
        path: String,

        /// Minimum file size in MB
        #[arg(long, default_value_t = 100)]
        min_mb: u64,

        /// Only show files untouched for at least N days
        #[arg(long)]
        older_days: Option<u64>,

        /// Include ~/Library when scanning ~
        #[arg(long)]
        include_library: bool,

        /// Maximum number of files to display
        #[arg(short = 'n', long, default_value_t = 25)]
        top: usize,
    },

    /// Find fragmented directories cluttered with huge numbers of tiny files
    Tiny {
        /// Directory to scan (defaults to ~)
        #[arg(default_value = "~")]
        path: String,

        /// Minimum count of tiny files in a hotspot directory
        #[arg(long, default_value_t = 300)]
        min_files: u64,

        /// Maximum file size in KB considered "tiny"
        #[arg(long, default_value_t = 64)]
        max_kb: u64,

        /// Include ~/Library when scanning ~
        #[arg(long)]
        include_library: bool,

        /// Maximum number of directories to display
        #[arg(short = 'n', long, default_value_t = 25)]
        top: usize,
    },

    /// Analyze disk usage grouped by file type (installers, archives, media, models, logs...)
    Types {
        /// Directory to scan (defaults to ~)
        #[arg(default_value = "~")]
        path: String,

        /// Include ~/Library when scanning ~
        #[arg(long)]
        include_library: bool,
    },

    /// List installed macOS apps sorted by size with bundle ID and version
    Apps {
        /// Filter apps by name or bundle ID
        #[arg(short, long)]
        filter: Option<String>,
    },

    /// Inspect and thoroughly uninstall an app + all its ~/Library leftovers (dry-run by default)
    Uninstall {
        /// App name or path (e.g. "Zotero" or "/Applications/Zotero.app")
        app: String,

        /// Actually move the app and all detected leftovers to macOS Trash
        #[arg(long)]
        apply: bool,
    },

    /// Find orphaned ~/Library leftovers belonging to apps you already uninstalled (Pearcleaner style)
    Orphans {
        /// Minimum size in MB to report
        #[arg(long, default_value_t = 5)]
        min_mb: u64,
    },

    /// Keep Mac awake even with the lid closed (`pmset -a disablesleep 1|0`)
    Lid {
        /// Action: status (default), on, or off
        #[arg(default_value = "status")]
        action: String,
    },

    /// List macOS LaunchAgents & LaunchDaemons startup items (highlights dead orphans)
    Startup {
        /// Show only orphaned startup items whose binary no longer exists
        #[arg(long)]
        orphans: bool,
    },

    /// 3-stage ultra-fast duplicate file finder (size -> head/tail hash -> full hash)
    Dupes {
        /// Directory to scan (defaults to ~)
        #[arg(default_value = "~")]
        path: String,

        /// Minimum file size in MB
        #[arg(long, default_value_t = 5)]
        min_mb: u64,

        /// Include ~/Library when scanning ~
        #[arg(long)]
        include_library: bool,
    },

    /// Show active outbound TCP connections per application (lightweight Little Snitch view)
    Outbound {
        /// Filter by app name, remote IP, or port
        #[arg(short, long)]
        filter: Option<String>,
    },

    /// Freeze (SIGSTOP) a heavy app or PID to drop its CPU to 0% without losing open state
    Freeze {
        /// App/process name or numeric PID (e.g. `macpulse freeze Chrome` or `macpulse freeze 12345`)
        target: String,
    },

    /// Thaw / resume (SIGCONT) a previously frozen app or PID
    Thaw {
        /// App/process name or numeric PID
        target: String,
    },

    /// Sleep & Battery Detective: show processes currently blocking sleep + recent DarkWake history
    SleepAudit {
        /// Maximum recent Sleep/Wake/DarkWake events to parse
        #[arg(short = 'n', long, default_value_t = 40)]
        events: usize,
    },

    /// System Data X-Ray: decode macOS 'System Data' bloat (APFS snapshots, IM containers, VMs, caches)
    Xray {
        /// Minimum culprit size in MB
        #[arg(long, default_value_t = 50)]
        min_mb: u64,

        /// Ask macOS Time Machine to safely thin purgeable local APFS snapshots
        #[arg(long)]
        thin_snapshots: bool,
    },

    /// AI Model & Zombie Build Radar: find dormant project builds (node_modules/target/.venv) & local LLMs
    Radar {
        /// Optional workspace path to scan (defaults to common dev directories under ~)
        path: Option<String>,

        /// Days untouched to classify a project build directory as a zombie
        #[arg(long, default_value_t = 14)]
        stale_days: u64,

        /// Minimum size in MB to report
        #[arg(long, default_value_t = 20)]
        min_mb: u64,
    },

    /// Run built-in Model Context Protocol (MCP) server over stdio for Claude/Cursor/Antigravity
    Mcp,

    /// Launch the MacPulse native desktop & menu bar app
    Gui,
}

fn bar(percent: f32, width: usize) -> String {
    let clamped = percent.clamp(0.0, 100.0);
    let filled = ((clamped / 100.0) * width as f32).round() as usize;
    let empty = width.saturating_sub(filled);
    let fill_str = "█".repeat(filled);
    let empty_str = "░".repeat(empty);
    let colored_fill = if clamped >= 85.0 {
        fill_str.red()
    } else if clamped >= 65.0 {
        fill_str.yellow()
    } else {
        fill_str.cyan()
    };
    format!("{colored_fill}{}", empty_str.bright_black())
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else if max_chars <= 1 {
        "…".to_string()
    } else {
        let mut out: String = s.chars().take(max_chars - 1).collect();
        out.push('…');
        out
    }
}

fn print_status(engine: &mut MacPulseEngine, as_json: bool) -> ExitCode {
    // Take two samples ~180ms apart so CPU & network speed are accurate.
    let _ = engine.system_snapshot();
    std::thread::sleep(Duration::from_millis(180));
    let snap = engine.system_snapshot();
    let ports = engine.listening_ports(None).unwrap_or_default();
    let dev_ports = ports.iter().filter(|p| p.is_dev).count();

    if as_json {
        let payload = serde_json::json!({
            "system": snap,
            "listening_ports": ports.len(),
            "dev_ports": dev_ports,
        });
        println!("{}", serde_json::to_string_pretty(&payload).unwrap());
        return ExitCode::SUCCESS;
    }

    let core_info = match (snap.host.perf_cores, snap.host.eff_cores) {
        (Some(p), Some(e)) => format!("{} cores ({p}P + {e}E)", snap.host.logical_cores),
        _ => format!("{} cores", snap.host.logical_cores),
    };

    println!(
        "{}  {}  {}  {}",
        "● MacPulse".cyan().bold(),
        snap.host.chip_name.white().bold(),
        format!("macOS {}", snap.host.os_version).bright_black(),
        format!("up {}", format_uptime(snap.uptime_secs)).bright_black()
    );
    println!("{}", "─".repeat(72).bright_black());

    println!(
        " {:<6} {} {:>5.1}%   {}   load {:.2} {:.2} {:.2}",
        "CPU".bold(),
        bar(snap.cpu.total_usage, 22),
        snap.cpu.total_usage,
        core_info.bright_black(),
        snap.cpu.load_avg_1m,
        snap.cpu.load_avg_5m,
        snap.cpu.load_avg_15m
    );

    let pressure_badge = match snap.memory.pressure {
        MemoryPressure::Nominal => "Nominal".green(),
        MemoryPressure::Warn => "Warn".yellow(),
        MemoryPressure::Critical => "Critical".red().bold(),
    };
    println!(
        " {:<6} {} {:>5.1}%   {}/{}  [{}]  swap {}",
        "MEM".bold(),
        bar(snap.memory.used_percent, 22),
        snap.memory.used_percent,
        format_bytes(snap.memory.used_bytes),
        format_bytes(snap.memory.total_bytes),
        pressure_badge,
        format_bytes(snap.memory.swap_used_bytes).bright_black()
    );

    println!(
        " {:<6} {} {:>5.1}%   {}/{}  ({} free)",
        "DISK".bold(),
        bar(snap.disk.used_percent, 22),
        snap.disk.used_percent,
        format_bytes(snap.disk.used_bytes),
        format_bytes(snap.disk.total_bytes),
        format_bytes(snap.disk.available_bytes).green()
    );

    let iface = snap.network.active_interface.as_deref().unwrap_or("net");
    println!(
        " {:<6} ↓ {:<11}  ↑ {:<11}   ({})",
        "NET".bold(),
        format_speed(snap.network.rx_bytes_per_sec).cyan(),
        format_speed(snap.network.tx_bytes_per_sec).magenta(),
        iface.bright_black()
    );

    if snap.battery.present
        && let Some(pct) = snap.battery.percent
    {
        let state = if snap.battery.charging {
            "Charging".green()
        } else if snap.battery.plugged_in {
            "AC Power".cyan()
        } else {
            "Battery".yellow()
        };
        let rem = snap
            .battery
            .remaining
            .as_deref()
            .map(|r| format!(" ({r} left)"))
            .unwrap_or_default();
        println!(" {:<6} {}%  {}{}", "BATT".bold(), pct, state, rem.bright_black());
    }

    println!(
        " {:<6} {} listening ({} dev)",
        "PORTS".bold(),
        ports.len().to_string().white().bold(),
        dev_ports.to_string().green()
    );

    ExitCode::SUCCESS
}

fn print_ps(
    engine: &mut MacPulseEngine,
    sort: ProcessSort,
    limit: usize,
    filter: Option<String>,
    expand: bool,
    as_json: bool,
) -> ExitCode {
    let _ = engine.process_snapshot(sort, filter.as_deref());
    std::thread::sleep(Duration::from_millis(320));
    let mut snap = engine.process_snapshot(sort, filter.as_deref());
    snap.groups.truncate(limit);

    if as_json {
        println!("{}", serde_json::to_string_pretty(&snap).unwrap());
        return ExitCode::SUCCESS;
    }

    println!(
        "{}  ({} processes grouped into {} apps)",
        "● MacPulse Processes".cyan().bold(),
        snap.total_processes,
        snap.total_groups
    );
    println!(
        "{:<30} {:<5} {:>5} {:>8} {:>10}  {}",
        "APPLICATION".bright_black(),
        "TYPE".bright_black(),
        "PROCS".bright_black(),
        "CPU%".bright_black(),
        "MEMORY".bright_black(),
        "MAIN PID".bright_black()
    );
    println!("{}", "─".repeat(74).bright_black());

    for g in &snap.groups {
        let cat = match g.category {
            ProcessCategory::App => "app".cyan(),
            ProcessCategory::Dev => "dev".green(),
            ProcessCategory::System => "sys".bright_black(),
        };
        let cpu_str = format!("{:>7.1}%", g.cpu_percent);
        let cpu_colored = if g.cpu_percent >= 50.0 {
            cpu_str.red().bold()
        } else if g.cpu_percent >= 15.0 {
            cpu_str.yellow()
        } else {
            cpu_str.normal()
        };

        println!(
            "{:<30} {:<5} {:>5} {} {:>10}  {}",
            truncate(&g.name, 30).bold(),
            cat,
            g.process_count,
            cpu_colored,
            format_bytes(g.memory_bytes),
            g.main_pid.to_string().bright_black()
        );

        if expand && g.processes.len() > 1 {
            for p in g.processes.iter().take(5) {
                println!(
                    "  └─ {:<25} {:>5} {:>7.1}% {:>10}  {}",
                    truncate(&p.name, 25).bright_black(),
                    "",
                    p.cpu_percent,
                    format_bytes(p.memory_bytes).bright_black(),
                    p.pid.to_string().bright_black()
                );
            }
            if g.processes.len() > 5 {
                println!(
                    "     {}",
                    format!("… and {} more child processes", g.processes.len() - 5).bright_black()
                );
            }
        }
    }

    ExitCode::SUCCESS
}

fn print_ports(
    engine: &mut MacPulseEngine,
    filter: Option<String>,
    dev_only: bool,
    as_json: bool,
) -> ExitCode {
    let mut ports = match engine.listening_ports(filter.as_deref()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{} {e}", "error:".red().bold());
            return ExitCode::FAILURE;
        }
    };

    if dev_only {
        ports.retain(|p| p.is_dev);
    }

    if as_json {
        println!("{}", serde_json::to_string_pretty(&ports).unwrap());
        return ExitCode::SUCCESS;
    }

    println!(
        "{}  ({} listening TCP sockets)",
        "● MacPulse Ports".cyan().bold(),
        ports.len()
    );
    if ports.is_empty() {
        println!("  {}", "No matching listening ports found.".bright_black());
        return ExitCode::SUCCESS;
    }

    println!(
        "{:<8} {:<5} {:<11} {:<8} {:<20} {:<9} {}",
        "PORT".bright_black(),
        "TAG".bright_black(),
        "BIND".bright_black(),
        "PID".bright_black(),
        "PROCESS".bright_black(),
        "MEMORY".bright_black(),
        "WORKING DIR / CMD".bright_black()
    );
    println!("{}", "─".repeat(94).bright_black());

    for p in &ports {
        let tag = if p.is_dev {
            "DEV".green().bold()
        } else {
            "SYS".bright_black()
        };
        let proc_label = p.app_name.as_deref().unwrap_or(&p.process_name);
        let detail = p.cwd.as_deref().unwrap_or(&p.cmd);
        println!(
            "{:<8} {:<5} {:<11} {:<8} {:<20} {:<9} {}",
            format!(":{}", p.port).cyan().bold(),
            tag,
            truncate(&p.address, 11).bright_black(),
            p.pid,
            truncate(proc_label, 20),
            format_bytes(p.memory_bytes),
            truncate(detail, 40).bright_black()
        );
    }

    ExitCode::SUCCESS
}

fn handle_kill(
    engine: &mut MacPulseEngine,
    pid: Option<u32>,
    port: Option<u16>,
    force: bool,
    as_json: bool,
) -> ExitCode {
    let results = match (pid, port) {
        (Some(p), None) => vec![engine.kill_pid(p, force)],
        (None, Some(pt)) => match engine.kill_port(pt, force) {
            Ok(r) => r,
            Err(e) => {
                if as_json {
                    println!("{}", serde_json::json!({ "error": e }));
                } else {
                    eprintln!("{} {e}", "error:".red().bold());
                }
                return ExitCode::FAILURE;
            }
        },
        _ => {
            eprintln!(
                "{} specify either a <PID> or --port <PORT>",
                "error:".red().bold()
            );
            return ExitCode::FAILURE;
        }
    };

    if as_json {
        println!("{}", serde_json::to_string_pretty(&results).unwrap());
    } else {
        let sig = if force { "SIGKILL" } else { "SIGTERM" };
        for r in &results {
            if r.success {
                println!("{} Sent {sig} to PID {}", "✓".green().bold(), r.pid);
            } else {
                eprintln!(
                    "{} Failed to signal PID {}: {}",
                    "✗".red().bold(),
                    r.pid,
                    r.error.as_deref().unwrap_or("unknown error")
                );
            }
        }
    }

    if results.iter().all(|r| r.success) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn handle_awake(minutes: Option<u64>) -> ExitCode {
    let mut engine = MacPulseEngine::new();
    let duration_secs = minutes.map(|m| m.saturating_mul(60));
    match engine.set_sleep_guard(true, duration_secs) {
        Ok(st) => {
            match minutes {
                Some(m) => println!(
                    "{} Sleep Guard active for {} min (caffeinate PID {}). Press Ctrl+C to stop.",
                    "●".green().bold(),
                    m,
                    st.pid.unwrap_or(0)
                ),
                None => println!(
                    "{} Sleep Guard active indefinitely (caffeinate PID {}). Press Ctrl+C to stop.",
                    "●".green().bold(),
                    st.pid.unwrap_or(0)
                ),
            }
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let cur = engine.sleep_guard_status();
                if !cur.active {
                    println!("{} Sleep Guard timer finished.", "✓".green().bold());
                    break;
                }
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{} {e}", "error:".red().bold());
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let mut engine = MacPulseEngine::new();

    match cli.command {
        None | Some(Commands::Status) => print_status(&mut engine, cli.json),
        Some(Commands::Ps {
            sort,
            top,
            filter,
            expand,
        }) => print_ps(&mut engine, sort.into(), top, filter, expand, cli.json),
        Some(Commands::Ports { filter, dev }) => print_ports(&mut engine, filter, dev, cli.json),
        Some(Commands::Kill { pid, port, force }) => {
            handle_kill(&mut engine, pid, port, force, cli.json)
        }
        Some(Commands::Top { interval }) => match top::run_top(interval) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{} {e}", "error:".red().bold());
                ExitCode::FAILURE
            }
        },
        Some(Commands::Awake { minutes }) => handle_awake(minutes),
        Some(Commands::Disk { path, depth, top }) => {
            handle_disk(&engine, &path, depth, top, cli.json)
        }
        Some(Commands::Clean {
            min_mb,
            category,
            apply,
        }) => handle_clean(&engine, min_mb, &category, apply, cli.json),
        Some(Commands::Large {
            path,
            min_mb,
            older_days,
            include_library,
            top,
        }) => handle_large(
            &engine,
            &path,
            min_mb,
            older_days,
            include_library,
            top,
            cli.json,
        ),
        Some(Commands::Tiny {
            path,
            min_files,
            max_kb,
            include_library,
            top,
        }) => handle_tiny(
            &engine,
            &path,
            min_files,
            max_kb,
            include_library,
            top,
            cli.json,
        ),
        Some(Commands::Types {
            path,
            include_library,
        }) => handle_types(&engine, &path, include_library, cli.json),
        Some(Commands::Apps { filter }) => handle_apps(&engine, filter, cli.json),
        Some(Commands::Uninstall { app, apply }) => {
            handle_uninstall(&engine, &app, apply, cli.json)
        }
        Some(Commands::Orphans { min_mb }) => handle_orphans(&engine, min_mb, cli.json),
        Some(Commands::Lid { action }) => handle_lid(&action, cli.json),
        Some(Commands::Startup { orphans }) => handle_startup(&engine, orphans, cli.json),
        Some(Commands::Dupes {
            path,
            min_mb,
            include_library,
        }) => handle_dupes(&engine, &path, min_mb, include_library, cli.json),
        Some(Commands::Outbound { filter }) => handle_outbound(&mut engine, filter, cli.json),
        Some(Commands::Freeze { target }) => handle_freeze_thaw(&mut engine, &target, true, cli.json),
        Some(Commands::Thaw { target }) => handle_freeze_thaw(&mut engine, &target, false, cli.json),
        Some(Commands::SleepAudit { events }) => handle_sleep_audit(&engine, events, cli.json),
        Some(Commands::Xray {
            min_mb,
            thin_snapshots,
        }) => handle_xray(&engine, min_mb, thin_snapshots, cli.json),
        Some(Commands::Radar {
            path,
            stale_days,
            min_mb,
        }) => handle_radar(&engine, path.as_deref(), stale_days, min_mb, cli.json),
        Some(Commands::Mcp) => match mcp::run_mcp_server(&mut engine) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("MCP server error: {e}");
                ExitCode::FAILURE
            }
        },
        Some(Commands::Gui) => handle_gui(),
    }
}

fn handle_startup(engine: &MacPulseEngine, orphans_only: bool, as_json: bool) -> ExitCode {
    let mut res = engine.list_startup_items();
    if orphans_only {
        res.items.retain(|i| i.is_orphan);
    }
    if as_json {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
        return ExitCode::SUCCESS;
    }

    println!(
        "{}  ({} items, {} running, {} orphans in {:.2}s)",
        "● MacPulse Startup Items".cyan().bold(),
        res.items.len(),
        res.running_count.to_string().green(),
        res.orphan_count.to_string().yellow(),
        res.elapsed_ms as f64 / 1000.0
    );
    println!(
        "{:<10} {:<10} {:<30} {}",
        "STATUS".bright_black(),
        "SCOPE".bright_black(),
        "LABEL".bright_black(),
        "PROGRAM".bright_black()
    );
    println!("{}", "─".repeat(94).bright_black());

    for item in res.items.iter().take(40) {
        let status = if item.is_orphan {
            "ORPHAN".red().bold()
        } else if item.pid.is_some() {
            "RUNNING".green()
        } else if item.disabled {
            "DISABLED".bright_black()
        } else if item.loaded {
            "LOADED".cyan()
        } else {
            "IDLE".bright_black()
        };
        let scope = match item.scope {
            macpulse_core::startup::StartupScope::LoginItem => "login-app",
            macpulse_core::startup::StartupScope::UserAgent => "user",
            macpulse_core::startup::StartupScope::SystemAgent => "sys-agent",
            macpulse_core::startup::StartupScope::SystemDaemon => "daemon",
        };
        println!(
            "{:<10} {:<10} {:<30} {}",
            status,
            scope.bright_black(),
            truncate(&item.name, 30),
            truncate(item.program.as_deref().unwrap_or(&item.plist_path), 40).bright_black()
        );
    }
    ExitCode::SUCCESS
}

fn handle_dupes(
    engine: &MacPulseEngine,
    path: &str,
    min_mb: u64,
    include_library: bool,
    as_json: bool,
) -> ExitCode {
    let res = match engine.find_duplicate_files(path, min_mb * 1024 * 1024, include_library, 50) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{} {e}", "error:".red().bold());
            return ExitCode::FAILURE;
        }
    };

    if as_json {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
        return ExitCode::SUCCESS;
    }

    println!(
        "{}  {}  ({} groups, {} wasted across {} dupes in {:.2}s)",
        "● MacPulse Duplicate Files".cyan().bold(),
        res.root_path.white().bold(),
        res.groups.len(),
        format_bytes(res.total_wasted_bytes).yellow().bold(),
        res.duplicate_file_count,
        res.elapsed_ms as f64 / 1000.0
    );
    if res.groups.is_empty() {
        println!("  {}", "No duplicate files found above threshold.".bright_black());
        return ExitCode::SUCCESS;
    }
    for (idx, g) in res.groups.iter().take(15).enumerate() {
        println!(
            "\n  {}. {} × {} copies  (wasted {})",
            idx + 1,
            format_bytes(g.size_bytes).bold(),
            g.files.len(),
            format_bytes(g.wasted_bytes).yellow()
        );
        for (fi, f) in g.files.iter().enumerate() {
            let tag = if fi == 0 { "KEEP".green() } else { "DUPE".red() };
            println!("     [{}] {}", tag, f.path.bright_black());
        }
    }
    ExitCode::SUCCESS
}

fn handle_outbound(engine: &mut MacPulseEngine, filter: Option<String>, as_json: bool) -> ExitCode {
    let conns = match engine.outbound_connections(filter.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{} {e}", "error:".red().bold());
            return ExitCode::FAILURE;
        }
    };

    if as_json {
        println!("{}", serde_json::to_string_pretty(&conns).unwrap());
        return ExitCode::SUCCESS;
    }

    let ext_count = conns.iter().filter(|c| !c.is_local_loopback).count();
    println!(
        "{}  ({} active TCP connections, {} external)",
        "● MacPulse Outbound Network".cyan().bold(),
        conns.len(),
        ext_count.to_string().green()
    );
    println!(
        "{:<22} {:<8} {:<10} {}",
        "APP / PROCESS".bright_black(),
        "PID".bright_black(),
        "MEMORY".bright_black(),
        "REMOTE ENDPOINT".bright_black()
    );
    println!("{}", "─".repeat(82).bright_black());
    for c in conns.iter().take(40) {
        let name = c.app_name.as_deref().unwrap_or(&c.process_name);
        let remote = format!("{}:{}", c.remote_addr, c.remote_port);
        println!(
            "{:<22} {:<8} {:<10} {}",
            truncate(name, 22).bold(),
            c.pid,
            format_bytes(c.memory_bytes).bright_black(),
            if c.is_local_loopback {
                remote.bright_black()
            } else {
                remote.cyan()
            }
        );
    }
    ExitCode::SUCCESS
}

fn handle_lid(action: &str, as_json: bool) -> ExitCode {
    let res = match action.to_ascii_lowercase().as_str() {
        "on" | "enable" | "1" => macpulse_core::tools::set_lid_sleep_disabled(true),
        "off" | "disable" | "0" => macpulse_core::tools::set_lid_sleep_disabled(false),
        "status" => Ok(macpulse_core::tools::is_lid_sleep_disabled()),
        other => {
            eprintln!(
                "{} Unknown lid action '{other}'. Use: status, on, or off.",
                "error:".red().bold()
            );
            return ExitCode::FAILURE;
        }
    };

    match res {
        Ok(active) => {
            if as_json {
                println!(
                    "{}",
                    serde_json::json!({ "lid_sleep_disabled": active })
                );
            } else if active {
                println!(
                    "{} Closed-Lid Awake is {} (SleepDisabled = 1). Remember to run {} before putting Mac in a bag!",
                    "⚡".yellow().bold(),
                    "ON".yellow().bold(),
                    "macpulse lid off".cyan()
                );
            } else {
                println!(
                    "{} Closed-Lid Awake is {} (normal macOS sleep restored).",
                    "✓".green().bold(),
                    "OFF".green().bold()
                );
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{} {e}", "error:".red().bold());
            ExitCode::FAILURE
        }
    }
}

fn handle_orphans(engine: &MacPulseEngine, min_mb: u64, as_json: bool) -> ExitCode {
    let res = engine.scan_orphaned_leftovers(min_mb * 1024 * 1024);
    if as_json {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
        return ExitCode::SUCCESS;
    }

    println!(
        "{}  ({} orphaned items, {} total in {:.2}s)",
        "● MacPulse Orphaned Leftovers".cyan().bold(),
        res.items.len(),
        format_bytes(res.total_bytes).yellow().bold(),
        res.elapsed_ms as f64 / 1000.0
    );
    if res.items.is_empty() {
        println!("  {}", "No orphaned app leftovers above threshold.".bright_black());
        return ExitCode::SUCCESS;
    }

    println!(
        "{:<10} {:<13} {:<7} {:<26} {}",
        "SIZE".bright_black(),
        "LOCATION".bright_black(),
        "AGE".bright_black(),
        "ITEM".bright_black(),
        "PATH".bright_black()
    );
    println!("{}", "─".repeat(94).bright_black());

    for o in res.items.iter().take(30) {
        let age = o
            .modified_days_ago
            .map(|d| format!("{d}d"))
            .unwrap_or_else(|| "-".into());
        println!(
            "{:<10} {:<13} {:<7} {:<26} {}",
            format_bytes(o.size_bytes).bold(),
            o.kind.yellow(),
            age.bright_black(),
            truncate(&o.name, 26),
            truncate(&o.path, 38).bright_black()
        );
    }
    ExitCode::SUCCESS
}

fn handle_types(
    engine: &MacPulseEngine,
    path: &str,
    include_library: bool,
    as_json: bool,
) -> ExitCode {
    let res = match engine.scan_disk_insights(
        path,
        50 * 1024 * 1024,
        300,
        64 * 1024,
        include_library,
    ) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{} {e}", "error:".red().bold());
            return ExitCode::FAILURE;
        }
    };

    if as_json {
        println!("{}", serde_json::to_string_pretty(&res.categories).unwrap());
        return ExitCode::SUCCESS;
    }

    println!(
        "{}  {}  ({} across {} files in {:.2}s)",
        "● MacPulse File Types".cyan().bold(),
        res.root_path.white().bold(),
        format_bytes(res.total_bytes).yellow().bold(),
        res.scanned_files,
        res.elapsed_ms as f64 / 1000.0
    );
    println!(
        "{:<10} {:>6}  {:<18} {:>9}  {}",
        "SIZE".bright_black(),
        "SHARE".bright_black(),
        "USAGE".bright_black(),
        "FILES".bright_black(),
        "CATEGORY".bright_black()
    );
    println!("{}", "─".repeat(78).bright_black());

    let total = res.total_bytes.max(1) as f64;
    for cat in &res.categories {
        let pct = (cat.total_bytes as f64 / total * 100.0) as f32;
        println!(
            "{:<10} {:>5.1}%  {} {:>9}  {} ({})",
            format_bytes(cat.total_bytes).bold(),
            pct,
            bar(pct, 16),
            cat.file_count.to_string().bright_black(),
            cat.label,
            cat.kind.bright_black()
        );
    }
    ExitCode::SUCCESS
}

fn handle_apps(engine: &MacPulseEngine, filter: Option<String>, as_json: bool) -> ExitCode {
    let mut res = engine.list_installed_apps();
    if let Some(q) = filter.map(|s| s.to_ascii_lowercase()) {
        res.apps.retain(|a| {
            a.name.to_ascii_lowercase().contains(&q)
                || a.bundle_id
                    .as_ref()
                    .is_some_and(|b| b.to_ascii_lowercase().contains(&q))
        });
    }

    if as_json {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
        return ExitCode::SUCCESS;
    }

    println!(
        "{}  ({} apps, {} total in {:.2}s)",
        "● MacPulse Installed Apps".cyan().bold(),
        res.apps.len(),
        format_bytes(res.total_size_bytes).yellow().bold(),
        res.elapsed_ms as f64 / 1000.0
    );
    println!(
        "{:<10} {:<26} {:<12} {}",
        "SIZE".bright_black(),
        "APP".bright_black(),
        "VERSION".bright_black(),
        "BUNDLE ID".bright_black()
    );
    println!("{}", "─".repeat(86).bright_black());

    for app in &res.apps {
        println!(
            "{:<10} {:<26} {:<12} {}",
            format_bytes(app.size_bytes).bold(),
            truncate(&app.name, 26),
            truncate(app.version.as_deref().unwrap_or("-"), 12).bright_black(),
            truncate(app.bundle_id.as_deref().unwrap_or(&app.path), 36).bright_black()
        );
    }
    ExitCode::SUCCESS
}

fn handle_uninstall(engine: &MacPulseEngine, query: &str, apply: bool, as_json: bool) -> ExitCode {
    let app_path = if std::path::Path::new(query).exists() {
        query.to_string()
    } else {
        let apps = engine.list_installed_apps();
        let q = query.to_ascii_lowercase();
        match apps.apps.into_iter().find(|a| {
            a.name.to_ascii_lowercase() == q
                || a.name.to_ascii_lowercase().contains(&q)
                || a.path.to_ascii_lowercase().contains(&q)
        }) {
            Some(found) => found.path,
            None => {
                eprintln!("{} No installed app matched '{query}'", "error:".red().bold());
                return ExitCode::FAILURE;
            }
        }
    };

    let plan = match engine.inspect_app_uninstall(&app_path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{} {e}", "error:".red().bold());
            return ExitCode::FAILURE;
        }
    };

    if apply {
        let mut targets = vec![plan.app.path.clone()];
        targets.extend(plan.leftovers.iter().map(|l| l.path.clone()));
        let results = engine.uninstall_paths(&targets);
        if as_json {
            println!("{}", serde_json::to_string_pretty(&results).unwrap());
            return ExitCode::SUCCESS;
        }
        let mut freed = 0u64;
        for r in &results {
            if r.success {
                freed += r.reclaimed_bytes;
                println!(
                    "{} Moved to Trash ({}): {}",
                    "✓".green().bold(),
                    format_bytes(r.reclaimed_bytes),
                    r.path
                );
            } else {
                eprintln!(
                    "{} Failed {}: {}",
                    "✗".red().bold(),
                    r.path,
                    r.error.as_deref().unwrap_or("unknown error")
                );
            }
        }
        println!(
            "\n{} Uninstalled {} — {} moved safely to Trash.",
            "●".cyan().bold(),
            plan.app.name.bold(),
            format_bytes(freed).green().bold()
        );
        return ExitCode::SUCCESS;
    }

    if as_json {
        println!("{}", serde_json::to_string_pretty(&plan).unwrap());
        return ExitCode::SUCCESS;
    }

    println!(
        "{}  {} ({}) — {} total ({} leftovers found in {:.2}s)",
        "● MacPulse Uninstall Plan (Dry Run)".cyan().bold(),
        plan.app.name.white().bold(),
        plan.app.bundle_id.as_deref().unwrap_or("-").bright_black(),
        format_bytes(plan.total_size_bytes).yellow().bold(),
        plan.leftovers.len(),
        plan.elapsed_ms as f64 / 1000.0
    );
    println!("{}", "─".repeat(90).bright_black());
    println!(
        "{:<10} {:<14} {}",
        format_bytes(plan.app.size_bytes).bold(),
        "App Bundle".cyan(),
        plan.app.path
    );
    for l in &plan.leftovers {
        println!(
            "{:<10} {:<14} {}",
            format_bytes(l.size_bytes),
            l.kind.yellow(),
            l.path.bright_black()
        );
    }
    println!(
        "\n  {} Run {} to move app + leftovers safely to Trash.",
        "Tip:".bright_black(),
        format!("macpulse uninstall \"{}\" --apply", plan.app.name).cyan()
    );
    ExitCode::SUCCESS
}

fn handle_large(
    engine: &MacPulseEngine,
    path: &str,
    min_mb: u64,
    older_days: Option<u64>,
    include_library: bool,
    top: usize,
    as_json: bool,
) -> ExitCode {
    let res = match engine.scan_large_files(
        path,
        min_mb * 1024 * 1024,
        older_days,
        top,
        include_library,
    ) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{} {e}", "error:".red().bold());
            return ExitCode::FAILURE;
        }
    };

    if as_json {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
        return ExitCode::SUCCESS;
    }

    println!(
        "{}  {}  ({} files >= {} MB, total {} in {:.2}s)",
        "● MacPulse Large Files".cyan().bold(),
        res.root_path.white().bold(),
        res.files.len(),
        min_mb,
        format_bytes(res.total_bytes).yellow().bold(),
        res.elapsed_ms as f64 / 1000.0
    );

    if res.files.is_empty() {
        println!("  {}", "No files matched your threshold.".bright_black());
        return ExitCode::SUCCESS;
    }

    println!(
        "{:<10} {:<10} {:<7} {:<28} {}",
        "SIZE".bright_black(),
        "KIND".bright_black(),
        "AGE".bright_black(),
        "FILE".bright_black(),
        "PATH".bright_black()
    );
    println!("{}", "─".repeat(96).bright_black());

    for f in &res.files {
        let age = f
            .modified_days_ago
            .map(|d| format!("{d}d"))
            .unwrap_or_else(|| "-".into());
        println!(
            "{:<10} {:<10} {:<7} {:<28} {}",
            format_bytes(f.size_bytes).bold(),
            f.kind.cyan(),
            age.bright_black(),
            truncate(&f.name, 28),
            truncate(&f.path, 42).bright_black()
        );
    }

    ExitCode::SUCCESS
}

fn handle_tiny(
    engine: &MacPulseEngine,
    path: &str,
    min_files: u64,
    max_kb: u64,
    include_library: bool,
    top: usize,
    as_json: bool,
) -> ExitCode {
    let res = match engine.scan_fragmented_dirs(
        path,
        min_files,
        max_kb * 1024,
        top,
        include_library,
    ) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{} {e}", "error:".red().bold());
            return ExitCode::FAILURE;
        }
    };

    if as_json {
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
        return ExitCode::SUCCESS;
    }

    println!(
        "{}  {}  ({} hotspots, {} tiny files <= {} KB in {:.2}s)",
        "● MacPulse Fragmented Dirs".cyan().bold(),
        res.root_path.white().bold(),
        res.dirs.len(),
        res.total_tiny_files.to_string().yellow().bold(),
        max_kb,
        res.elapsed_ms as f64 / 1000.0
    );

    if res.dirs.is_empty() {
        println!("  {}", "No fragmented tiny-file hotspots found.".bright_black());
        return ExitCode::SUCCESS;
    }

    println!(
        "{:>10} {:>10} {:>10} {:<7} {:<22} {}",
        "TINY FILES".bright_black(),
        "AVG SIZE".bright_black(),
        "TOTAL".bright_black(),
        "AGE".bright_black(),
        "FOLDER".bright_black(),
        "PATH".bright_black()
    );
    println!("{}", "─".repeat(98).bright_black());

    for d in &res.dirs {
        let age = d
            .modified_days_ago
            .map(|x| format!("{x}d"))
            .unwrap_or_else(|| "-".into());
        println!(
            "{:>10} {:>10} {:>10} {:<7} {:<22} {}",
            d.tiny_file_count.to_string().yellow().bold(),
            format_bytes(d.avg_file_bytes).bright_black(),
            format_bytes(d.total_bytes),
            age.bright_black(),
            truncate(&d.name, 22),
            truncate(&d.path, 38).bright_black()
        );
    }

    ExitCode::SUCCESS
}

fn handle_disk(
    engine: &MacPulseEngine,
    path: &str,
    depth: usize,
    top: usize,
    as_json: bool,
) -> ExitCode {
    let scan = match engine.scan_disk(path, depth, top.max(20)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{} {e}", "error:".red().bold());
            return ExitCode::FAILURE;
        }
    };

    if as_json {
        println!("{}", serde_json::to_string_pretty(&scan).unwrap());
        return ExitCode::SUCCESS;
    }

    println!(
        "{}  {}  ({} across {} files in {:.2}s)",
        "● MacPulse Disk".cyan().bold(),
        scan.root.path.white().bold(),
        format_bytes(scan.total_bytes).yellow().bold(),
        scan.total_files,
        scan.elapsed_ms as f64 / 1000.0
    );
    println!(
        "{:<10} {:>6}  {:<18} {:>9}  {}",
        "SIZE".bright_black(),
        "SHARE".bright_black(),
        "USAGE".bright_black(),
        "FILES".bright_black(),
        "ENTRY".bright_black()
    );
    println!("{}", "─".repeat(80).bright_black());

    let total = scan.total_bytes.max(1) as f64;
    for child in scan.root.children.iter().take(top) {
        let pct = (child.size_bytes as f64 / total * 100.0) as f32;
        let icon = if child.is_dir { "📁" } else { "📄" };
        println!(
            "{:<10} {:>5.1}%  {} {:>9}  {} {}",
            format_bytes(child.size_bytes).bold(),
            pct,
            bar(pct, 16),
            child.file_count.to_string().bright_black(),
            icon,
            truncate(&child.name, 42)
        );
    }

    if scan.skipped_entries > 0 {
        println!(
            "{}",
            format!(
                "  note: {} entries skipped due to macOS permissions (grant Full Disk Access for system folders)",
                scan.skipped_entries
            )
            .bright_black()
        );
    }

    ExitCode::SUCCESS
}

fn handle_clean(
    engine: &MacPulseEngine,
    min_mb: u64,
    category: &str,
    apply: bool,
    as_json: bool,
) -> ExitCode {
    let mut scan = engine.scan_cleanable(min_mb * 1024 * 1024);

    let cat_filter = match category.to_ascii_lowercase().as_str() {
        "artifacts" | "dev" => Some(CleanCategory::Artifacts),
        "pkg" | "pkg_cache" | "package" => Some(CleanCategory::PkgCache),
        "xcode" => Some(CleanCategory::Xcode),
        "app" | "app_cache" => Some(CleanCategory::AppCache),
        _ => None,
    };

    if let Some(cf) = cat_filter {
        scan.items.retain(|i| i.category == cf);
        scan.total_reclaimable_bytes = scan.items.iter().map(|i| i.size_bytes).sum();
        scan.safe_reclaimable_bytes = scan
            .items
            .iter()
            .filter(|i| i.safe)
            .map(|i| i.size_bytes)
            .sum();
    }

    if apply {
        let safe_paths: Vec<String> = scan
            .items
            .iter()
            .filter(|i| i.safe)
            .map(|i| i.path.clone())
            .collect();
        let results = engine.trash_paths(&safe_paths);
        if as_json {
            println!("{}", serde_json::to_string_pretty(&results).unwrap());
            return ExitCode::SUCCESS;
        }
        let mut freed = 0u64;
        let mut ok_count = 0usize;
        for r in &results {
            if r.success {
                freed += r.reclaimed_bytes;
                ok_count += 1;
                println!(
                    "{} Moved to Trash ({}): {}",
                    "✓".green().bold(),
                    format_bytes(r.reclaimed_bytes),
                    r.path
                );
            } else {
                eprintln!(
                    "{} Failed {}: {}",
                    "✗".red().bold(),
                    r.path,
                    r.error.as_deref().unwrap_or("unknown error")
                );
            }
        }
        println!(
            "\n{} Reclaimed {} across {} item(s) (moved safely to macOS Trash).",
            "●".cyan().bold(),
            format_bytes(freed).green().bold(),
            ok_count
        );
        return ExitCode::SUCCESS;
    }

    if as_json {
        println!("{}", serde_json::to_string_pretty(&scan).unwrap());
        return ExitCode::SUCCESS;
    }

    println!(
        "{}  {} reclaimable ({} safe) in {:.2}s",
        "● MacPulse Cleaner (Dry Run)".cyan().bold(),
        format_bytes(scan.total_reclaimable_bytes).yellow().bold(),
        format_bytes(scan.safe_reclaimable_bytes).green().bold(),
        scan.elapsed_ms as f64 / 1000.0
    );

    if scan.items.is_empty() {
        println!("  {}", "No reclaimable items above threshold.".bright_black());
        return ExitCode::SUCCESS;
    }

    println!(
        "{:<10} {:<10} {:<6} {:<8} {:<26} {}",
        "SIZE".bright_black(),
        "CATEGORY".bright_black(),
        "SAFE".bright_black(),
        "AGE".bright_black(),
        "ITEM".bright_black(),
        "PATH".bright_black()
    );
    println!("{}", "─".repeat(98).bright_black());

    for item in scan.items.iter().take(30) {
        let cat_label = match item.category {
            CleanCategory::Artifacts => "artifact".cyan(),
            CleanCategory::PkgCache => "pkg".green(),
            CleanCategory::Xcode => "xcode".magenta(),
            CleanCategory::AppCache => "app".yellow(),
        };
        let safe_label = if item.safe {
            "yes".green()
        } else {
            "review".yellow()
        };
        let age = item
            .modified_days_ago
            .map(|d| format!("{d}d"))
            .unwrap_or_else(|| "-".into());
        println!(
            "{:<10} {:<10} {:<6} {:<8} {:<26} {}",
            format_bytes(item.size_bytes).bold(),
            cat_label,
            safe_label,
            age.bright_black(),
            truncate(&item.name, 26),
            truncate(&item.path, 38).bright_black()
        );
    }

    println!(
        "\n  {} Run {} to move safe items to Trash, or open {} for selective cleanup.",
        "Tip:".bright_black(),
        "macpulse clean --apply".cyan(),
        "MacPulse.app".cyan()
    );

    ExitCode::SUCCESS
}

fn handle_freeze_thaw(
    engine: &mut MacPulseEngine,
    target: &str,
    freeze: bool,
    as_json: bool,
) -> ExitCode {
    let verb = if freeze { "Froze" } else { "Thawed" };
    let mut target_pids: Vec<u32> = Vec::new();
    let mut matched_label = target.to_string();

    if let Ok(pid) = target.trim().parse::<u32>() {
        if freeze {
            let snap = engine.process_snapshot(ProcessSort::Cpu, None);
            for g in &snap.groups {
                if g.pids.contains(&pid) && macpulse_core::process::is_protected_from_freeze(&g.name)
                {
                    eprintln!(
                        "{} Refusing to freeze protected macOS process `{}` (PID {pid})",
                        "error:".red().bold(),
                        g.name
                    );
                    return ExitCode::FAILURE;
                }
            }
        }
        target_pids.push(pid);
    } else {
        let q = target.trim().to_ascii_lowercase();
        let snap = engine.process_snapshot(ProcessSort::Cpu, Some(target));
        let exact = snap
            .groups
            .iter()
            .find(|g| g.name.eq_ignore_ascii_case(target.trim()));
        let matched = if let Some(g) = exact {
            Some(g)
        } else {
            let partial: Vec<_> = snap
                .groups
                .iter()
                .filter(|g| g.name.to_ascii_lowercase().contains(&q))
                .collect();
            if partial.len() > 1 {
                eprintln!(
                    "{} Ambiguous target `{target}` matched {} apps — pass exact name or PID to avoid mistakes:",
                    "error:".red().bold(),
                    partial.len()
                );
                for g in partial.iter().take(8) {
                    eprintln!("  - {} (main PID {})", g.name.white().bold(), g.main_pid);
                }
                return ExitCode::FAILURE;
            }
            partial.into_iter().next()
        };
        match matched {
            Some(group) => {
                if freeze && macpulse_core::process::is_protected_from_freeze(&group.name) {
                    eprintln!(
                        "{} Refusing to freeze protected macOS process `{}`",
                        "error:".red().bold(),
                        group.name
                    );
                    return ExitCode::FAILURE;
                }
                matched_label = format!("{} ({} procs)", group.name, group.pids.len());
                target_pids.extend(&group.pids);
            }
            None => {
                eprintln!(
                    "{} No running app or process matched `{target}`",
                    "error:".red().bold()
                );
                return ExitCode::FAILURE;
            }
        }
    }

    let results = if freeze {
        engine.freeze_pids(&target_pids)
    } else {
        engine.thaw_pids(&target_pids)
    };
    let ok = results.iter().filter(|r| r.success).count();

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "action": if freeze { "freeze" } else { "thaw" },
                "target": matched_label,
                "succeeded": ok,
                "total": results.len(),
                "results": results,
            }))
            .unwrap()
        );
    } else {
        let icon = if freeze { "❄️" } else { "☀️" };
        println!(
            "{icon} {verb} {} ({ok}/{} PIDs)",
            matched_label.white().bold(),
            results.len()
        );
    }

    if ok > 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn handle_sleep_audit(engine: &MacPulseEngine, max_events: usize, as_json: bool) -> ExitCode {
    let report = engine.audit_sleep(max_events);
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
        return ExitCode::SUCCESS;
    }

    println!(
        "{}  {} user sleep blockers · {} DarkWakes (in recent {} events)",
        "● MacPulse Sleep & Battery Detective".cyan().bold(),
        report.active_sleep_blocker_count.to_string().yellow().bold(),
        report.dark_wake_count.to_string().magenta().bold(),
        report.recent_events.len()
    );
    if let Some(cycle) = report.last_cycle_dark_wakes {
        println!(
            "  {} Last sleep cycle had {} DarkWakes",
            "⚡".yellow(),
            cycle.to_string().yellow().bold()
        );
    }

    println!("\n{}", "Active Sleep-Blocking Assertions:".white().bold());
    if report.blockers.is_empty() {
        println!("  {}", "None — Mac is free to sleep normally.".green());
    } else {
        for b in report.blockers.iter().take(15) {
            let tag = if b.is_system {
                "sys".bright_black()
            } else {
                "APP".yellow().bold()
            };
            println!(
                "  [{}] {:<20} PID {:<6} {:<10} {} {}",
                tag,
                truncate(&b.process_name, 20).white().bold(),
                b.pid,
                b.duration_text.cyan(),
                b.assertion_type.bright_black(),
                truncate(&b.reason, 42).bright_black()
            );
        }
    }

    if !report.top_culprits.is_empty() {
        println!("\n{}", "Top Wake Culprits:".white().bold());
        for c in &report.top_culprits {
            println!("  {:>3}x  {}", c.count.to_string().cyan().bold(), c.label);
        }
    }

    if !report.recent_events.is_empty() {
        println!("\n{}", "Recent Sleep / Wake Timeline:".white().bold());
        for ev in report.recent_events.iter().take(12) {
            let kind_badge = match ev.kind.as_str() {
                "dark_wake" => "DARKWAKE".magenta(),
                "wake" => "WAKE    ".green(),
                _ => "SLEEP   ".cyan(),
            };
            let batt = ev
                .charge_percent
                .map(|c| format!("{c}% {}", ev.power_source))
                .unwrap_or_else(|| ev.power_source.clone());
            println!(
                "  {}  {}  {:<12}  {}",
                ev.timestamp.bright_black(),
                kind_badge,
                batt.bright_black(),
                ev.reason_label
            );
        }
    }

    ExitCode::SUCCESS
}

fn handle_xray(
    engine: &MacPulseEngine,
    min_mb: u64,
    thin_snapshots: bool,
    as_json: bool,
) -> ExitCode {
    if thin_snapshots {
        let res = macpulse_core::xray::thin_local_snapshots();
        if as_json {
            println!("{}", serde_json::to_string_pretty(&res).unwrap());
            return if res.success {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
        println!(
            "{} {}",
            if res.success {
                "✓".green().bold()
            } else {
                "✗".red().bold()
            },
            res.message
        );
        return if res.success {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    let report = engine.scan_system_data_xray(min_mb * 1024 * 1024);
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
        return ExitCode::SUCCESS;
    }

    println!(
        "{}  {} decoded · {} APFS snapshots ({} Time Machine / {} OS Update) in {:.2}s",
        "● MacPulse System Data X-Ray".cyan().bold(),
        format_bytes(report.total_decoded_bytes).yellow().bold(),
        report.snapshots.len(),
        report.tm_snapshot_count,
        report.os_snapshot_count,
        report.elapsed_ms as f64 / 1000.0
    );

    if !report.snapshots.is_empty() {
        println!("\n{}", "APFS Snapshots:".white().bold());
        for s in &report.snapshots {
            let badge = if s.deletable {
                "TM-LOCAL".yellow()
            } else {
                "OS-SYS  ".bright_black()
            };
            println!("  [{}] {}", badge, truncate(&s.name, 76));
        }
    }

    println!("\n{}", "Top Hidden 'System Data' Culprits:".white().bold());
    for it in report.items.iter().take(20) {
        println!(
            "  {:<10}  {:<34}  {}",
            format_bytes(it.size_bytes).yellow().bold(),
            truncate(&it.name, 34).white(),
            truncate(&it.path, 44).bright_black()
        );
    }

    ExitCode::SUCCESS
}

fn handle_radar(
    engine: &MacPulseEngine,
    path: Option<&str>,
    stale_days: u64,
    min_mb: u64,
    as_json: bool,
) -> ExitCode {
    let report = engine.scan_dev_ai_radar(path, stale_days, min_mb * 1024 * 1024);
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
        return ExitCode::SUCCESS;
    }

    println!(
        "{}  {} zombie builds ({} items, >={}d stale) · {} local AI models in {:.2}s",
        "● MacPulse AI & Zombie Build Radar".cyan().bold(),
        format_bytes(report.total_zombie_bytes).yellow().bold(),
        report.zombie_count,
        report.stale_days_threshold,
        format_bytes(report.total_ai_bytes).magenta().bold(),
        report.elapsed_ms as f64 / 1000.0
    );

    if !report.ai_models.is_empty() {
        println!("\n{}", "Local AI Models (Ollama / HF / LM Studio / MLX):".white().bold());
        for m in report.ai_models.iter().take(15) {
            let age = m
                .modified_days_ago
                .map(|d| format!("{d}d"))
                .unwrap_or_else(|| "-".into());
            println!(
                "  {:<10}  {:<12}  {:<6}  {}",
                format_bytes(m.size_bytes).magenta().bold(),
                m.provider.cyan(),
                age.bright_black(),
                m.name.white()
            );
        }
    }

    if !report.zombie_builds.is_empty() {
        println!("\n{}", "Project Build Artifacts:".white().bold());
        for b in report.zombie_builds.iter().take(20) {
            let status = if b.is_zombie {
                format!("ZOMBIE {:>3}d", b.days_stale).yellow().bold()
            } else {
                format!("active {:>3}d", b.days_stale).green()
            };
            println!(
                "  {:<10}  {}  {:<22}  {}",
                format_bytes(b.size_bytes).bold(),
                status,
                truncate(&format!("{}/{}", b.project_name, b.artifact_name), 22).white(),
                truncate(&b.path, 42).bright_black()
            );
        }
    }

    ExitCode::SUCCESS
}

fn handle_gui() -> ExitCode {
    let mut candidates = vec![
        std::path::PathBuf::from("/Applications/MacPulse.app"),
        macpulse_core::disk::home_dir().join("Applications/MacPulse.app"),
    ];
    if let Ok(exe) = std::env::current_exe()
        && let Some(workspace_root) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent())
    {
        candidates.push(
            workspace_root.join("app/src-tauri/target/release/bundle/macos/MacPulse.app"),
        );
    }
    for path in candidates {
        if path.exists() {
            match std::process::Command::new("/usr/bin/open").arg(&path).spawn() {
                Ok(_) => {
                    println!("{} Launched {}", "✓".green().bold(), path.display());
                    return ExitCode::SUCCESS;
                }
                Err(e) => {
                    eprintln!("{} Failed to open {}: {e}", "error:".red().bold(), path.display());
                    return ExitCode::FAILURE;
                }
            }
        }
    }
    eprintln!(
        "{} MacPulse.app not found. Build it with `cd app && pnpm tauri build`.",
        "error:".red().bold()
    );
    ExitCode::FAILURE
}
