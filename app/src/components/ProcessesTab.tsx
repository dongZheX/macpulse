import React, { useEffect, useMemo, useState } from "react";
import {
  ChevronDown,
  ChevronRight,
  FolderOpen,
  Play,
  Search,
  Shield,
  Skull,
  Snowflake,
  XCircle,
} from "lucide-react";
import { AppGroup, ProcessCategory, ProcessSnapshot } from "../types";
import { formatBytes } from "../format";
import { SortDir, SortHeader, nextSortState } from "./SortHeader";

const PROTECTED_CORE_PROCS = new Set([
  "kernel_task",
  "launchd",
  "windowserver",
  "loginwindow",
  "finder",
  "dock",
  "systemuiserver",
  "controlcenter",
  "coreaudiod",
  "securityagent",
  "authd",
  "opendirectoryd",
  "mds",
  "mds_stores",
  "diskarbitrationd",
  "powerd",
  "bluetoothd",
  "configd",
  "fseventsd",
  "mdnsresponder",
  "sshd",
  "cupsd",
  "macpulse",
  "macpulse-app",
]);

function isProtectedCoreName(name: string): boolean {
  return PROTECTED_CORE_PROCS.has(name.trim().toLowerCase());
}

interface ProcessesTabProps {
  snapshot: ProcessSnapshot | null;
  sort: "cpu" | "memory" | "count" | "name";
  onSortChange: (sort: "cpu" | "memory" | "count" | "name") => void;
  filter: string;
  onFilterChange: (q: string) => void;
  onFreezeGroup: (group: AppGroup, freeze: boolean) => void;
  onFreezePid: (pid: number, name: string, freeze: boolean) => void;
  onKillGroup: (group: AppGroup, force: boolean) => void;
  onKillPid: (pid: number, name: string, force: boolean) => void;
  onRevealPath: (path: string) => void;
}

export const ProcessesTab: React.FC<ProcessesTabProps> = ({
  snapshot,
  sort,
  onSortChange,
  filter,
  onFilterChange,
  onFreezeGroup,
  onFreezePid,
  onKillGroup,
  onKillPid,
  onRevealPath,
}) => {
  const [category, setCategory] = useState<"all" | ProcessCategory>("all");
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [confirmAction, setConfirmAction] = useState<string | null>(null);
  const [sortCol, setSortCol] = useState<"name" | "category" | "count" | "cpu" | "memory">(sort);
  const [sortDir, setSortDir] = useState<SortDir>(sort === "name" ? "asc" : "desc");

  useEffect(() => {
    if (sortCol !== "category" && sort !== sortCol) {
      setSortCol(sort);
      setSortDir(sort === "name" ? "asc" : "desc");
    }
  }, [sort]);

  const handleColumnSort = (col: "name" | "category" | "count" | "cpu" | "memory") => {
    const next = nextSortState(sortCol, sortDir, col, (k) =>
      k === "name" || k === "category" ? "asc" : "desc"
    );
    setSortCol(next.key);
    setSortDir(next.dir);
    if (col !== "category" && col !== sort) {
      onSortChange(col);
    }
  };

  useEffect(() => {
    if (!confirmAction) return;
    const t = setTimeout(() => setConfirmAction(null), 3500);
    return () => clearTimeout(t);
  }, [confirmAction]);

  const guardedAction = (key: string, needsConfirm: boolean, run: () => void) => {
    if (!needsConfirm || confirmAction === key) {
      setConfirmAction(null);
      run();
    } else {
      setConfirmAction(key);
    }
  };

  const groups = useMemo(() => {
    const filtered = (snapshot?.groups ?? []).filter(
      (g) => category === "all" || g.category === category
    );
    const mult = sortDir === "asc" ? 1 : -1;
    return [...filtered].sort((a, b) => {
      switch (sortCol) {
        case "name":
          return a.name.localeCompare(b.name) * mult;
        case "category": {
          const cmp = a.category.localeCompare(b.category);
          return cmp !== 0 ? cmp * mult : (b.cpu_percent - a.cpu_percent);
        }
        case "count":
          return (a.process_count - b.process_count) * mult || b.memory_bytes - a.memory_bytes;
        case "memory":
          return (a.memory_bytes - b.memory_bytes) * mult;
        case "cpu":
        default:
          return (a.cpu_percent - b.cpu_percent) * mult || b.memory_bytes - a.memory_bytes;
      }
    });
  }, [snapshot, category, sortCol, sortDir]);

  const toggleExpand = (id: string) => {
    setExpanded((prev) => ({ ...prev, [id]: !prev[id] }));
  };

  const badgeForCat = (cat: ProcessCategory) => {
    switch (cat) {
      case "app":
        return "bg-cyan-500/15 text-cyan-300 border-cyan-500/25";
      case "dev":
        return "bg-emerald-500/15 text-emerald-300 border-emerald-500/25";
      case "system":
        return "bg-slate-500/15 text-slate-400 border-slate-500/25";
    }
  };

  return (
    <div className="flex flex-col h-full gap-3">
      {/* Toolbar */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 flex-1 min-w-[220px]">
          <div className="relative flex-1 max-w-xs">
            <Search className="w-3.5 h-3.5 text-slate-500 absolute left-2.5 top-1/2 -translate-y-1/2" />
            <input
              type="text"
              value={filter}
              onChange={(e) => onFilterChange(e.target.value)}
              placeholder="Filter apps, PID, or command..."
              className="w-full pl-8 pr-3 py-1.5 text-xs rounded-lg bg-white/[0.04] border border-white/[0.08] text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-cyan-500/50"
            />
          </div>

          <div className="flex items-center rounded-lg bg-white/[0.03] border border-white/[0.07] p-0.5 text-[11px]">
            {(["all", "app", "dev", "system"] as const).map((cat) => (
              <button
                key={cat}
                onClick={() => setCategory(cat)}
                className={`px-2.5 py-1 rounded-md capitalize transition cursor-pointer ${
                  category === cat
                    ? "bg-white/[0.12] text-white font-medium"
                    : "text-slate-400 hover:text-slate-200"
                }`}
              >
                {cat === "all" ? "All" : cat}
              </button>
            ))}
          </div>
        </div>

        <div className="flex items-center gap-2 text-xs">
          <span className="text-slate-500 font-mono text-[11px]">
            {snapshot
              ? `${snapshot.total_processes} procs → ${groups.length} groups`
              : "Loading..."}
          </span>
          <div className="flex items-center rounded-lg bg-white/[0.03] border border-white/[0.07] p-0.5 text-[11px]">
            {(
              [
                { id: "cpu", label: "CPU" },
                { id: "memory", label: "Memory" },
                { id: "count", label: "Procs" },
                { id: "name", label: "Name" },
              ] as const
            ).map((s) => (
              <button
                key={s.id}
                onClick={() => handleColumnSort(s.id)}
                className={`px-2 py-1 rounded-md transition cursor-pointer ${
                  sortCol === s.id
                    ? "bg-cyan-500/20 text-cyan-200 font-medium"
                    : "text-slate-400 hover:text-slate-200"
                }`}
              >
                {s.label}
                {sortCol === s.id ? (sortDir === "asc" ? " ↑" : " ↓") : ""}
              </button>
            ))}
          </div>
        </div>
      </div>

      {/* Table */}
      <div className="flex-1 min-h-0 rounded-xl border border-white/[0.07] bg-white/[0.02] overflow-hidden flex flex-col">
        <div className="grid grid-cols-[1fr_68px_62px_84px_98px_132px] px-3.5 py-2 text-[11px] font-medium text-slate-500 border-b border-white/[0.06] bg-white/[0.02]">
          <SortHeader
            label="应用 / 进程树"
            column="name"
            activeColumn={sortCol}
            dir={sortDir}
            onSort={handleColumnSort}
          />
          <SortHeader
            label="类型"
            column="category"
            activeColumn={sortCol}
            dir={sortDir}
            onSort={handleColumnSort}
          />
          <SortHeader
            label="进程数"
            column="count"
            activeColumn={sortCol}
            dir={sortDir}
            onSort={handleColumnSort}
            align="right"
          />
          <SortHeader
            label="CPU %"
            column="cpu"
            activeColumn={sortCol}
            dir={sortDir}
            onSort={handleColumnSort}
            align="right"
          />
          <SortHeader
            label="内存"
            column="memory"
            activeColumn={sortCol}
            dir={sortDir}
            onSort={handleColumnSort}
            align="right"
          />
          <span className="text-right">操作</span>
        </div>

        <div className="flex-1 overflow-y-auto divide-y divide-white/[0.04]">
          {groups.slice(0, 120).map((g) => {
            const isOpen = !!expanded[g.id];
            const canExpand = g.process_count > 1;
            return (
              <div key={g.id}>
                <div
                  onClick={() => canExpand && toggleExpand(g.id)}
                  className={`grid grid-cols-[1fr_68px_62px_84px_98px_132px] items-center px-3.5 py-2 text-xs hover:bg-white/[0.035] transition ${
                    canExpand ? "cursor-pointer" : ""
                  } ${g.is_frozen ? "bg-sky-500/[0.06]" : ""}`}
                >
                  <div className="flex items-center gap-2 min-w-0 pr-2">
                    <span className="w-4 h-4 flex items-center justify-center text-slate-500 shrink-0">
                      {canExpand ? (
                        isOpen ? (
                          <ChevronDown className="w-3.5 h-3.5" />
                        ) : (
                          <ChevronRight className="w-3.5 h-3.5" />
                        )
                      ) : (
                        <span className="w-1.5 h-1.5 rounded-full bg-slate-700" />
                      )}
                    </span>
                    <span className="font-medium text-slate-100 truncate">{g.name}</span>
                    {g.frozen_count > 0 && (
                      <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-sky-500/20 text-sky-300 border border-sky-500/35 shrink-0">
                        ❄️ {g.is_frozen ? "已冻结" : `${g.frozen_count} 冻结`}
                      </span>
                    )}
                    <span className="text-[10px] font-mono text-slate-500 shrink-0">
                      #{g.main_pid}
                    </span>
                  </div>

                  <div>
                    <span
                      className={`text-[10px] px-1.5 py-0.5 rounded border uppercase font-mono ${badgeForCat(
                        g.category
                      )}`}
                    >
                      {g.category}
                    </span>
                  </div>

                  <div className="text-right font-mono tabular-nums text-slate-400">
                    {g.process_count}
                  </div>

                  <div
                    className={`text-right font-mono tabular-nums ${
                      g.cpu_percent >= 50
                        ? "text-rose-400 font-semibold"
                        : g.cpu_percent >= 15
                          ? "text-amber-300"
                          : "text-slate-300"
                    }`}
                  >
                    {g.cpu_percent.toFixed(1)}%
                  </div>

                  <div className="text-right font-mono tabular-nums text-slate-200">
                    {formatBytes(g.memory_bytes)}
                  </div>

                  <div
                    className="flex items-center justify-end gap-1"
                    onClick={(e) => e.stopPropagation()}
                  >
                    {g.bundle_path && (
                      <button
                        title={`Reveal ${g.bundle_path}`}
                        onClick={() => onRevealPath(g.bundle_path!)}
                        className="p-1 rounded hover:bg-white/[0.08] text-slate-400 hover:text-slate-200 transition cursor-pointer"
                      >
                        <FolderOpen className="w-3.5 h-3.5" />
                      </button>
                    )}
                    {isProtectedCoreName(g.name) ? (
                      <span
                        title="受保护的 macOS 核心系统进程（已禁止结束或冻结）"
                        className="p-1 text-emerald-400/70"
                      >
                        <Shield className="w-3.5 h-3.5" />
                      </span>
                    ) : (
                      <>
                        <button
                          title={
                            g.is_frozen
                              ? `恢复运行 ${g.name} (SIGCONT)`
                              : g.category === "system"
                                ? `冻结系统进程 ${g.name}（需二次点击确认）`
                                : `冻结 ${g.name} 使其 CPU 归零且保留现场 (SIGSTOP)`
                          }
                          onClick={() =>
                            guardedAction(
                              `fg:${g.id}`,
                              !g.is_frozen && g.category === "system",
                              () => onFreezeGroup(g, !g.is_frozen)
                            )
                          }
                          className={`p-1 rounded transition cursor-pointer ${
                            confirmAction === `fg:${g.id}`
                              ? "bg-sky-500 text-slate-950 font-semibold px-1.5 text-[10px]"
                              : g.is_frozen
                                ? "bg-sky-500/20 text-sky-300 hover:bg-sky-500/35"
                                : "hover:bg-sky-500/20 text-slate-400 hover:text-sky-300"
                          }`}
                        >
                          {confirmAction === `fg:${g.id}` ? (
                            "确认冻结?"
                          ) : g.is_frozen ? (
                            <Play className="w-3.5 h-3.5" />
                          ) : (
                            <Snowflake className="w-3.5 h-3.5" />
                          )}
                        </button>
                        <button
                          title={
                            g.category === "system"
                              ? `结束系统进程 ${g.name}（需二次点击确认）`
                              : `Terminate ${g.name} (SIGTERM)`
                          }
                          onClick={() =>
                            guardedAction(
                              `tg:${g.id}`,
                              g.category === "system",
                              () => onKillGroup(g, false)
                            )
                          }
                          className={`p-1 rounded transition cursor-pointer ${
                            confirmAction === `tg:${g.id}`
                              ? "bg-amber-500 text-slate-950 font-semibold px-1.5 text-[10px]"
                              : "hover:bg-amber-500/20 text-slate-400 hover:text-amber-300"
                          }`}
                        >
                          {confirmAction === `tg:${g.id}` ? (
                            "确认?"
                          ) : (
                            <XCircle className="w-3.5 h-3.5" />
                          )}
                        </button>
                        <button
                          title={`强制结束 ${g.name} (SIGKILL，需二次点击确认)`}
                          onClick={() =>
                            guardedAction(`kg:${g.id}`, true, () => onKillGroup(g, true))
                          }
                          className={`p-1 rounded transition cursor-pointer ${
                            confirmAction === `kg:${g.id}`
                              ? "bg-rose-500 text-white font-semibold px-1.5 text-[10px]"
                              : "hover:bg-rose-500/20 text-slate-400 hover:text-rose-400"
                          }`}
                        >
                          {confirmAction === `kg:${g.id}` ? (
                            "强杀?"
                          ) : (
                            <Skull className="w-3.5 h-3.5" />
                          )}
                        </button>
                      </>
                    )}
                  </div>
                </div>

                {/* Expanded child processes */}
                {isOpen && (
                  <div className="bg-black/25 border-t border-white/[0.04] divide-y divide-white/[0.03]">
                    {[...g.processes]
                      .sort((a, b) => {
                        const m = sortDir === "asc" ? 1 : -1;
                        if (sortCol === "name") return a.name.localeCompare(b.name) * m;
                        if (sortCol === "memory") return (a.memory_bytes - b.memory_bytes) * m;
                        return (a.cpu_percent - b.cpu_percent) * m || b.memory_bytes - a.memory_bytes;
                      })
                      .slice(0, 25)
                      .map((p) => (
                      <div
                        key={p.pid}
                        className={`grid grid-cols-[1fr_68px_62px_84px_98px_132px] items-center px-3.5 py-1.5 text-[11px] hover:bg-white/[0.025] ${
                          p.frozen ? "bg-sky-500/[0.06]" : ""
                        }`}
                      >
                        <div className="pl-7 pr-3 min-w-0">
                          <div className="flex items-center gap-2">
                            <span className="text-slate-300 truncate">{p.name}</span>
                            {p.frozen && (
                              <span className="text-[9px] font-mono px-1 rounded bg-sky-500/20 text-sky-300">
                                ❄️ 冻结
                              </span>
                            )}
                            <span className="font-mono text-slate-500">PID {p.pid}</span>
                          </div>
                          <div className="text-[10px] font-mono text-slate-500 truncate">
                            {p.cmd}
                          </div>
                        </div>
                        <span className="text-slate-600 font-mono text-[10px]">{p.status}</span>
                        <span />
                        <span className="text-right font-mono tabular-nums text-slate-400">
                          {p.cpu_percent.toFixed(1)}%
                        </span>
                        <span className="text-right font-mono tabular-nums text-slate-400">
                          {formatBytes(p.memory_bytes)}
                        </span>
                        <div className="flex items-center justify-end gap-1">
                          {isProtectedCoreName(p.name) ? (
                            <span title="受保护核心进程" className="p-1 text-emerald-400/70">
                              <Shield className="w-3 h-3" />
                            </span>
                          ) : (
                            <>
                              <button
                                title={p.frozen ? `恢复 PID ${p.pid} (SIGCONT)` : `冻结 PID ${p.pid} (SIGSTOP)`}
                                onClick={() =>
                                  guardedAction(
                                    `fp:${p.pid}`,
                                    !p.frozen && p.category === "system",
                                    () => onFreezePid(p.pid, p.name, !p.frozen)
                                  )
                                }
                                className={`p-1 rounded cursor-pointer ${
                                  confirmAction === `fp:${p.pid}`
                                    ? "bg-sky-500 text-slate-950 font-semibold px-1 text-[9px]"
                                    : p.frozen
                                      ? "bg-sky-500/20 text-sky-300 hover:bg-sky-500/35"
                                      : "hover:bg-sky-500/20 text-slate-500 hover:text-sky-300"
                                }`}
                              >
                                {confirmAction === `fp:${p.pid}` ? (
                                  "冻结?"
                                ) : p.frozen ? (
                                  <Play className="w-3 h-3" />
                                ) : (
                                  <Snowflake className="w-3 h-3" />
                                )}
                              </button>
                              <button
                                title={`Quit PID ${p.pid}`}
                                onClick={() =>
                                  guardedAction(
                                    `tp:${p.pid}`,
                                    p.category === "system",
                                    () => onKillPid(p.pid, p.name, false)
                                  )
                                }
                                className={`p-1 rounded cursor-pointer ${
                                  confirmAction === `tp:${p.pid}`
                                    ? "bg-amber-500 text-slate-950 font-semibold px-1 text-[9px]"
                                    : "hover:bg-amber-500/20 text-slate-500 hover:text-amber-300"
                                }`}
                              >
                                {confirmAction === `tp:${p.pid}` ? (
                                  "确认?"
                                ) : (
                                  <XCircle className="w-3 h-3" />
                                )}
                              </button>
                              <button
                                title={`强制结束 PID ${p.pid} (SIGKILL，需二次确认)`}
                                onClick={() =>
                                  guardedAction(`kp:${p.pid}`, true, () =>
                                    onKillPid(p.pid, p.name, true)
                                  )
                                }
                                className={`p-1 rounded cursor-pointer ${
                                  confirmAction === `kp:${p.pid}`
                                    ? "bg-rose-500 text-white font-semibold px-1 text-[9px]"
                                    : "hover:bg-rose-500/20 text-slate-500 hover:text-rose-400"
                                }`}
                              >
                                {confirmAction === `kp:${p.pid}` ? (
                                  "强杀?"
                                ) : (
                                  <Skull className="w-3 h-3" />
                                )}
                              </button>
                            </>
                          )}
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
};
