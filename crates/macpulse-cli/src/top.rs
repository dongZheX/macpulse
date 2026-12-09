use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyModifiers},
    execute,
    style::{Color, ResetColor, SetForegroundColor},
    terminal::{self, ClearType},
};
use macpulse_core::{
    MacPulseEngine,
    format::{format_bytes, format_speed, format_uptime},
    process::{ProcessCategory, ProcessSort},
    system::MemoryPressure,
};
use std::io::{self, Write};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    Apps,
    Ports,
}

fn bar(percent: f32, width: usize) -> String {
    let clamped = percent.clamp(0.0, 100.0);
    let filled = ((clamped / 100.0) * width as f32).round() as usize;
    let empty = width.saturating_sub(filled);
    format!("{}{}", "█".repeat(filled), "░".repeat(empty))
}

fn truncate(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else if max_chars <= 1 {
        "…".to_string()
    } else {
        let mut out: String = s.chars().take(max_chars - 1).collect();
        out.push('…');
        out
    }
}

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, terminal::EnterAlternateScreen, cursor::Hide)?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut stdout = io::stdout();
        let _ = execute!(stdout, cursor::Show, terminal::LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}

pub fn run_top(interval_ms: u64) -> io::Result<()> {
    let _guard = TerminalGuard::enter()?;
    let mut engine = MacPulseEngine::new();
    // Initial warm-up refresh for CPU deltas.
    let _ = engine.system_snapshot();
    let _ = engine.process_snapshot(ProcessSort::Cpu, None);
    std::thread::sleep(Duration::from_millis(220));

    let mut view = ViewMode::Apps;
    let mut sort = ProcessSort::Cpu;
    let mut selected: usize = 0;
    let mut status_msg: Option<(String, Instant)> = None;
    let interval = Duration::from_millis(interval_ms.max(250));
    let mut last_tick = Instant::now() - interval;

    let mut sys_snap = engine.system_snapshot();
    let mut proc_snap = engine.process_snapshot(sort, None);
    let mut ports_snap = engine.listening_ports(None).unwrap_or_default();

    loop {
        if last_tick.elapsed() >= interval {
            sys_snap = engine.system_snapshot();
            match view {
                ViewMode::Apps => {
                    proc_snap = engine.process_snapshot(sort, None);
                }
                ViewMode::Ports => {
                    ports_snap = engine.listening_ports(None).unwrap_or_default();
                }
            }
            last_tick = Instant::now();
        }

        let max_len = match view {
            ViewMode::Apps => proc_snap.groups.len(),
            ViewMode::Ports => ports_snap.len(),
        };
        if max_len == 0 {
            selected = 0;
        } else if selected >= max_len {
            selected = max_len - 1;
        }

        if let Some((_, t)) = &status_msg
            && t.elapsed() >= Duration::from_secs(3)
        {
            status_msg = None;
        }

        render(
            &sys_snap,
            &proc_snap,
            &ports_snap,
            view,
            sort,
            selected,
            status_msg.as_ref().map(|(s, _)| s.as_str()),
        )?;

        if event::poll(Duration::from_millis(80))?
            && let Event::Key(key) = event::read()?
        {
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                break;
            }
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => break,
                KeyCode::Tab => {
                    view = match view {
                        ViewMode::Apps => ViewMode::Ports,
                        ViewMode::Ports => ViewMode::Apps,
                    };
                    selected = 0;
                    last_tick = Instant::now() - interval;
                }
                KeyCode::Char('c') => {
                    sort = ProcessSort::Cpu;
                    last_tick = Instant::now() - interval;
                }
                KeyCode::Char('m') => {
                    sort = ProcessSort::Memory;
                    last_tick = Instant::now() - interval;
                }
                KeyCode::Char('n') => {
                    sort = ProcessSort::Name;
                    last_tick = Instant::now() - interval;
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    selected = selected.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if selected + 1 < max_len {
                        selected += 1;
                    }
                }
                KeyCode::Char('r') => {
                    last_tick = Instant::now() - interval;
                }
                KeyCode::Char('x') | KeyCode::Char('X') => {
                    let force = key.code == KeyCode::Char('X');
                    let sig_label = if force { "SIGKILL" } else { "SIGTERM" };
                    match view {
                        ViewMode::Apps => {
                            if let Some(group) = proc_snap.groups.get(selected) {
                                let res = engine.kill_pids(&group.pids, force);
                                let ok = res.iter().filter(|r| r.success).count();
                                status_msg = Some((
                                    format!(
                                        "Sent {sig_label} to {} ({ok}/{} processes)",
                                        group.name,
                                        group.pids.len()
                                    ),
                                    Instant::now(),
                                ));
                                last_tick = Instant::now() - interval;
                            }
                        }
                        ViewMode::Ports => {
                            if let Some(port) = ports_snap.get(selected) {
                                let res = engine.kill_pid(port.pid, force);
                                let msg = if res.success {
                                    format!(
                                        "Sent {sig_label} to PID {} (port :{})",
                                        port.pid, port.port
                                    )
                                } else {
                                    format!(
                                        "Failed to kill PID {}: {}",
                                        port.pid,
                                        res.error.unwrap_or_default()
                                    )
                                };
                                status_msg = Some((msg, Instant::now()));
                                last_tick = Instant::now() - interval;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    Ok(())
}

fn render(
    sys: &macpulse_core::system::SystemSnapshot,
    procs: &macpulse_core::process::ProcessSnapshot,
    ports: &[macpulse_core::ports::PortEntry],
    view: ViewMode,
    sort: ProcessSort,
    selected: usize,
    status_msg: Option<&str>,
) -> io::Result<()> {
    let mut out = io::stdout();
    let (cols, rows) = terminal::size().unwrap_or((100, 30));
    let width = cols as usize;

    execute!(
        out,
        cursor::MoveTo(0, 0),
        terminal::Clear(ClearType::All)
    )?;

    // Header bar
    execute!(out, SetForegroundColor(Color::Cyan))?;
    write!(
        out,
        " MacPulse Live  |  {}  |  {}  |  up {}\r\n",
        sys.host.chip_name,
        sys.host.hostname,
        format_uptime(sys.uptime_secs)
    )?;
    execute!(out, ResetColor)?;

    // Metrics summary
    let pressure_color = match sys.memory.pressure {
        MemoryPressure::Nominal => Color::Green,
        MemoryPressure::Warn => Color::Yellow,
        MemoryPressure::Critical => Color::Red,
    };

    write!(
        out,
        " CPU  [{:>5.1}%] {}   Load: {:.2} {:.2} {:.2}\r\n",
        sys.cpu.total_usage,
        bar(sys.cpu.total_usage, 20),
        sys.cpu.load_avg_1m,
        sys.cpu.load_avg_5m,
        sys.cpu.load_avg_15m
    )?;

    write!(
        out,
        " MEM  [{:>5.1}%] {}   {}/{} ",
        sys.memory.used_percent,
        bar(sys.memory.used_percent, 20),
        format_bytes(sys.memory.used_bytes),
        format_bytes(sys.memory.total_bytes),
    )?;
    execute!(out, SetForegroundColor(pressure_color))?;
    write!(out, "({:?})\r\n", sys.memory.pressure)?;
    execute!(out, ResetColor)?;

    write!(
        out,
        " NET  ↓ {:<11} ↑ {:<11}   DISK: {}/{} ({:.0}%)\r\n",
        format_speed(sys.network.rx_bytes_per_sec),
        format_speed(sys.network.tx_bytes_per_sec),
        format_bytes(sys.disk.used_bytes),
        format_bytes(sys.disk.total_bytes),
        sys.disk.used_percent,
    )?;

    // Tabs
    let apps_tab = if view == ViewMode::Apps {
        "[1: Apps]"
    } else {
        " 1: Apps "
    };
    let ports_tab = if view == ViewMode::Ports {
        "[2: Ports]"
    } else {
        " 2: Ports "
    };
    let sort_str = match sort {
        ProcessSort::Cpu => "CPU",
        ProcessSort::Memory => "MEM",
        ProcessSort::Name => "NAME",
        ProcessSort::Count => "COUNT",
    };
    execute!(out, SetForegroundColor(Color::DarkGrey))?;
    write!(out, "{}\r\n", "─".repeat(width.min(120)))?;
    execute!(out, SetForegroundColor(Color::Magenta))?;
    write!(
        out,
        " {}  {}    Sort: {}    Total: {} procs / {} groups\r\n",
        apps_tab, ports_tab, sort_str, procs.total_processes, procs.total_groups
    )?;
    execute!(out, ResetColor)?;

    let body_rows = (rows as usize).saturating_sub(9);
    let scroll_offset = if selected >= body_rows && body_rows > 0 {
        selected - body_rows + 1
    } else {
        0
    };

    match view {
        ViewMode::Apps => {
            execute!(out, SetForegroundColor(Color::DarkGrey))?;
            write!(
                out,
                " {:<28} {:<6} {:>6} {:>8} {:>10}  {}\r\n",
                "APPLICATION", "TYPE", "PROCS", "CPU%", "MEMORY", "MAIN PID"
            )?;
            execute!(out, ResetColor)?;

            for (i, g) in procs
                .groups
                .iter()
                .enumerate()
                .skip(scroll_offset)
                .take(body_rows)
            {
                let is_sel = i == selected;
                if is_sel {
                    execute!(out, SetForegroundColor(Color::Black))?;
                    write!(out, ">")?;
                    execute!(out, SetForegroundColor(Color::Cyan))?;
                } else {
                    write!(out, " ")?;
                }

                let cat = match g.category {
                    ProcessCategory::App => "app",
                    ProcessCategory::Dev => "dev",
                    ProcessCategory::System => "sys",
                };

                write!(
                    out,
                    "{:<28} {:<6} {:>6} {:>7.1}% {:>10}  {}\r\n",
                    truncate(&g.name, 28),
                    cat,
                    g.process_count,
                    g.cpu_percent,
                    format_bytes(g.memory_bytes),
                    g.main_pid
                )?;
                if is_sel {
                    execute!(out, ResetColor)?;
                }
            }
        }
        ViewMode::Ports => {
            execute!(out, SetForegroundColor(Color::DarkGrey))?;
            write!(
                out,
                " {:<7} {:<10} {:<8} {:<20} {:<10} {}\r\n",
                "PORT", "BIND", "PID", "PROCESS", "MEMORY", "CWD / CMD"
            )?;
            execute!(out, ResetColor)?;

            for (i, p) in ports
                .iter()
                .enumerate()
                .skip(scroll_offset)
                .take(body_rows)
            {
                let is_sel = i == selected;
                if is_sel {
                    execute!(out, SetForegroundColor(Color::Cyan))?;
                    write!(out, ">")?;
                } else {
                    write!(out, " ")?;
                }
                let detail = p.cwd.as_deref().unwrap_or(&p.cmd);
                let detail_w = width.saturating_sub(62).max(16);
                write!(
                    out,
                    ":{:<6} {:<10} {:<8} {:<20} {:<10} {}\r\n",
                    p.port,
                    truncate(&p.address, 10),
                    p.pid,
                    truncate(p.app_name.as_deref().unwrap_or(&p.process_name), 20),
                    format_bytes(p.memory_bytes),
                    truncate(detail, detail_w)
                )?;
                if is_sel {
                    execute!(out, ResetColor)?;
                }
            }
        }
    }

    // Footer
    execute!(out, cursor::MoveTo(0, rows.saturating_sub(2)))?;
    if let Some(msg) = status_msg {
        execute!(out, SetForegroundColor(Color::Yellow))?;
        write!(out, " {msg}\r\n")?;
    } else {
        write!(out, "\r\n")?;
    }
    execute!(out, SetForegroundColor(Color::DarkGrey))?;
    write!(
        out,
        " [Tab] Switch View  [c/m/n] Sort  [j/k/↑↓] Move  [x] Term  [X] Force Kill  [r] Refresh  [q] Quit"
    )?;
    execute!(out, ResetColor)?;
    out.flush()
}
