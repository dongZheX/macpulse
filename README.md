<div align="center">

# ⚡ MacPulse

**A ~3 MB Rust-powered macOS system monitor, process freezer, System Data X-Ray, AI/zombie build radar, deep app uninstaller & developer console — with a 1 MB CLI and built-in MCP Server.**

*First Rust macOS utility suite with Native GUI + Menu Bar + CLI/TUI + AI Agent MCP Server.*

[![Release](https://img.shields.io/github/v/release/dongZheX/macpulse?style=flat-square&color=06b6d4)](https://github.com/dongZheX/macpulse/releases/latest)
[![Size](https://img.shields.io/badge/macOS_.app-~3.3_MiB-06b6d4?style=flat-square)](#why-macpulse)
[![CLI](https://img.shields.io/badge/CLI_+_MCP-1.0_MB-10b981?style=flat-square)](#cli-companion--mcp-server)
[![Rust](https://img.shields.io/badge/Core-100%25_Rust-f97316?style=flat-square)](#architecture)
[![Apple Silicon](https://img.shields.io/badge/Apple_Silicon-Native-6366f1?style=flat-square)](#)
[![License](https://img.shields.io/badge/License-MIT-slate?style=flat-square)](#license)

**English** | [简体中文](./README_ZH.md)

<br />

<img src="./docs/screenshots/overview.png" alt="MacPulse Overview Dashboard on Apple M3" width="880" />

</div>

---

## Why MacPulse?

Mac power users and developers typically install half a dozen separate apps—many of them $40+/yr subscriptions or 300 MB Electron wrappers—just to monitor Apple Silicon cores, kill a stuck port, reclaim `node_modules` / cache bloat, uninstall apps cleanly, and keep a MacBook awake with the lid closed.

**MacPulse** combines them into **one shared Rust engine (`macpulse-core`)** powering both a **3.09 MiB native macOS desktop + menu bar app** (Tauri v2 + macOS WKWebView) and an **840 KB single-binary CLI**.

| Capability | Typical Mac Stack | MacPulse |
| :--- | :--- | :--- |
| System & P/E Core Monitor | Activity Monitor / iStat Menus ($12+) | Built-in + Menu Bar (`CPU% · MEM%`) |
| App-Grouped Task Manager & Freezer | Activity Monitor / App Tamer ($15) | Auto-grouped `.app` tree + **1-click Freeze (`SIGSTOP`) / Thaw (`SIGCONT`)** |
| Dev Port & Outbound Monitor | `lsof` + Little Snitch ($45) | Dedicated Ports & Outbound tab + `macpulse kill -p 3000` |
| System Data X-Ray & APFS Cleaner | CleanMyMac ($40/yr) + DaisyDisk ($10) | **`macpulse xray` (APFS snapshots, IM bloat, VMs)** + `getattrlistbulk` cleaner |
| AI Models & Zombie Build Radar | `npkill` + `cargo-sweep` + manual | **Unified Ollama/HF/LM Studio + dormant `node_modules`/`target`/`.venv` radar** |
| Sleep Blocker & Battery Detective | `pmset -g assertions/log` by hand | **Pinpoints apps blocking sleep + overnight DarkWake timeline** |
| Deep App Uninstaller & Startup | Pearcleaner / AppCleaner | 17-path leftover scan + Orphan Hunter + LaunchAgents manager |
| AI Agent Integration | None | **Built-in stdio MCP Server (`macpulse mcp`, 10 tools)** |
| **Footprint** | **~800 MB+ across 7+ paid apps** | **~3.3 MiB `.app` · 1.0 MB CLI · 0.1% idle CPU · $0 · MIT** |

---

## Real-World Benchmarks (Apple M3, macOS)

| Metric | Measured Result |
| :--- | :--- |
| Native `.app` bundle size | **3.09 MiB** (no Chromium / no Electron) |
| Stripped CLI binary size (`opt-level="z"`, LTO) | **840 KB** |
| Cold full-home scan (**1,203,083 files**) | **7.20 s** (~167k files/sec via `getattrlistbulk(2)` + 64-shard Rayon) |
| Cached reload in desktop UI | **< 20 ms** (Everything-style local index cache) |
| Orphaned app leftover scan (`~/Library`) | **0.41 s** |
| Installed apps scan (59 apps, 27.4 GB) | **1.50 s** (with Mach-O `Apple Silicon / Universal / Intel` detection) |

---

## Key Features

### 1. Live System Overview & Menu Bar Companion
- Real-time Apple Silicon **P-Core / E-Core** activity bars, CPU load average, **macOS Unified Memory Pressure** (`Nominal / Warn / Critical` via `kern.memorystatus_vm_pressure_level`), swap usage, network Rx/Tx sparklines, and APFS storage bar.
- Closing the window docks cleanly to the **macOS Menu Bar** with live `CPU% · MEM%` readout and `☕` / `⚡` awake indicators.

### 2. App-Grouped Process Manager & 1-Click Process Freeze (`SIGSTOP` / `SIGCONT`)
- Automatically collapses fragmented helper processes (e.g., 41 browser/renderer helpers) under their outermost `.app` bundle.
- **❄️ 1-Click Process Freeze / Thaw**: Pause runaway apps or heavy IDEs at **0.0% CPU** via POSIX `SIGSTOP` without killing them or losing open tabs/state, and seamlessly resume with `SIGCONT` (with built-in guardrails against freezing core macOS services like `WindowServer` / `Finder`).
- Expand any app group to inspect child PIDs, command lines, CPU%, and RSS memory; send graceful `SIGTERM` or `SIGKILL` to any PID or entire app tree.

### 3. Developer Port Console
- Lists all listening TCP sockets enriched with PID, app/process name, RAM, **working directory (`cwd`)**, and command line.
- Highlights developer runtimes (`node`, `python`, `cargo`, `vite`, `postgres`, `redis`, `jupyter`, etc.) with one-click **Open in Browser**, **Reveal Project Folder**, and **Kill Port**.

### 4. High-Speed APFS Disk & Smart File Cleaner
Powered by macOS's native **`getattrlistbulk(2)`** bulk syscall (zero per-file `lstat()` overhead, APFS physical block accounting, hardlink deduplication):
- **System Data X-Ray (`macpulse xray`)**: Decodes macOS's mysterious 100 GB+ *"System Data"* storage bar into concrete culprits — APFS local Time Machine snapshots (with 1-click safe thinning), WeChat/QQ/Telegram/Feishu/Slack container media bloat, Docker/OrbStack/Xcode Simulator VMs, iOS backups, and heavy sandboxed containers.
- **AI Models & Zombie Build Radar (`macpulse radar`)**: Scans developer workspaces for dormant build artifacts (`node_modules`, Rust `target`, `.venv`, `Pods`, `.next`, `.gradle`) ranked by size and days since last git/source activity (never touching source code), plus local AI weights across Ollama, HuggingFace Hub, LM Studio, Whisper, and MLX.
- **Dev & Cache Cleaner**: 3-tier safety labels (`Safe` / `Caution` / `Review`) with plain-language impact explanations, plus an **inline Drill-Down Inspector** so you can inspect inside any cache folder and clean individual subfolders instead of guessing.
- **By File Type**: Single-pass categorization into 9 buckets (Installers `.dmg/.pkg`, Archives, Media, Photos, Docs, Logs & Datasets, ML Models & Images, Binaries, Other) with whole-category batch cleanup.
- **Large Files & Dormant Filter**: Instant 0 ms filtering by size (`50 / 100 / 500 MB`) and untouched age (`30d+ / 90d+ / 1y+`).
- **Tiny-File Fragmentation Hotspots**: Pinpoints directories cluttered with thousands of tiny files (`≤ 64 KB`) slowing down Spotlight and backups.
- **APFS Explorer**: Interactive proportional Treemap with click-to-drill-down breadcrumbs.
- **Finder-Grade Multi-Selection**: Supports **Drag-to-Paint** checkboxes (hold & sweep), **`Shift + Click`** range selection, **Invert Selection**, keyword search, **Move to Trash**, **Permanent Delete** (2-click confirmed), and **Empty Trash**.

### 5. Deep App Uninstaller (Pearcleaner + Geek Uninstaller Inspired)
- Detects **Apple Silicon / Universal / Intel** architecture directly from Mach-O headers (zero subprocess calls) and live running status.
- Scans **17** `~/Library/*` and `/Library/*` leftover paths (`Application Support`, `Caches`, `Preferences`, `ByHost`, `Containers`, `Group Containers`, `Logs`, `Saved Application State`, `HTTPStorages`, `WebKit`, `Cookies`, `LaunchAgents`, etc.).
- Supports **Auto-Quit / Force-Quit Uninstall**, **App Reset** (keep the app, wipe only its caches & settings), and an **Orphaned Leftover Hunter** to find folders left behind by apps you already deleted.

### 6. macOS Toolbox, Sleep & Battery Detective & 5 Handcrafted Themes
- **🌙 Sleep Blocker & Overnight Wake Detective (`macpulse sleep-audit`)**: Parses `pmset -g assertions` to name the exact app/PID blocking macOS sleep right now (with 1-click Freeze or Terminate), plus streams `pmset -g log` to summarize overnight `DarkWake` counts and top wake culprits (Wi-Fi/BT, RTC, TCPKeepAlive).
- **⚡ Closed-Lid Awake (`pmset -a disablesleep`)**: Keep downloads, SSH sessions, or local builds running with the MacBook lid closed (with native Touch ID / admin prompt and persistent `⚡` safety reminder in the menu bar).
- **Sleep Guard (`caffeinate`)**, **Display Sleep Now**, **Toggle Hidden Dotfiles**, **Presentation Mode (Hide Desktop Icons)**, **Screenshot Format (`PNG / JPG / WEBP`) & Shadow Toggle**, **Flush DNS**, and **Clear Clipboard**.
- **5 Built-in Themes**: Obsidian Dark, Pure Light (macOS Light Mode), Nordic Frost, Hacker Emerald, and Studio Warm Amber.
- **Alfred-Style First-Start Permissions**: Guides you once to grant Full Disk Access so macOS never spams per-folder permission popups again.

---

## CLI Companion & MCP Server

Every core capability is available from the terminal with human-readable tables, `--json` output, and a **native Model Context Protocol (MCP) server** (`macpulse mcp`):

```bash
macpulse                       # System vitals summary (CPU, memory pressure, disk, net, ports)
macpulse top                   # Interactive live terminal dashboard (Tab: Apps/Ports, x/X: Kill)
macpulse ps --sort mem         # App-grouped process tree (--expand for child processes)
macpulse freeze Chrome         # Freeze app/PID (SIGSTOP -> 0% CPU, keeps open state)
macpulse thaw Chrome           # Resume frozen app/PID (SIGCONT)
macpulse ports --dev           # Developer listening ports & project working directories
macpulse kill -p 3000          # Free port 3000 instantly (-f for SIGKILL)
macpulse xray                  # System Data X-Ray (APFS snapshots, IM containers, VMs, caches)
macpulse radar --stale-days 14 # AI models (Ollama/HF/LM Studio) & zombie project builds
macpulse sleep-audit           # Active sleep-blocking apps + recent DarkWake timeline
macpulse mcp                   # Built-in stdio MCP Server for Claude/Cursor/Antigravity (10 tools)
macpulse disk ~                # Parallel APFS disk usage breakdown
macpulse types ~               # Single-pass file-type breakdown (getattrlistbulk)
macpulse clean                 # Smart cache & artifact preview (--apply to move safe items to Trash)
macpulse large ~ --min-mb 100  # Largest individual files (--older-days 90)
macpulse tiny ~                # Fragmented tiny-file hotspot directories
macpulse dupes ~ --min-mb 5    # 3-stage ultra-fast duplicate file finder
macpulse apps                  # Installed macOS apps with size, version, and bundle ID
macpulse uninstall "Zotero"    # Inspect app + all ~/Library leftovers (--apply to Trash)
macpulse orphans               # Find orphaned ~/Library leftovers from already-deleted apps
macpulse startup --orphans     # List LaunchAgents/LaunchDaemons & highlight dead orphan agents
macpulse outbound              # Active outbound TCP connections per application
macpulse awake -m 60           # Keep Mac awake for 60 minutes
macpulse lid status|on|off     # Closed-lid awake toggle
macpulse gui                   # Open /Applications/MacPulse.app
macpulse status --json         # Machine-readable JSON output (works on all commands)
```

### AI Agent MCP Configuration (Claude Desktop / Cursor / Windsurf / Antigravity)

```json
{
  "mcpServers": {
    "macpulse": {
      "command": "macpulse",
      "args": ["mcp"]
    }
  }
}
```

---

## Architecture

```text
macpulse/
├── crates/
│   ├── macpulse-core/     # Pure Rust engine (zero UI dependencies)
│   │   ├── fastwalk.rs    # macOS getattrlistbulk(2) bulk APFS reader
│   │   ├── disk.rs        # Single-pass categorizer, Treemap, smart cleaner, Trash guardrails
│   │   ├── apps.rs        # Mach-O arch detection, 17-path leftover scanner, Orphan Hunter
│   │   ├── process.rs     # Outermost .app bundle grouping & POSIX signaling
│   │   ├── ports.rs       # Listening TCP socket + cwd enrichment
│   │   ├── system.rs      # Apple Silicon P/E cores, memory pressure, net, battery
│   │   └── tools.rs       # Closed-lid pmset, Finder/Screenshot toggles, DNS flush
│   └── macpulse-cli/      # 840 KB single-binary CLI + live TUI (`macpulse top`)
└── app/                   # 3.09 MiB Tauri v2 desktop + menu bar app (React + Tailwind v4)
```

---

## Build from Source

**Requirements**: macOS (Apple Silicon or Intel), Rust toolchain (`cargo`), Node.js + `pnpm`.

```bash
# 1. Clone repository
git clone https://github.com/dongZheX/macpulse.git
cd macpulse

# 2. Build & install the 889 KB CLI globally
cargo install --path crates/macpulse-cli

# 3. Build the 3.16 MiB native macOS app
cd app
pnpm install
pnpm tauri build --bundles app

# 4. Install to /Applications
cp -R src-tauri/target/release/bundle/macos/MacPulse.app /Applications/MacPulse.app
open -a /Applications/MacPulse.app
```

---

## Safety & Privacy

- **100% Local & Zero Telemetry**: MacPulse makes zero outbound network requests.
- **Trash-First by Default**: Deletions use macOS native `/usr/bin/trash` (supporting Finder *Put Back*). Permanent deletion requires explicit two-click confirmation and enforces strict canonical-path guardrails that refuse `/`, `/System`, `$HOME`, and top-level user folders (`Desktop`, `Documents`, `Downloads`, `Library`, `.ssh`).
- **Official macOS Authorization**: Privileged actions (`pmset disablesleep`, DNS flush) always invoke the native macOS Touch ID / admin prompt.

---

## License

MIT © MacPulse Contributors
