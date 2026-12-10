import React, { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Activity,
  Coffee,
  HardDrive,
  Layers,
  Loader2,
  Lock,
  Network,
  Package,
  Pause,
  Play,
  ShieldCheck,
  Wrench,
} from "lucide-react";
import {
  AppGroup,
  DeleteProgressEvent,
  KillResult,
  PortEntry,
  ProcessSnapshot,
  SleepGuardStatus,
  SystemSnapshot,
  ToolboxState,
} from "./types";
import { formatBytes } from "./format";
import { OverviewTab } from "./components/OverviewTab";
import { ProcessesTab } from "./components/ProcessesTab";
import { PortsTab } from "./components/PortsTab";
import { DiskCleanTab } from "./components/DiskCleanTab";
import { AppsTab } from "./components/AppsTab";
import { ToolboxTab } from "./components/ToolboxTab";
import { OnboardingView } from "./components/OnboardingView";
import { ThemePicker } from "./components/ThemePicker";
import { MenuBarPicker } from "./components/MenuBarPicker";
import { ThemeId, applyTheme, loadSavedTheme } from "./themes";

type TabId = "overview" | "processes" | "ports" | "disk" | "apps" | "toolbox";

const HISTORY_LEN = 36;

export function App() {
  const [tab, setTab] = useState<TabId>("overview");
  const [paused, setPaused] = useState(false);
  const [windowVisible, setWindowVisible] = useState(true);
  const [theme, setTheme] = useState<ThemeId>(() => loadSavedTheme());

  useEffect(() => {
    applyTheme(theme);
  }, [theme]);

  // Pause all WebView polling timers when hidden to Menu Bar or occluded (0% background WebView CPU)
  useEffect(() => {
    const onDocVis = () => setWindowVisible(!document.hidden);
    document.addEventListener("visibilitychange", onDocVis);
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    listen<boolean>("macpulse-visibility", (ev) => {
      setWindowVisible(Boolean(ev.payload));
    })
      .then((fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      document.removeEventListener("visibilitychange", onDocVis);
      unlisten?.();
    };
  }, []);

  // Alfred-style First-Start Permissions gate
  const [hasFda, setHasFda] = useState<boolean | null>(null);
  const [showOnboarding, setShowOnboarding] = useState<boolean>(false);

  const checkFdaStatus = useCallback(async (): Promise<boolean> => {
    try {
      const ok = await invoke<boolean>("check_full_disk_access_cmd");
      setHasFda(ok);
      return ok;
    } catch {
      setHasFda(false);
      return false;
    }
  }, []);

  useEffect(() => {
    checkFdaStatus().then((ok) => {
      const skipped = localStorage.getItem("macpulse_onboarding_skipped") === "1";
      if (!ok && !skipped) {
        setShowOnboarding(true);
      }
    });
  }, [checkFdaStatus]);

  const [systemSnap, setSystemSnap] = useState<SystemSnapshot | null>(null);
  const [cpuHistory, setCpuHistory] = useState<number[]>([]);
  const [memHistory, setMemHistory] = useState<number[]>([]);
  const [rxHistory, setRxHistory] = useState<number[]>([]);

  const [procSnap, setProcSnap] = useState<ProcessSnapshot | null>(null);
  const [procSort, setProcSort] = useState<"cpu" | "memory" | "count" | "name">("cpu");
  const [procFilter, setProcFilter] = useState("");

  const [ports, setPorts] = useState<PortEntry[]>([]);
  const [portFilter, setPortFilter] = useState("");

  const [sleepGuard, setSleepGuard] = useState<SleepGuardStatus | null>(null);
  const [lidActive, setLidActive] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const [deleteProgress, setDeleteProgress] = useState<DeleteProgressEvent | null>(null);

  // Global real-time deletion progress listener (covers Trash, Permanent Delete, Empty Trash, App Uninstall)
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    let hideTimer: ReturnType<typeof setTimeout> | null = null;
    listen<DeleteProgressEvent>("macpulse-delete-progress", (ev) => {
      const p = ev.payload;
      if (hideTimer) {
        clearTimeout(hideTimer);
        hideTimer = null;
      }
      setDeleteProgress(p);
      if (p.done) {
        hideTimer = setTimeout(() => setDeleteProgress(null), 1500);
      }
    })
      .then((fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      unlisten?.();
      if (hideTimer) clearTimeout(hideTimer);
    };
  }, []);

  const showToast = useCallback((msg: string) => {
    setToast(msg);
  }, []);

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 2800);
    return () => clearTimeout(t);
  }, [toast]);

  const fetchSystem = useCallback(async () => {
    try {
      const [snap, sg] = await Promise.all([
        invoke<SystemSnapshot>("get_system_snapshot"),
        invoke<SleepGuardStatus>("get_sleep_guard_status"),
      ]);
      setSystemSnap(snap);
      setSleepGuard(sg);
      setCpuHistory((h) => [...h.slice(-(HISTORY_LEN - 1)), snap.cpu.total_usage]);
      setMemHistory((h) => [...h.slice(-(HISTORY_LEN - 1)), snap.memory.used_percent]);
      setRxHistory((h) => [...h.slice(-(HISTORY_LEN - 1)), snap.network.rx_bytes_per_sec]);
    } catch (err) {
      console.error("Failed to fetch system snapshot:", err);
    }
  }, []);

  const fetchProcesses = useCallback(async () => {
    try {
      const snap = await invoke<ProcessSnapshot>("get_process_snapshot", {
        sort: procSort,
        filter: procFilter.trim() || null,
      });
      setProcSnap(snap);
    } catch (err) {
      console.error("Failed to fetch processes:", err);
    }
  }, [procSort, procFilter]);

  const fetchPorts = useCallback(async () => {
    try {
      const list = await invoke<PortEntry[]>("get_listening_ports", {
        filter: portFilter.trim() || null,
      });
      setPorts(list);
    } catch (err) {
      console.error("Failed to fetch ports:", err);
    }
  }, [portFilter]);

  // One-time mount load (avoids re-firing toolbox subprocesses & fetchSystem on portFilter keystrokes)
  useEffect(() => {
    invoke<PortEntry[]>("get_listening_ports", { filter: null })
      .then((list) => setPorts(list))
      .catch(() => {});
    invoke<ToolboxState>("get_toolbox_state_cmd")
      .then((s) => setLidActive(s.lid_sleep_disabled))
      .catch(() => {});
  }, []);

  // Poll system metrics every 1.5s only while window is visible and unpaused
  useEffect(() => {
    if (paused || !windowVisible) return;
    fetchSystem();
    const id = setInterval(fetchSystem, 1500);
    return () => clearInterval(id);
  }, [paused, windowVisible, fetchSystem]);

  // Poll active tab data only while visible and unpaused
  useEffect(() => {
    if (!windowVisible) return;
    if (tab === "processes") {
      fetchProcesses();
      if (paused) return;
      const id = setInterval(fetchProcesses, 2000);
      return () => clearInterval(id);
    }
    if (tab === "ports") {
      fetchPorts();
      if (paused) return;
      const id = setInterval(fetchPorts, 3000);
      return () => clearInterval(id);
    }
  }, [tab, paused, windowVisible, fetchProcesses, fetchPorts]);

  const handleToggleSleepGuard = async (durationSecs: number | null) => {
    try {
      const status = await invoke<SleepGuardStatus>("toggle_sleep_guard", {
        durationSecs,
      });
      setSleepGuard(status);
      showToast(status.active ? "Sleep Guard enabled" : "Sleep Guard disabled");
    } catch (err) {
      showToast(`Sleep Guard error: ${String(err)}`);
    }
  };

  const handleFreezeGroup = async (group: AppGroup, freeze: boolean) => {
    try {
      const results = await invoke<KillResult[]>("freeze_or_thaw_pids_cmd", {
        pids: group.pids,
        freeze,
        groupName: group.name,
      });
      const ok = results.filter((r) => r.success).length;
      showToast(
        freeze
          ? `❄️ 已冻结 ${group.name} (${ok}/${results.length} 进程 · CPU 已归零，保留现场)`
          : `☀️ 已恢复 ${group.name} (${ok}/${results.length} 进程)`
      );
      setTimeout(fetchProcesses, 300);
    } catch (err) {
      showToast(String(err));
    }
  };

  const handleFreezePid = async (pid: number, name: string, freeze: boolean) => {
    try {
      const res = await invoke<KillResult>("freeze_or_thaw_pid_cmd", {
        pid,
        freeze,
        processName: name,
      });
      if (res.success) {
        showToast(
          freeze ? `❄️ 已冻结 ${name} (PID ${pid})` : `☀️ 已恢复 ${name} (PID ${pid})`
        );
        setTimeout(fetchProcesses, 300);
      } else {
        showToast(`操作失败: ${res.error ?? "Permission denied"}`);
      }
    } catch (err) {
      showToast(String(err));
    }
  };

  const handleKillGroup = async (group: AppGroup, force: boolean) => {
    try {
      const results = await invoke<KillResult[]>("kill_pids", {
        pids: group.pids,
        force,
      });
      const ok = results.filter((r) => r.success).length;
      showToast(
        `${force ? "Force killed" : "Terminated"} ${group.name} (${ok}/${results.length})`
      );
      setTimeout(fetchProcesses, 350);
    } catch (err) {
      showToast(`Error: ${String(err)}`);
    }
  };

  const handleKillPid = async (pid: number, name: string, force: boolean) => {
    try {
      const res = await invoke<KillResult>("kill_pid", { pid, force });
      if (res.success) {
        showToast(`${force ? "Force killed" : "Terminated"} ${name} (PID ${pid})`);
        setTimeout(fetchProcesses, 350);
      } else {
        showToast(`Failed to kill PID ${pid}: ${res.error ?? "Permission denied"}`);
      }
    } catch (err) {
      showToast(`Error: ${String(err)}`);
    }
  };

  const handleKillPort = async (port: PortEntry, force: boolean) => {
    try {
      const res = await invoke<KillResult[]>("kill_port", {
        port: port.port,
        force,
      });
      const ok = res.filter((r) => r.success).length;
      showToast(
        `${force ? "Force killed" : "Stopped"} :${port.port} (${ok}/${res.length} PIDs)`
      );
      setTimeout(fetchPorts, 350);
    } catch (err) {
      showToast(`Failed to kill :${port.port}: ${String(err)}`);
    }
  };

  const handleOpenUrl = async (url: string) => {
    try {
      await invoke("open_url", { url });
    } catch (err) {
      showToast(`Could not open URL: ${String(err)}`);
    }
  };

  const handleRevealPath = async (path: string) => {
    try {
      await invoke("reveal_in_finder", { path });
    } catch (err) {
      showToast(`Could not reveal path: ${String(err)}`);
    }
  };

  const handleCopyText = async (text: string, label: string) => {
    try {
      await navigator.clipboard.writeText(text);
      showToast(`Copied ${label}`);
    } catch {
      showToast("Clipboard unavailable");
    }
  };

  const devPortsCount = ports.filter((p) => p.is_dev).length;

  const navItems: {
    id: TabId;
    label: string;
    icon: React.FC<{ className?: string }>;
    badge?: string;
  }[] = [
    { id: "overview", label: "Overview", icon: Activity },
    {
      id: "processes",
      label: "Processes",
      icon: Layers,
      badge: procSnap ? String(procSnap.total_groups) : undefined,
    },
    {
      id: "ports",
      label: "Ports & Net",
      icon: Network,
      badge: devPortsCount > 0 ? String(devPortsCount) : undefined,
    },
    { id: "disk", label: "Disk & Clean", icon: HardDrive },
    { id: "apps", label: "Apps & 自启", icon: Package },
    {
      id: "toolbox",
      label: "Toolbox 工具箱",
      icon: Wrench,
      badge: lidActive ? "⚡" : undefined,
    },
  ];

  if (hasFda === null) {
    return <div className="h-screen w-screen bg-[#0b0e14]" />;
  }

  if (showOnboarding) {
    return (
      <>
        <OnboardingView
          hasFda={hasFda}
          onRefreshFda={checkFdaStatus}
          onContinue={() => {
            localStorage.removeItem("macpulse_onboarding_skipped");
            setShowOnboarding(false);
          }}
          onSkip={() => {
            localStorage.setItem("macpulse_onboarding_skipped", "1");
            setShowOnboarding(false);
          }}
          onToast={showToast}
        />
        {toast && (
          <div className="fixed bottom-4 right-5 z-50 px-3.5 py-2 rounded-xl bg-slate-900/95 border border-cyan-500/30 text-xs text-slate-100 shadow-lg backdrop-blur">
            {toast}
          </div>
        )}
      </>
    );
  }

  return (
    <div className="mp-shell h-screen w-screen flex text-slate-100 overflow-hidden">
      {/* Sidebar */}
      <aside className="mp-sidebar w-52 shrink-0 border-r border-white/[0.06] flex flex-col">
        {/* macOS traffic lights drag spacer */}
        <div
          data-tauri-drag-region
          className="drag-region h-11 flex items-center justify-end px-3"
        >
          <span className="pointer-events-none text-[10px] font-mono uppercase tracking-wider text-slate-500">
            v0.4
          </span>
        </div>

        <div className="px-3 pb-3 flex items-center gap-2">
          <div className="w-7 h-7 rounded-lg bg-gradient-to-br from-cyan-400/20 to-indigo-500/30 border border-cyan-400/30 flex items-center justify-center">
            <Activity className="w-4 h-4 text-cyan-300" />
          </div>
          <div>
            <div className="text-sm font-semibold tracking-tight text-white leading-none">
              MacPulse
            </div>
            <div className="text-[10px] text-slate-500 mt-0.5 truncate max-w-[125px]">
              {systemSnap?.host.chip_name ?? "Apple Silicon"}
            </div>
          </div>
        </div>

        <nav className="px-2 flex-1 space-y-0.5">
          {navItems.map((item) => {
            const Icon = item.icon;
            const active = tab === item.id;
            return (
              <button
                key={item.id}
                onClick={() => setTab(item.id)}
                className={`w-full flex items-center justify-between px-2.5 py-2 rounded-lg text-xs transition cursor-pointer ${
                  active
                    ? "bg-white/[0.09] text-white font-medium"
                    : "text-slate-400 hover:text-slate-100 hover:bg-white/[0.04]"
                }`}
              >
                <span className="flex items-center gap-2.5">
                  <Icon
                    className={`w-4 h-4 ${
                      active ? "text-cyan-400" : "text-slate-400"
                    }`}
                  />
                  {item.label}
                </span>
                {item.badge ? (
                  <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-white/[0.07] text-slate-300">
                    {item.badge}
                  </span>
                ) : null}
              </button>
            );
          })}
        </nav>

        {/* Bottom quick status + Permission status button */}
        <div className="p-2.5 border-t border-white/[0.06] space-y-2">
          <button
            onClick={() => setShowOnboarding(true)}
            className={`w-full flex items-center justify-between px-2.5 py-1.5 rounded-lg text-[11px] border transition cursor-pointer ${
              hasFda
                ? "bg-emerald-500/[0.07] border-emerald-500/20 text-emerald-300 hover:bg-emerald-500/15"
                : "bg-amber-500/[0.08] border-amber-500/25 text-amber-200 hover:bg-amber-500/15"
            }`}
          >
            <span className="flex items-center gap-1.5">
              {hasFda ? (
                <ShieldCheck className="w-3.5 h-3.5 shrink-0" />
              ) : (
                <Lock className="w-3.5 h-3.5 shrink-0" />
              )}
              {hasFda ? "磁盘权限已授权" : "授权完全磁盘访问"}
            </span>
          </button>

          <div className="px-1 text-[11px] text-slate-500 flex items-center justify-between">
            <span className="flex items-center gap-1.5">
              <span
                className={`w-2 h-2 rounded-full ${
                  paused ? "bg-amber-400" : "bg-emerald-400 animate-pulse"
                }`}
              />
              {paused ? "Paused" : "Live"}
            </span>
            <span className="font-mono text-[10px]">Rust Core</span>
          </div>
        </div>
      </aside>

      {/* Main Content Area */}
      <main className="flex-1 flex flex-col min-w-0">
        {/* Top Bar (draggable for macOS Overlay titlebar) */}
        <header
          data-tauri-drag-region
          className="mp-header drag-region relative z-40 h-12 shrink-0 border-b border-white/[0.06] px-5 flex items-center justify-between backdrop-blur"
        >
          <div className="pointer-events-none flex items-center gap-2.5">
            <h1 className="text-sm font-semibold text-white capitalize">
              {navItems.find((n) => n.id === tab)?.label}
            </h1>
            {systemSnap && (
              <span className="text-[11px] font-mono text-slate-500 hidden sm:inline">
                {systemSnap.host.hostname} · macOS {systemSnap.host.os_version}
              </span>
            )}
          </div>

          <div className="no-drag flex items-center gap-2">
            <MenuBarPicker systemSnap={systemSnap} onToast={showToast} />
            <ThemePicker theme={theme} onChange={setTheme} />

            <button
              onClick={() => handleToggleSleepGuard(null)}
              title="Toggle Sleep Guard (caffeinate)"
              className={`flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs border transition cursor-pointer ${
                sleepGuard?.active
                  ? "bg-amber-500/15 text-amber-200 border-amber-500/40"
                  : "bg-white/[0.04] text-slate-400 border-white/[0.07] hover:text-slate-200"
              }`}
            >
              <Coffee className="w-3.5 h-3.5" />
              {sleepGuard?.active ? "Awake" : "Sleep Guard"}
            </button>

            <button
              onClick={() => setPaused((p) => !p)}
              title={paused ? "Resume live updates" : "Pause live updates"}
              className="flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs bg-white/[0.04] hover:bg-white/[0.09] border border-white/[0.07] text-slate-300 transition cursor-pointer"
            >
              {paused ? <Play className="w-3.5 h-3.5 text-emerald-400" /> : <Pause className="w-3.5 h-3.5" />}
              {paused ? "Resume" : "Pause"}
            </button>
          </div>
        </header>

        {/* Tab Viewport */}
        <div className="flex-1 min-h-0 p-5 overflow-y-auto relative z-0">
          {tab === "overview" && (
            <OverviewTab
              snapshot={systemSnap}
              cpuHistory={cpuHistory}
              memHistory={memHistory}
              rxHistory={rxHistory}
              sleepGuard={sleepGuard}
              onToggleSleepGuard={handleToggleSleepGuard}
              devPortsCount={devPortsCount}
              totalPortsCount={ports.length}
              onJumpToPorts={() => setTab("ports")}
            />
          )}
          {tab === "processes" && (
            <ProcessesTab
              snapshot={procSnap}
              sort={procSort}
              onSortChange={setProcSort}
              filter={procFilter}
              onFilterChange={setProcFilter}
              onFreezeGroup={handleFreezeGroup}
              onFreezePid={handleFreezePid}
              onKillGroup={handleKillGroup}
              onKillPid={handleKillPid}
              onRevealPath={handleRevealPath}
            />
          )}
          {tab === "ports" && (
            <PortsTab
              ports={ports}
              active={!paused && windowVisible}
              filter={portFilter}
              onFilterChange={setPortFilter}
              onRefresh={fetchPorts}
              onKillPort={handleKillPort}
              onKillPid={handleKillPid}
              onOpenUrl={handleOpenUrl}
              onRevealPath={handleRevealPath}
              onCopyText={handleCopyText}
            />
          )}
          {tab === "disk" && (
            <DiskCleanTab onRevealPath={handleRevealPath} onToast={showToast} />
          )}
          {tab === "apps" && (
            <AppsTab onRevealPath={handleRevealPath} onToast={showToast} />
          )}
          {tab === "toolbox" && (
            <ToolboxTab
              systemSnap={systemSnap}
              sleepGuard={sleepGuard}
              onToggleSleepGuard={handleToggleSleepGuard}
              onRevealPath={handleRevealPath}
              onToast={showToast}
              onLidStateChange={setLidActive}
              onFreezePid={handleFreezePid}
              onKillPid={handleKillPid}
              onCopyText={handleCopyText}
            />
          )}

          {/* Global Real-Time Deletion Progress Floating Bar */}
          {deleteProgress && deleteProgress.total > 0 && (
            <div
              style={{ backgroundColor: "var(--mp-popover)" }}
              className="fixed bottom-4 left-1/2 -translate-x-1/2 z-50 w-[420px] max-w-[90vw] rounded-2xl border border-cyan-500/40 shadow-2xl px-4 py-3 space-y-2"
            >
              <div className="flex items-center justify-between gap-2 text-xs">
                <span className="flex items-center gap-2 font-semibold text-white">
                  {deleteProgress.done ? (
                    <span className="text-emerald-400">✓</span>
                  ) : (
                    <Loader2 className="w-3.5 h-3.5 text-cyan-400 animate-spin" />
                  )}
                  {deleteProgress.label}
                </span>
                <span className="font-mono text-[11px] text-cyan-300 tabular-nums">
                  {deleteProgress.current} / {deleteProgress.total} (
                  {Math.min(
                    100,
                    Math.round((deleteProgress.current / Math.max(1, deleteProgress.total)) * 100)
                  )}
                  %)
                </span>
              </div>

              <div className="w-full h-1.5 rounded-full bg-white/[0.08] overflow-hidden">
                <div
                  className={`h-full rounded-full transition-all duration-150 ${
                    deleteProgress.done ? "bg-emerald-400" : "bg-cyan-400"
                  }`}
                  style={{
                    width: `${Math.min(
                      100,
                      Math.round((deleteProgress.current / Math.max(1, deleteProgress.total)) * 100)
                    )}%`,
                  }}
                />
              </div>

              <div className="flex items-center justify-between gap-2 text-[11px] text-slate-400">
                <span className="truncate font-mono">
                  {deleteProgress.done
                    ? `成功 ${deleteProgress.succeeded} 项${
                        deleteProgress.failed > 0 ? ` · 失败 ${deleteProgress.failed} 项` : ""
                      }`
                    : deleteProgress.current_name || deleteProgress.current_path}
                </span>
                <span className="font-mono text-emerald-300 shrink-0 tabular-nums">
                  已释放 {formatBytes(deleteProgress.reclaimed_bytes)}
                </span>
              </div>
            </div>
          )}

          {/* Toast */}
          {toast && (
            <div className="fixed bottom-4 right-5 z-50 px-3.5 py-2 rounded-xl bg-slate-900/95 border border-cyan-500/30 text-xs text-slate-100 shadow-lg backdrop-blur">
              {toast}
            </div>
          )}
        </div>
      </main>
    </div>
  );
}

export default App;
