import React, { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Check,
  Copy,
  Flame,
  FolderOpen,
  Ghost,
  Loader2,
  Minus,
  Package,
  Power,
  RefreshCw,
  Rocket,
  RotateCcw,
  Search,
  ShieldAlert,
  Skull,
  SlidersHorizontal,
  Trash2,
} from "lucide-react";
import {
  AppUninstallPlan,
  InstalledApp,
  InstalledAppsResult,
  OrphanScanResult,
  StartupItem,
  StartupScanResult,
  UninstallItemResult,
} from "../types";
import { formatBytes } from "../format";
import { useSmartSelection } from "../hooks/useSmartSelection";
import { SortDir, SortHeader, nextSortState } from "./SortHeader";

interface AppsTabProps {
  onRevealPath: (path: string) => void;
  onToast: (msg: string) => void;
}

type AppsMode = "installed" | "orphans" | "startup";
type AppSort = "size" | "name" | "recent";

export const AppsTab: React.FC<AppsTabProps> = ({ onRevealPath, onToast }) => {
  const [mode, setMode] = useState<AppsMode>("installed");

  // Installed apps state
  const [appsData, setAppsData] = useState<InstalledAppsResult | null>(null);
  const [appIcons, setAppIcons] = useState<Record<string, string>>({});
  const [loadingList, setLoadingList] = useState(false);
  const [filter, setFilter] = useState("");
  const [sort, setSort] = useState<AppSort>("size");
  const [appSortDir, setAppSortDir] = useState<SortDir>("desc");

  const handleAppSort = (col: AppSort) => {
    const next = nextSortState(sort, appSortDir, col, (k) => (k === "size" ? "desc" : "asc"));
    setSort(next.key);
    setAppSortDir(next.dir);
  };

  // Active uninstall plan state
  const [activeApp, setActiveApp] = useState<InstalledApp | null>(null);
  const [plan, setPlan] = useState<AppUninstallPlan | null>(null);
  const [loadingPlan, setLoadingPlan] = useState(false);
  const [checkedPaths, setCheckedPaths] = useState<Record<string, boolean>>({});
  const [uninstalling, setUninstalling] = useState(false);
  const [confirmKey, setConfirmKey] = useState<string | null>(null);

  useEffect(() => {
    if (!confirmKey) return;
    const t = setTimeout(() => setConfirmKey(null), 4000);
    return () => clearTimeout(t);
  }, [confirmKey]);

  // Orphaned leftovers state (Pearcleaner style)
  const [orphans, setOrphans] = useState<OrphanScanResult | null>(null);
  const [loadingOrphans, setLoadingOrphans] = useState(false);
  const [orphanSearch, setOrphanSearch] = useState("");
  const [orphanSortKey, setOrphanSortKey] = useState<"name" | "kind" | "stale" | "size">("size");
  const [orphanSortDir, setOrphanSortDir] = useState<SortDir>("desc");

  const handleOrphanSort = (col: "name" | "kind" | "stale" | "size") => {
    const next = nextSortState(orphanSortKey, orphanSortDir, col, (k) =>
      k === "size" || k === "stale" ? "desc" : "asc"
    );
    setOrphanSortKey(next.key);
    setOrphanSortDir(next.dir);
  };

  const visibleOrphans = useMemo(() => {
    const list = orphans?.items ?? [];
    const q = orphanSearch.trim().toLowerCase();
    const filtered = q
      ? list.filter((o) => o.name.toLowerCase().includes(q) || o.path.toLowerCase().includes(q))
      : list;
    const m = orphanSortDir === "asc" ? 1 : -1;
    return [...filtered].sort((a, b) => {
      switch (orphanSortKey) {
        case "name":
          return a.name.localeCompare(b.name) * m;
        case "kind":
          return a.kind.localeCompare(b.kind) * m || b.size_bytes - a.size_bytes;
        case "stale":
          return ((a.modified_days_ago ?? -1) - (b.modified_days_ago ?? -1)) * m;
        case "size":
        default:
          return (a.size_bytes - b.size_bytes) * m;
      }
    });
  }, [orphans, orphanSearch, orphanSortKey, orphanSortDir]);

  const orphanSel = useSmartSelection(
    useMemo(() => visibleOrphans.map((o) => o.path), [visibleOrphans])
  );

  // Startup Items / LaunchAgents state
  const [startup, setStartup] = useState<StartupScanResult | null>(null);
  const [loadingStartup, setLoadingStartup] = useState(false);
  const [startupFilter, setStartupFilter] = useState<
    "all" | "apps" | "daemons" | "orphan" | "running"
  >("all");
  const [startupSearch, setStartupSearch] = useState("");
  const [busyStartupId, setBusyStartupId] = useState<string | null>(null);
  const [editingStartupId, setEditingStartupId] = useState<string | null>(null);
  const [editRunAtLoad, setEditRunAtLoad] = useState(false);
  const [editKeepAlive, setEditKeepAlive] = useState(false);
  const [startupSortKey, setStartupSortKey] = useState<"name" | "kind" | "status">("kind");
  const [startupSortDir, setStartupSortDir] = useState<SortDir>("asc");

  const handleStartupSort = (col: "name" | "kind" | "status") => {
    const next = nextSortState(startupSortKey, startupSortDir, col, (k) =>
      k === "status" ? "desc" : "asc"
    );
    setStartupSortKey(next.key);
    setStartupSortDir(next.dir);
  };

  const loadStartup = useCallback(async () => {
    setLoadingStartup(true);
    try {
      const res = await invoke<StartupScanResult>("list_startup_items_cmd");
      setStartup(res);
    } catch (err) {
      onToast(`扫描开机自启项失败: ${String(err)}`);
    } finally {
      setLoadingStartup(false);
    }
  }, [onToast]);

  const handleToggleStartup = async (item: StartupItem) => {
    setBusyStartupId(item.id);
    try {
      if (item.scope === "login_item") {
        await invoke("remove_login_item_cmd", { appName: item.name });
        onToast(`已从 macOS 登录项移除 ${item.name}`);
      } else {
        const nextEnable = item.disabled || !item.loaded;
        await invoke("set_user_startup_enabled_cmd", {
          plistPath: item.plist_path,
          enable: nextEnable,
        });
        onToast(`${nextEnable ? "已启用" : "已禁用"}自启项 ${item.name}`);
      }
      await loadStartup();
    } catch (err) {
      onToast(String(err));
    } finally {
      setBusyStartupId(null);
    }
  };

  const handleOpenStartupEdit = (item: StartupItem) => {
    if (editingStartupId === item.id) {
      setEditingStartupId(null);
      return;
    }
    setEditingStartupId(item.id);
    setEditRunAtLoad(item.run_at_load);
    setEditKeepAlive(item.keep_alive);
  };

  const handleSaveStartupOptions = async (item: StartupItem) => {
    setBusyStartupId(item.id);
    try {
      await invoke("update_startup_options_cmd", {
        plistPath: item.plist_path,
        runAtLoad: editRunAtLoad,
        keepAlive: editKeepAlive,
      });
      onToast(`已更新 ${item.name} 配置（开机启动=${editRunAtLoad ? "开" : "关"} · 崩溃保活=${editKeepAlive ? "开" : "关"}）`);
      setEditingStartupId(null);
      await loadStartup();
    } catch (err) {
      onToast(String(err));
    } finally {
      setBusyStartupId(null);
    }
  };

  const handleTrashStartup = async (item: StartupItem) => {
    setBusyStartupId(item.id);
    try {
      if (item.scope === "login_item") {
        await invoke("remove_login_item_cmd", { appName: item.name });
        onToast(`已从登录项移除 ${item.name}`);
      } else {
        await invoke("trash_user_startup_item_cmd", { plistPath: item.plist_path });
        onToast(`已卸载并将自启项 ${item.name} 移入废纸篓`);
      }
      await loadStartup();
    } catch (err) {
      onToast(String(err));
    } finally {
      setBusyStartupId(null);
    }
  };

  const visibleStartup = useMemo(() => {
    const list = startup?.items ?? [];
    const q = startupSearch.trim().toLowerCase();
    const filtered = list.filter((i) => {
      if (
        startupFilter === "apps" &&
        i.kind !== "login_app" &&
        i.kind !== "app_helper"
      )
        return false;
      if (
        startupFilter === "daemons" &&
        i.kind !== "system_daemon" &&
        i.kind !== "dev_service"
      )
        return false;
      if (startupFilter === "orphan" && !i.is_orphan) return false;
      if (startupFilter === "running" && i.pid === null) return false;
      if (
        q &&
        !i.name.toLowerCase().includes(q) &&
        !i.label.toLowerCase().includes(q) &&
        !(i.program?.toLowerCase().includes(q) ?? false)
      ) {
        return false;
      }
      return true;
    });
    const m = startupSortDir === "asc" ? 1 : -1;
    const statusRank = (it: StartupItem) =>
      it.pid !== null ? 3 : !it.disabled && it.loaded ? 2 : it.is_orphan ? 0 : 1;
    return [...filtered].sort((a, b) => {
      switch (startupSortKey) {
        case "name":
          return a.name.localeCompare(b.name) * m;
        case "status":
          return (statusRank(a) - statusRank(b)) * m || a.name.localeCompare(b.name);
        case "kind":
        default:
          return a.kind.localeCompare(b.kind) * m || a.name.localeCompare(b.name);
      }
    });
  }, [startup, startupFilter, startupSearch, startupSortKey, startupSortDir]);

  const loadApps = useCallback(async () => {
    setLoadingList(true);
    try {
      const res = await invoke<InstalledAppsResult>("list_installed_apps_cmd");
      setAppsData(res);
    } catch (err) {
      onToast(`加载已安装软件失败: ${String(err)}`);
    } finally {
      setLoadingList(false);
    }
  }, [onToast]);

  const loadOrphans = useCallback(async () => {
    setLoadingOrphans(true);
    try {
      const res = await invoke<OrphanScanResult>("scan_orphaned_leftovers_cmd", {
        minMb: 5,
      });
      setOrphans(res);
      orphanSel.clear();
    } catch (err) {
      onToast(`孤儿残留扫描失败: ${String(err)}`);
    } finally {
      setLoadingOrphans(false);
    }
  }, [onToast, orphanSel.clear]);

  useEffect(() => {
    loadApps();
  }, [loadApps]);

  // Lazily fetch native macOS app icons (NSWorkspace.iconForFile:) once app list loads
  useEffect(() => {
    const apps = appsData?.apps;
    if (!apps || apps.length === 0) return;
    let cancelled = false;
    const paths = apps.map((a) => a.path);
    invoke<Record<string, string>>("get_app_icons_cmd", { paths })
      .then((icons) => {
        if (!cancelled && icons) {
          setAppIcons((prev) => ({ ...prev, ...icons }));
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [appsData]);

  useEffect(() => {
    if (mode === "orphans" && !orphans && !loadingOrphans) {
      loadOrphans();
    }
    if (mode === "startup" && !startup && !loadingStartup) {
      loadStartup();
    }
  }, [mode, orphans, loadingOrphans, loadOrphans, startup, loadingStartup, loadStartup]);

  const inspectApp = useCallback(
    async (app: InstalledApp) => {
      setActiveApp(app);
      setPlan(null);
      setLoadingPlan(true);
      try {
        const res = await invoke<AppUninstallPlan>("inspect_app_uninstall_cmd", {
          appPath: app.path,
        });
        setPlan(res);
        // Pre-select the .app bundle + all user-space leftovers (don't auto-check admin-only system files)
        const initChecked: Record<string, boolean> = { [res.app.path]: true };
        for (const l of res.leftovers) {
          if (!l.requires_admin) {
            initChecked[l.path] = true;
          }
        }
        setCheckedPaths(initChecked);
      } catch (err) {
        onToast(`扫描残留失败: ${String(err)}`);
      } finally {
        setLoadingPlan(false);
      }
    },
    [onToast]
  );

  const filteredApps = useMemo(() => {
    const q = filter.trim().toLowerCase();
    const qCompact = q.replace(/\s+/g, "");
    let list = [...(appsData?.apps ?? [])];
    if (q) {
      list = list.filter((a) => {
        const hay = [
          a.name,
          a.localized_name ?? "",
          a.bundle_id ?? "",
          a.path,
          a.arch,
        ]
          .join(" ")
          .toLowerCase();
        return hay.includes(q) || hay.replace(/\s+/g, "").includes(qCompact);
      });
    }
    const m = appSortDir === "asc" ? 1 : -1;
    list.sort((a, b) => {
      const aLabel = a.localized_name || a.name;
      const bLabel = b.localized_name || b.name;
      if (sort === "name") return aLabel.localeCompare(bLabel) * m;
      if (sort === "recent") {
        return ((a.modified_days_ago ?? 99999) - (b.modified_days_ago ?? 99999)) * m;
      }
      return (a.size_bytes - b.size_bytes) * m;
    });
    return list;
  }, [appsData, filter, sort, appSortDir]);

  const selectedTargets = useMemo(() => {
    if (!plan) return [];
    const items: { path: string; size_bytes: number }[] = [];
    if (checkedPaths[plan.app.path]) {
      items.push({ path: plan.app.path, size_bytes: plan.app.size_bytes });
    }
    for (const l of plan.leftovers) {
      if (checkedPaths[l.path]) {
        items.push({ path: l.path, size_bytes: l.size_bytes });
      }
    }
    return items;
  }, [plan, checkedPaths]);

  const selectedTotalBytes = useMemo(
    () => selectedTargets.reduce((sum, i) => sum + i.size_bytes, 0),
    [selectedTargets]
  );

  const selectedOrphanItems = useMemo(
    () => visibleOrphans.filter((o) => orphanSel.isSelected(o.path)),
    [visibleOrphans, orphanSel]
  );
  const selectedOrphanBytes = useMemo(
    () => selectedOrphanItems.reduce((sum, o) => sum + o.size_bytes, 0),
    [selectedOrphanItems]
  );

  const executeUninstall = async (forceQuit: boolean, permanent = false) => {
    if (!plan || selectedTargets.length === 0) return;
    if (permanent && confirmKey !== "app_perm") {
      setConfirmKey("app_perm");
      return;
    }
    setUninstalling(true);
    setConfirmKey(null);
    try {
      const quitPids = plan.app.running ? plan.app.running_pids : [];
      const results = await invoke<UninstallItemResult[]>("uninstall_paths_cmd", {
        paths: selectedTargets.map((t) => t.path),
        quitPids,
        forceQuit,
        permanent,
      });
      const ok = results.filter((r) => r.success);
      const freed = ok.reduce((sum, r) => sum + r.reclaimed_bytes, 0);
      const failed = results.length - ok.length;
      const verb = permanent ? "彻底删除并释放" : "移入废纸篓";
      if (failed === 0) {
        onToast(`已将 ${plan.app.name} 的 ${ok.length} 项${verb}（${formatBytes(freed)}）`);
      } else {
        const firstErr = results.find((r) => !r.success)?.error;
        onToast(
          `已${verb} ${ok.length}/${results.length} 项（${formatBytes(freed)}）${
            firstErr ? ` · ${firstErr}` : ""
          }`
        );
      }
      const removedApp = ok.some((r) => r.path === plan.app.path);
      if (removedApp) {
        setActiveApp(null);
        setPlan(null);
      } else {
        await inspectApp(plan.app);
      }
      await loadApps();
    } catch (err) {
      onToast(`卸载失败: ${String(err)}`);
    } finally {
      setUninstalling(false);
    }
  };

  const handleTrashOrphans = async (permanent = false) => {
    if (selectedOrphanItems.length === 0) return;
    if (permanent && confirmKey !== "orphan_perm") {
      setConfirmKey("orphan_perm");
      return;
    }
    setUninstalling(true);
    setConfirmKey(null);
    try {
      const results = await invoke<UninstallItemResult[]>("uninstall_paths_cmd", {
        paths: selectedOrphanItems.map((o) => o.path),
        quitPids: [],
        forceQuit: false,
        permanent,
      });
      const ok = results.filter((r) => r.success);
      const freed = ok.reduce((sum, r) => sum + r.reclaimed_bytes, 0);
      const failed = results.length - ok.length;
      const verb = permanent ? "彻底清除并释放" : "移入废纸篓";
      if (failed === 0) {
        onToast(`已将 ${ok.length} 处孤儿残留${verb}（${formatBytes(freed)}）`);
      } else {
        const firstErr = results.find((r) => !r.success)?.error;
        onToast(
          `已将 ${ok.length}/${results.length} 处孤儿残留${verb}（${formatBytes(freed)}）${
            firstErr ? ` · ${firstErr}` : ""
          }`
        );
      }
      await loadOrphans();
    } catch (err) {
      onToast(`清理孤儿残留失败: ${String(err)}`);
    } finally {
      setUninstalling(false);
    }
  };

  const toggleAllPlanItems = () => {
    if (!plan) return;
    const selectable = [plan.app.path, ...plan.leftovers.map((l) => l.path)];
    const allChecked = selectable.every((p) => checkedPaths[p]);
    const next: Record<string, boolean> = {};
    for (const p of selectable) {
      next[p] = !allChecked;
    }
    setCheckedPaths(next);
  };

  const selectResetMode = () => {
    if (!plan) return;
    // Pearcleaner "App Reset": keep the .app bundle, select only user-space leftovers!
    const next: Record<string, boolean> = { [plan.app.path]: false };
    for (const l of plan.leftovers) {
      next[l.path] = !l.requires_admin;
    }
    setCheckedPaths(next);
    onToast("已切换为「重置模式」：仅勾选配置/缓存残留，保留软件本体");
  };

  const copyBundleId = async (bid: string) => {
    try {
      await navigator.clipboard.writeText(bid);
      onToast(`已复制 ${bid}`);
    } catch {
      onToast("复制失败");
    }
  };

  const archBadge = (arch: string) => {
    if (arch === "Apple Silicon") {
      return "bg-emerald-500/15 text-emerald-300 border-emerald-500/25";
    }
    if (arch === "Universal") {
      return "bg-cyan-500/15 text-cyan-300 border-cyan-500/25";
    }
    if (arch.startsWith("Intel")) {
      return "bg-amber-500/15 text-amber-300 border-amber-500/25";
    }
    return "bg-slate-500/15 text-slate-400 border-slate-500/25";
  };

  return (
    <div className="flex flex-col h-full gap-3 min-h-0">
      {/* Top Sub-Mode Switcher (Pearcleaner style) */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center rounded-lg bg-white/[0.03] border border-white/[0.08] p-0.5 text-xs">
          <button
            onClick={() => setMode("installed")}
            className={`flex items-center gap-1.5 px-3 py-1.5 rounded-md transition cursor-pointer ${
              mode === "installed"
                ? "bg-cyan-500/20 text-cyan-200 font-medium"
                : "text-slate-400 hover:text-slate-200"
            }`}
          >
            <Package className="w-3.5 h-3.5" />
            已安装软件 {appsData ? `(${appsData.apps.length})` : ""}
          </button>
          <button
            onClick={() => setMode("orphans")}
            className={`flex items-center gap-1.5 px-3 py-1.5 rounded-md transition cursor-pointer ${
              mode === "orphans"
                ? "bg-cyan-500/20 text-cyan-200 font-medium"
                : "text-slate-400 hover:text-slate-200"
            }`}
          >
            <Ghost className="w-3.5 h-3.5" />
            孤儿残留
            {orphans && orphans.items.length > 0 ? ` (${orphans.items.length})` : ""}
          </button>
          <button
            onClick={() => setMode("startup")}
            className={`flex items-center gap-1.5 px-3 py-1.5 rounded-md transition cursor-pointer ${
              mode === "startup"
                ? "bg-cyan-500/20 text-cyan-200 font-medium"
                : "text-slate-400 hover:text-slate-200"
            }`}
          >
            <Rocket className="w-3.5 h-3.5" />
            开机自启与守护项
            {startup ? ` (${startup.items.length})` : ""}
          </button>
        </div>

        {mode === "installed" ? (
          <div className="flex items-center gap-1.5 text-[11px]">
            <span className="text-slate-500">排序:</span>
            {(
              [
                { id: "size", label: "体积" },
                { id: "name", label: "名称" },
                { id: "recent", label: "最近更新" },
              ] as const
            ).map((s) => (
              <button
                key={s.id}
                onClick={() => handleAppSort(s.id)}
                className={`px-2 py-1 rounded cursor-pointer ${
                  sort === s.id
                    ? "bg-white/[0.12] text-white font-medium"
                    : "text-slate-400 hover:text-slate-200"
                }`}
              >
                {s.label}
                {sort === s.id ? (appSortDir === "asc" ? " ↑" : " ↓") : ""}
              </button>
            ))}
          </div>
        ) : mode === "orphans" ? (
          <div className="flex items-center gap-2">
            {orphans && (
              <span className="text-[11px] font-mono text-slate-400">
                共{" "}
                <span className="text-amber-300 font-semibold">
                  {formatBytes(orphans.total_bytes)}
                </span>{" "}
                in {(orphans.elapsed_ms / 1000).toFixed(2)}s
              </span>
            )}
            <button
              onClick={loadOrphans}
              disabled={loadingOrphans}
              className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.08] text-slate-200 cursor-pointer"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${loadingOrphans ? "animate-spin" : ""}`} />
              重新扫描
            </button>
          </div>
        ) : null}
      </div>

      {/* MODE 1: INSTALLED APPS (Geek + Pearcleaner Split View) */}
      {mode === "installed" && (
        <div className="flex flex-1 gap-3 min-h-0">
          {/* Left Pane */}
          <div className="w-80 shrink-0 flex flex-col rounded-xl border border-white/[0.07] bg-white/[0.02] overflow-hidden">
            <div className="p-2.5 border-b border-white/[0.06] flex items-center gap-2">
              <div className="relative flex-1">
                <Search className="w-3.5 h-3.5 text-slate-500 absolute left-2.5 top-1/2 -translate-y-1/2" />
                <input
                  type="text"
                  value={filter}
                  onChange={(e) => setFilter(e.target.value)}
                  placeholder="搜索中英文应用名、Bundle ID、路径..."
                  className="w-full pl-8 pr-2.5 py-1.5 text-xs rounded-lg bg-white/[0.04] border border-white/[0.08] text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-cyan-500/50"
                />
              </div>
              <button
                title="刷新列表"
                onClick={loadApps}
                disabled={loadingList}
                className="p-1.5 rounded-lg bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.08] text-slate-300 cursor-pointer"
              >
                <RefreshCw className={`w-3.5 h-3.5 ${loadingList ? "animate-spin" : ""}`} />
              </button>
            </div>

            <div className="px-3 py-1.5 text-[10px] font-mono text-slate-500 border-b border-white/[0.05] flex justify-between">
              <span>{filteredApps.length} 个应用</span>
              {appsData && (
                <span>
                  {formatBytes(appsData.total_size_bytes)} ·{" "}
                  {(appsData.elapsed_ms / 1000).toFixed(2)}s
                </span>
              )}
            </div>

            {loadingList && !appsData ? (
              <div className="flex-1 flex flex-col items-center justify-center gap-2 text-xs text-slate-400">
                <Loader2 className="w-5 h-5 text-cyan-400 animate-spin" />
                <span>扫描 /Applications...</span>
              </div>
            ) : (
              <div className="flex-1 overflow-y-auto divide-y divide-white/[0.04]">
                {filteredApps.map((app) => {
                  const isSelected = activeApp?.id === app.id;
                  const iconSrc = appIcons[app.path];
                  const primaryLabel = app.localized_name || app.name;
                  return (
                    <button
                      key={app.id}
                      onClick={() => inspectApp(app)}
                      className={`w-full text-left px-3 py-2 flex items-center justify-between gap-2.5 transition cursor-pointer ${
                        isSelected
                          ? "bg-cyan-500/[0.12] border-l-2 border-cyan-400"
                          : "hover:bg-white/[0.035]"
                      }`}
                    >
                      <div className="flex items-center gap-2.5 min-w-0">
                        <div className="relative w-8 h-8 shrink-0 flex items-center justify-center">
                          {iconSrc ? (
                            <img
                              src={iconSrc}
                              alt=""
                              draggable={false}
                              className="w-8 h-8 rounded-lg object-contain drop-shadow-sm"
                            />
                          ) : (
                            <div className="w-8 h-8 rounded-lg bg-white/[0.05] border border-white/[0.08] flex items-center justify-center">
                              <Package className="w-4 h-4 text-slate-500" />
                            </div>
                          )}
                          {app.running && (
                            <span
                              title="正在运行"
                              className="absolute -bottom-0.5 -right-0.5 w-2 h-2 rounded-full bg-emerald-400 ring-2 ring-[#0e121a]"
                            />
                          )}
                        </div>
                        <div className="min-w-0">
                          <div className="text-xs font-medium text-slate-100 truncate flex items-center gap-1.5">
                            <span className="truncate">{primaryLabel}</span>
                          </div>
                          <div className="text-[10px] font-mono text-slate-500 truncate mt-0.5 flex items-center gap-1.5">
                            <span>{app.arch === "Apple Silicon" ? "ARM" : app.arch}</span>
                            {app.version && <span>· v{app.version}</span>}
                            {app.localized_name && app.localized_name !== app.name && (
                              <span className="truncate opacity-75">· {app.name}</span>
                            )}
                          </div>
                        </div>
                      </div>
                      <span className="text-xs font-mono tabular-nums text-slate-300 shrink-0">
                        {formatBytes(app.size_bytes)}
                      </span>
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          {/* Right Pane: Uninstall Plan */}
          <div className="flex-1 min-w-0 flex flex-col rounded-xl border border-white/[0.07] bg-white/[0.02] overflow-hidden">
            {!activeApp ? (
              <div className="flex-1 flex flex-col items-center justify-center text-center p-6 text-slate-500">
                <Package className="w-9 h-9 text-slate-600 mb-3" />
                <div className="text-sm font-medium text-slate-300">
                  Geek + Pearcleaner 级深度卸载
                </div>
                <p className="text-xs text-slate-500 mt-1 max-w-md leading-relaxed">
                  点击左侧任意软件，秒扫 35+ 处系统与用户残留路径（App Support 二级厂商目录、Caches、Preferences、Containers/UUID、Group Containers、LaunchDaemons、PKG 收据等），支持管理员一键深度卸载或仅重置数据。
                </p>
              </div>
            ) : loadingPlan ? (
              <div className="flex-1 flex flex-col items-center justify-center gap-2 text-xs text-slate-400">
                <Loader2 className="w-5 h-5 text-cyan-400 animate-spin" />
                <span>正在深度扫描 {activeApp.localized_name || activeApp.name} 的 35+ 处残留路径...</span>
              </div>
            ) : plan ? (
              <>
                <div className="p-4 border-b border-white/[0.06] flex flex-wrap items-center justify-between gap-3 bg-white/[0.015]">
                  <div className="flex items-center gap-3 min-w-0">
                    {appIcons[plan.app.path] ? (
                      <img
                        src={appIcons[plan.app.path]}
                        alt=""
                        draggable={false}
                        className="w-11 h-11 rounded-xl object-contain shrink-0 drop-shadow"
                      />
                    ) : (
                      <div className="w-11 h-11 rounded-xl bg-white/[0.05] border border-white/[0.08] flex items-center justify-center shrink-0">
                        <Package className="w-5 h-5 text-slate-500" />
                      </div>
                    )}
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <h2 className="text-base font-semibold text-white truncate">
                          {plan.app.localized_name || plan.app.name}
                        </h2>
                        <span
                          className={`text-[10px] font-mono px-1.5 py-0.5 rounded border ${archBadge(
                            plan.app.arch
                          )}`}
                        >
                          {plan.app.arch}
                        </span>
                        {plan.app.running && (
                          <span className="text-[10px] font-mono px-1.5 py-0.5 rounded border bg-emerald-500/15 text-emerald-300 border-emerald-500/30">
                            运行中 ({plan.app.running_pids.length} 进程)
                          </span>
                        )}
                      </div>
                      <div className="text-[11px] font-mono text-slate-500 mt-1 flex items-center gap-2">
                        <span className="truncate">
                          {plan.app.bundle_id ?? plan.app.path}
                        </span>
                        {plan.app.bundle_id && (
                          <button
                            title="复制 Bundle ID"
                            onClick={() => copyBundleId(plan.app.bundle_id!)}
                            className="text-slate-400 hover:text-cyan-300 cursor-pointer shrink-0"
                          >
                            <Copy className="w-3 h-3" />
                          </button>
                        )}
                        <span className="shrink-0">
                          · {plan.leftovers.length} 处残留 · 共{" "}
                          <span className="text-amber-200">{formatBytes(plan.total_size_bytes)}</span>
                        </span>
                      </div>
                    </div>
                  </div>

                  <div className="flex flex-wrap items-center gap-1.5">
                    <button
                      onClick={toggleAllPlanItems}
                      className="px-2 py-1.5 rounded-lg text-xs bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.08] text-slate-300 transition cursor-pointer"
                    >
                      全选/反选
                    </button>
                    <button
                      onClick={selectResetMode}
                      title="Pearcleaner App Reset：保留 App 本体，只清除配置和缓存残留"
                      className="flex items-center gap-1 px-2.5 py-1.5 rounded-lg text-xs bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.08] text-slate-200 transition cursor-pointer"
                    >
                      <RotateCcw className="w-3.5 h-3.5" />
                      重置数据
                    </button>
                    <button
                      onClick={() => executeUninstall(false, false)}
                      disabled={selectedTargets.length === 0 || uninstalling}
                      className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs font-medium bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/35 text-amber-200 transition cursor-pointer disabled:opacity-40"
                    >
                      {uninstalling ? (
                        <Loader2 className="w-3.5 h-3.5 animate-spin" />
                      ) : (
                        <Trash2 className="w-3.5 h-3.5" />
                      )}
                      {plan.app.running ? "退出并进废纸篓" : "移入废纸篓"} (
                      {formatBytes(selectedTotalBytes)})
                    </button>
                    <button
                      onClick={() => executeUninstall(false, true)}
                      disabled={selectedTargets.length === 0 || uninstalling}
                      title="直接彻底删除并立即释放硬盘空间"
                      className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs font-medium border transition cursor-pointer disabled:opacity-40 ${
                        confirmKey === "app_perm"
                          ? "bg-rose-600 text-white border-rose-400 animate-pulse"
                          : "bg-rose-500/20 hover:bg-rose-500/30 border-rose-500/40 text-rose-200"
                      }`}
                    >
                      <Flame className="w-3.5 h-3.5" />
                      {confirmKey === "app_perm" ? "确认彻底删除?" : "彻底清除"}
                    </button>
                    {plan.app.running && (
                      <button
                        title="Geek 强力模式：SIGKILL 强制结束进程后立刻卸载"
                        onClick={() => executeUninstall(true, false)}
                        disabled={selectedTargets.length === 0 || uninstalling}
                        className="p-1.5 rounded-lg bg-rose-600/25 hover:bg-rose-600/40 border border-rose-500/50 text-rose-200 cursor-pointer disabled:opacity-40"
                      >
                        <Skull className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                </div>

                {/* Bundle + Leftovers table */}
                <div className="flex-1 overflow-y-auto divide-y divide-white/[0.04]">
                  <div
                    onClick={() =>
                      setCheckedPaths((p) => ({
                        ...p,
                        [plan.app.path]: !p[plan.app.path],
                      }))
                    }
                    className={`grid grid-cols-[34px_1fr_112px_92px_36px] items-center px-4 py-3 text-xs cursor-pointer transition ${
                      checkedPaths[plan.app.path]
                        ? "bg-rose-500/[0.07]"
                        : "hover:bg-white/[0.03]"
                    }`}
                  >
                    <div>
                      <span
                        className={`w-4 h-4 rounded flex items-center justify-center border ${
                          checkedPaths[plan.app.path]
                            ? "bg-rose-500 border-rose-400 text-white"
                            : "border-white/20 bg-white/[0.03]"
                        }`}
                      >
                        {checkedPaths[plan.app.path] && <Check className="w-3 h-3 stroke-[3]" />}
                      </span>
                    </div>
                    <div className="min-w-0 pr-3 flex items-center gap-2">
                      {appIcons[plan.app.path] && (
                        <img
                          src={appIcons[plan.app.path]}
                          alt=""
                          draggable={false}
                          className="w-5 h-5 rounded object-contain shrink-0"
                        />
                      )}
                      <div className="min-w-0">
                        <div className="font-semibold text-white truncate">
                          {plan.app.localized_name || plan.app.name}.app
                        </div>
                        <div className="text-[10px] font-mono text-slate-500 truncate">
                          {plan.app.path}
                        </div>
                      </div>
                    </div>
                    <div>
                      <span className="text-[10px] px-1.5 py-0.5 rounded border bg-cyan-500/15 text-cyan-300 border-cyan-500/30 font-mono">
                        应用本体
                      </span>
                    </div>
                    <div className="text-right font-mono tabular-nums font-semibold text-white">
                      {formatBytes(plan.app.size_bytes)}
                    </div>
                    <div
                      className="flex justify-end"
                      onClick={(e) => e.stopPropagation()}
                    >
                      <button
                        title="在 Finder 中显示"
                        onClick={() => onRevealPath(plan.app.path)}
                        className="p-1 rounded hover:bg-white/[0.08] text-slate-400 hover:text-slate-200 cursor-pointer"
                      >
                        <FolderOpen className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  </div>

                  {plan.leftovers.length === 0 ? (
                    <div className="px-4 py-8 text-center text-xs text-slate-500">
                      未发现该软件的额外残留文件（非常干净）。
                    </div>
                  ) : (
                    plan.leftovers.map((l) => {
                      const checked = !!checkedPaths[l.path];
                      return (
                        <div
                          key={l.path}
                          onClick={() =>
                            setCheckedPaths((p) => ({ ...p, [l.path]: !p[l.path] }))
                          }
                          className={`grid grid-cols-[34px_1fr_112px_92px_36px] items-center px-4 py-2.5 text-xs transition cursor-pointer ${
                            checked
                              ? l.requires_admin
                                ? "bg-rose-500/[0.07]"
                                : "bg-amber-500/[0.06]"
                              : "hover:bg-white/[0.03]"
                          }`}
                        >
                          <div>
                            <span
                              title={
                                l.requires_admin
                                  ? "系统级残留，勾选后卸载将拉起管理员授权（Touch ID / 密码）"
                                  : undefined
                              }
                              className={`w-4 h-4 rounded flex items-center justify-center border ${
                                checked
                                  ? l.requires_admin
                                    ? "bg-rose-500 border-rose-400 text-white"
                                    : "bg-cyan-500 border-cyan-400 text-slate-950"
                                  : l.requires_admin
                                    ? "border-amber-400/45 bg-amber-500/[0.08]"
                                    : "border-white/20 bg-white/[0.03]"
                              }`}
                            >
                              {checked && <Check className="w-3 h-3 stroke-[3]" />}
                            </span>
                          </div>
                          <div className="min-w-0 pr-3">
                            <div className="text-slate-200 truncate flex items-center gap-1.5">
                              <span className="truncate">{l.name}</span>
                              {l.requires_admin && (
                                <span
                                  title="系统级残留，移除时将请求管理员权限"
                                  className="inline-flex items-center gap-0.5 text-[9px] font-mono px-1 py-0.5 rounded bg-amber-500/15 text-amber-300 border border-amber-500/25 shrink-0"
                                >
                                  <ShieldAlert className="w-2.5 h-2.5" />
                                  需密码
                                </span>
                              )}
                            </div>
                            <div className="text-[10px] font-mono text-slate-500 truncate">
                              {l.path}
                            </div>
                          </div>
                          <div>
                            <span
                              className={`text-[10px] px-1.5 py-0.5 rounded border font-mono ${
                                l.requires_admin
                                  ? "bg-rose-500/15 text-rose-300 border-rose-500/25"
                                  : "bg-amber-500/15 text-amber-300 border-amber-500/25"
                              }`}
                            >
                              {l.kind}
                            </span>
                          </div>
                          <div className="text-right font-mono tabular-nums text-slate-300">
                            {formatBytes(l.size_bytes)}
                          </div>
                          <div
                            className="flex justify-end"
                            onClick={(e) => e.stopPropagation()}
                          >
                            <button
                              title="在 Finder 中显示"
                              onClick={() => onRevealPath(l.path)}
                              className="p-1 rounded hover:bg-white/[0.08] text-slate-400 hover:text-slate-200 cursor-pointer"
                            >
                              <FolderOpen className="w-3.5 h-3.5" />
                            </button>
                          </div>
                        </div>
                      );
                    })
                  )}
                </div>
              </>
            ) : null}
          </div>
        </div>
      )}

      {/* MODE 2: ORPHANED LEFTOVERS (with Shift-range, Drag-Paint, Invert, Trash & Permanent Clean!) */}
      {mode === "orphans" && (
        <div className="flex-1 min-h-0 flex flex-col gap-3">
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-white/[0.07] bg-white/[0.025] px-4 py-2.5 text-xs">
            <div className="flex items-center gap-2 min-w-0">
              <div className="relative">
                <Search className="w-3 h-3 text-slate-500 absolute left-2 top-1/2 -translate-y-1/2" />
                <input
                  type="text"
                  value={orphanSearch}
                  onChange={(e) => setOrphanSearch(e.target.value)}
                  placeholder="筛残留名称..."
                  className="w-36 pl-6 pr-2 py-1 text-[11px] rounded-lg bg-white/[0.04] border border-white/[0.08] text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-cyan-500/50"
                />
              </div>
              <span className="text-slate-400 truncate hidden lg:inline">
                已排除 Apple 系统与常用开发工具链 · 支持 Shift 连选与拖动刷选
              </span>
            </div>
            <div className="flex items-center gap-1.5 shrink-0">
              <button
                onClick={orphanSel.invert}
                disabled={visibleOrphans.length === 0}
                className="px-2 py-1.5 rounded-lg text-[11px] bg-white/[0.04] hover:bg-white/[0.1] border border-white/[0.08] text-slate-300 cursor-pointer disabled:opacity-40"
              >
                反选
              </button>
              <button
                onClick={() => handleTrashOrphans(false)}
                disabled={selectedOrphanItems.length === 0 || uninstalling}
                className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs font-medium bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/35 text-amber-200 cursor-pointer disabled:opacity-40"
              >
                <Trash2 className="w-3.5 h-3.5" />
                移入废纸篓
                {selectedOrphanBytes > 0 ? ` (${formatBytes(selectedOrphanBytes)})` : ""}
              </button>
              <button
                onClick={() => handleTrashOrphans(true)}
                disabled={selectedOrphanItems.length === 0 || uninstalling}
                className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs font-medium border cursor-pointer disabled:opacity-40 ${
                  confirmKey === "orphan_perm"
                    ? "bg-rose-600 text-white border-rose-400 animate-pulse"
                    : "bg-rose-500/20 hover:bg-rose-500/30 border-rose-500/40 text-rose-200"
                }`}
              >
                <Flame className="w-3.5 h-3.5" />
                {confirmKey === "orphan_perm"
                  ? `确认彻底清除 (${formatBytes(selectedOrphanBytes)})?`
                  : "彻底清除"}
              </button>
            </div>
          </div>

          <div className="flex-1 min-h-0 rounded-xl border border-white/[0.07] bg-white/[0.02] overflow-hidden flex flex-col">
            <div className="grid grid-cols-[34px_1fr_104px_60px_92px_38px] items-center px-4 py-2 text-[11px] font-medium text-slate-500 border-b border-white/[0.06] bg-white/[0.02]">
              <div className="flex items-center">
                <button
                  type="button"
                  title={orphanSel.allSelected ? "取消全选" : "全选"}
                  onClick={orphanSel.toggleAll}
                  disabled={visibleOrphans.length === 0}
                  className={`w-4 h-4 rounded flex items-center justify-center border transition cursor-pointer disabled:opacity-30 ${
                    orphanSel.allSelected || orphanSel.someSelected
                      ? "bg-cyan-500 border-cyan-400 text-slate-950"
                      : "border-white/25 bg-white/[0.04] hover:border-white/50"
                  }`}
                >
                  {orphanSel.allSelected ? (
                    <Check className="w-3 h-3 stroke-[3]" />
                  ) : orphanSel.someSelected ? (
                    <Minus className="w-3 h-3 stroke-[3]" />
                  ) : null}
                </button>
              </div>
              <SortHeader
                label={`孤儿残留目录 (已选 ${orphanSel.selectedCount}/${visibleOrphans.length})`}
                column="name"
                activeColumn={orphanSortKey}
                dir={orphanSortDir}
                onSort={handleOrphanSort}
              />
              <SortHeader
                label="位置"
                column="kind"
                activeColumn={orphanSortKey}
                dir={orphanSortDir}
                onSort={handleOrphanSort}
              />
              <SortHeader
                label="未动"
                column="stale"
                activeColumn={orphanSortKey}
                dir={orphanSortDir}
                onSort={handleOrphanSort}
                align="right"
              />
              <SortHeader
                label="大小"
                column="size"
                activeColumn={orphanSortKey}
                dir={orphanSortDir}
                onSort={handleOrphanSort}
                align="right"
              />
              <span />
            </div>

            {loadingOrphans ? (
              <div className="flex-1 flex flex-col items-center justify-center gap-2 text-xs text-slate-400">
                <Loader2 className="w-5 h-5 text-cyan-400 animate-spin" />
                <span>比对全部已安装软件，定位孤儿残留中...</span>
              </div>
            ) : visibleOrphans.length === 0 ? (
              <div className="flex-1 flex items-center justify-center text-xs text-slate-500">
                没有匹配的孤儿残留！
              </div>
            ) : (
              <div className="flex-1 overflow-y-auto divide-y divide-white/[0.04]">
                {visibleOrphans.map((o, idx) => {
                  const checked = orphanSel.isSelected(o.path);
                  return (
                    <div
                      key={o.path}
                      onClick={(e) => orphanSel.handleClick(idx, o.path, e)}
                      onMouseEnter={() => orphanSel.handlePaintEnter(idx)}
                      className={`grid grid-cols-[34px_1fr_104px_60px_92px_38px] items-center px-4 py-2.5 text-xs cursor-pointer transition ${
                        checked ? "bg-cyan-500/[0.08]" : "hover:bg-white/[0.035]"
                      }`}
                    >
                      <div
                        onMouseDown={(e) => orphanSel.handlePaintStart(idx, o.path, e)}
                        className="py-1 pr-2"
                      >
                        <span
                          className={`w-4 h-4 rounded flex items-center justify-center border ${
                            checked
                              ? "bg-cyan-500 border-cyan-400 text-slate-950"
                              : "border-white/20 bg-white/[0.03]"
                          }`}
                        >
                          {checked && <Check className="w-3 h-3 stroke-[3]" />}
                        </span>
                      </div>
                      <div className="min-w-0 pr-3">
                        <div className="font-medium text-slate-100 truncate">{o.name}</div>
                        <div className="text-[10px] font-mono text-slate-500 truncate">
                          {o.path}
                        </div>
                      </div>
                      <div>
                        <span className="text-[10px] px-1.5 py-0.5 rounded border bg-violet-500/15 text-violet-300 border-violet-500/25 font-mono">
                          {o.kind}
                        </span>
                      </div>
                      <div className="text-right font-mono text-[11px] text-slate-500">
                        {o.modified_days_ago !== null ? `${o.modified_days_ago}d` : "-"}
                      </div>
                      <div className="text-right font-mono tabular-nums font-medium text-amber-200">
                        {formatBytes(o.size_bytes)}
                      </div>
                      <div
                        className="flex justify-end"
                        onClick={(e) => e.stopPropagation()}
                      >
                        <button
                          title="在 Finder 中显示"
                          onClick={() => onRevealPath(o.path)}
                          className="p-1 rounded hover:bg-white/[0.08] text-slate-400 hover:text-slate-200 cursor-pointer"
                        >
                          <FolderOpen className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        </div>
      )}
      {/* MODE 3: STARTUP ITEMS & LAUNCH AGENTS MANAGER */}
      {mode === "startup" && (
        <div className="flex-1 min-h-0 flex flex-col gap-3">
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-white/[0.07] bg-white/[0.025] px-3.5 py-2.5 text-xs">
            <div className="flex flex-wrap items-center gap-2">
              <div className="relative">
                <Search className="w-3 h-3 text-slate-500 absolute left-2 top-1/2 -translate-y-1/2" />
                <input
                  type="text"
                  value={startupSearch}
                  onChange={(e) => setStartupSearch(e.target.value)}
                  placeholder="搜索自启项或程序路径..."
                  className="w-44 pl-6 pr-2 py-1 text-[11px] rounded-lg bg-white/[0.04] border border-white/[0.08] text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-cyan-500/50"
                />
              </div>
              <div className="flex flex-wrap items-center gap-1 text-[11px]">
                {(
                  [
                    { id: "all", label: `全部 (${startup?.items.length ?? 0})` },
                    { id: "apps", label: `📱 应用自启 (${startup?.app_count ?? 0})` },
                    { id: "daemons", label: `⚙️ 系统守护 (${startup?.daemon_count ?? 0})` },
                    { id: "orphan", label: `👻 失效孤儿 (${startup?.orphan_count ?? 0})` },
                    { id: "running", label: `运行中 (${startup?.running_count ?? 0})` },
                  ] as const
                ).map((f) => (
                  <button
                    key={f.id}
                    onClick={() => setStartupFilter(f.id)}
                    className={`px-2 py-1 rounded cursor-pointer ${
                      startupFilter === f.id
                        ? "bg-white/[0.12] text-white font-medium"
                        : "text-slate-400 hover:text-slate-200"
                    }`}
                  >
                    {f.label}
                  </button>
                ))}
              </div>
            </div>

            <button
              onClick={loadStartup}
              disabled={loadingStartup}
              className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.08] text-slate-200 cursor-pointer"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${loadingStartup ? "animate-spin" : ""}`} />
              刷新
            </button>
          </div>

          <div className="flex-1 min-h-0 rounded-xl border border-white/[0.07] bg-white/[0.02] overflow-hidden flex flex-col">
            <div className="grid grid-cols-[1fr_108px_92px_148px] px-4 py-2 text-[11px] font-medium text-slate-500 border-b border-white/[0.06] bg-white/[0.02]">
              <SortHeader
                label="自启项 / 后台守护程序"
                column="name"
                activeColumn={startupSortKey}
                dir={startupSortDir}
                onSort={handleStartupSort}
              />
              <SortHeader
                label="分类"
                column="kind"
                activeColumn={startupSortKey}
                dir={startupSortDir}
                onSort={handleStartupSort}
              />
              <SortHeader
                label="状态"
                column="status"
                activeColumn={startupSortKey}
                dir={startupSortDir}
                onSort={handleStartupSort}
              />
              <span className="text-right">修改与操作</span>
            </div>

            {loadingStartup && !startup ? (
              <div className="flex-1 flex flex-col items-center justify-center gap-2 text-xs text-slate-400">
                <Loader2 className="w-5 h-5 text-cyan-400 animate-spin" />
                <span>扫描登录应用、LaunchAgents 与 LaunchDaemons...</span>
              </div>
            ) : visibleStartup.length === 0 ? (
              <div className="flex-1 flex items-center justify-center text-xs text-slate-500">
                当前筛选下没有开机自启项。
              </div>
            ) : (
              <div className="flex-1 overflow-y-auto divide-y divide-white/[0.04]">
                {visibleStartup.map((item) => {
                  const busy = busyStartupId === item.id;
                  const isEditing = editingStartupId === item.id;
                  const kindBadge =
                    item.kind === "login_app"
                      ? {
                          label: "📱 登录应用",
                          cls: "bg-cyan-500/15 text-cyan-300 border-cyan-500/30",
                        }
                      : item.kind === "app_helper"
                        ? {
                            label: "🧩 应用助手",
                            cls: "bg-sky-500/15 text-sky-300 border-sky-500/30",
                          }
                        : item.kind === "dev_service"
                          ? {
                              label: "🛠️ 开发服务",
                              cls: "bg-violet-500/15 text-violet-300 border-violet-500/30",
                            }
                          : {
                              label: "⚙️ 系统守护",
                              cls: "bg-amber-500/15 text-amber-300 border-amber-500/30",
                            };
                  return (
                    <div key={item.id}>
                      <div className="grid grid-cols-[1fr_108px_92px_148px] items-center px-4 py-2.5 text-xs hover:bg-white/[0.035] transition">
                        <div className="min-w-0 pr-3">
                          <div className="font-medium text-slate-100 truncate flex items-center gap-1.5">
                            <span className="truncate">{item.name}</span>
                            {item.run_at_load && item.scope !== "login_item" && (
                              <span className="text-[9px] font-mono px-1 py-0.5 rounded bg-cyan-500/10 text-cyan-300/80 shrink-0">
                                开机启
                              </span>
                            )}
                            {item.keep_alive && (
                              <span className="text-[9px] font-mono px-1 py-0.5 rounded bg-white/[0.06] text-slate-400 shrink-0">
                                常驻保活
                              </span>
                            )}
                            {item.requires_admin && (
                              <span className="text-[9px] font-mono px-1 py-0.5 rounded bg-amber-500/10 text-amber-300/80 shrink-0">
                                需密码
                              </span>
                            )}
                          </div>
                          <div className="text-[10px] font-mono text-slate-500 truncate">
                            {item.program ?? item.plist_path}
                          </div>
                        </div>

                        <div>
                          <span
                            className={`text-[10px] px-1.5 py-0.5 rounded border whitespace-nowrap ${kindBadge.cls}`}
                          >
                            {kindBadge.label}
                          </span>
                        </div>

                        <div>
                          {item.is_orphan ? (
                            <span className="text-[10px] px-1.5 py-0.5 rounded border bg-rose-500/15 text-rose-300 border-rose-500/30 font-mono">
                              失效孤儿
                            </span>
                          ) : item.pid !== null ? (
                            <span className="text-[10px] px-1.5 py-0.5 rounded border bg-emerald-500/15 text-emerald-300 border-emerald-500/30 font-mono">
                              运行 #{item.pid}
                            </span>
                          ) : item.disabled ? (
                            <span className="text-[10px] px-1.5 py-0.5 rounded border bg-slate-500/15 text-slate-500 border-slate-500/25 font-mono">
                              已禁用
                            </span>
                          ) : item.loaded ? (
                            <span className="text-[10px] px-1.5 py-0.5 rounded border bg-emerald-500/10 text-emerald-300/90 border-emerald-500/25 font-mono">
                              已启用
                            </span>
                          ) : (
                            <span className="text-[10px] px-1.5 py-0.5 rounded border bg-white/[0.04] text-slate-400 border-white/[0.08] font-mono">
                              待机
                            </span>
                          )}
                        </div>

                        <div className="flex items-center justify-end gap-1">
                          {item.plist_path && (
                            <button
                              title="在 Finder 中定位"
                              onClick={() => onRevealPath(item.plist_path)}
                              className="p-1 rounded hover:bg-white/[0.08] text-slate-400 hover:text-slate-200 cursor-pointer"
                            >
                              <FolderOpen className="w-3.5 h-3.5" />
                            </button>
                          )}
                          {item.scope !== "login_item" && (
                            <button
                              title="修改启动属性 (RunAtLoad / KeepAlive)"
                              disabled={busy}
                              onClick={() => handleOpenStartupEdit(item)}
                              className={`p-1 rounded transition cursor-pointer ${
                                isEditing
                                  ? "bg-cyan-500/25 text-cyan-200"
                                  : "hover:bg-white/[0.08] text-slate-400 hover:text-cyan-300"
                              }`}
                            >
                              <SlidersHorizontal className="w-3.5 h-3.5" />
                            </button>
                          )}
                          <button
                            title={
                              item.scope === "login_item"
                                ? "从登录项移除"
                                : item.disabled || !item.loaded
                                  ? `启用${item.requires_admin ? "（需管理员密码）" : ""}`
                                  : `禁用${item.requires_admin ? "（需管理员密码）" : ""}`
                            }
                            disabled={busy}
                            onClick={() => handleToggleStartup(item)}
                            className={`p-1 rounded transition cursor-pointer ${
                              item.scope === "login_item"
                                ? "hover:bg-amber-500/20 text-emerald-400 hover:text-amber-300"
                                : item.disabled || !item.loaded
                                  ? "hover:bg-emerald-500/20 text-slate-400 hover:text-emerald-300"
                                  : "hover:bg-amber-500/20 text-emerald-400 hover:text-amber-300"
                            }`}
                          >
                            {busy ? (
                              <Loader2 className="w-3.5 h-3.5 animate-spin" />
                            ) : (
                              <Power className="w-3.5 h-3.5" />
                            )}
                          </button>
                          <button
                            title={
                              item.scope === "login_item"
                                ? "移除该登录自启项"
                                : `卸载并将配置移入废纸篓${item.requires_admin ? "（需管理员密码）" : ""}`
                            }
                            disabled={busy}
                            onClick={() => handleTrashStartup(item)}
                            className="p-1 rounded hover:bg-rose-500/20 text-slate-400 hover:text-rose-400 cursor-pointer"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      </div>

                      {/* Inline Startup Property Editor */}
                      {isEditing && (
                        <div className="px-4 py-3 bg-black/25 border-t border-white/[0.05] flex flex-wrap items-center justify-between gap-3 text-[11px]">
                          <div className="space-y-1 min-w-0 flex-1">
                            <div className="text-slate-300">{item.description}</div>
                            <div className="text-[10px] font-mono text-slate-500 truncate">
                              Plist: {item.plist_path}
                            </div>
                          </div>

                          <div className="flex flex-wrap items-center gap-3 shrink-0">
                            <label className="flex items-center gap-1.5 text-slate-200 cursor-pointer">
                              <input
                                type="checkbox"
                                checked={editRunAtLoad}
                                onChange={(e) => setEditRunAtLoad(e.target.checked)}
                                className="accent-cyan-400 cursor-pointer"
                              />
                              开机自动运行 (RunAtLoad)
                            </label>
                            <label className="flex items-center gap-1.5 text-slate-200 cursor-pointer">
                              <input
                                type="checkbox"
                                checked={editKeepAlive}
                                onChange={(e) => setEditKeepAlive(e.target.checked)}
                                className="accent-cyan-400 cursor-pointer"
                              />
                              崩溃自动重启 (KeepAlive)
                            </label>
                            <button
                              onClick={() => handleSaveStartupOptions(item)}
                              disabled={busy}
                              className="px-3 py-1 rounded-lg bg-cyan-500/20 hover:bg-cyan-500/30 border border-cyan-500/40 text-cyan-200 font-medium transition cursor-pointer disabled:opacity-50"
                            >
                              {busy ? "保存中..." : "保存修改"}
                            </button>
                            <button
                              onClick={() => setEditingStartupId(null)}
                              className="px-2 py-1 rounded-lg text-slate-400 hover:text-slate-200 cursor-pointer"
                            >
                              取消
                            </button>
                          </div>
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
};
