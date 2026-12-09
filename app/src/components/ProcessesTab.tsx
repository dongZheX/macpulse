import React, { useState } from "react";
import {
  ChevronDown,
  ChevronRight,
  FolderOpen,
  Play,
  Search,
  Skull,
  Snowflake,
  XCircle,
} from "lucide-react";
import { AppGroup, ProcessCategory, ProcessSnapshot } from "../types";
import { formatBytes } from "../format";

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

  const groups = (snapshot?.groups ?? []).filter(
    (g) => category === "all" || g.category === category
  );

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
                onClick={() => onSortChange(s.id)}
                className={`px-2 py-1 rounded-md transition cursor-pointer ${
                  sort === s.id
                    ? "bg-cyan-500/20 text-cyan-200 font-medium"
                    : "text-slate-400 hover:text-slate-200"
                }`}
              >
                {s.label}
              </button>
            ))}
          </div>
        </div>
      </div>

      {/* Table */}
      <div className="flex-1 min-h-0 rounded-xl border border-white/[0.07] bg-white/[0.02] overflow-hidden flex flex-col">
        <div className="grid grid-cols-[1fr_68px_62px_84px_98px_132px] px-3.5 py-2 text-[11px] font-medium text-slate-500 border-b border-white/[0.06] bg-white/[0.02]">
          <span>APPLICATION / PROCESS TREE</span>
          <span>TYPE</span>
          <span className="text-right">PROCS</span>
          <span className="text-right">CPU %</span>
          <span className="text-right">MEMORY</span>
          <span className="text-right">ACTIONS</span>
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
                    <button
                      title={
                        g.is_frozen
                          ? `恢复运行 ${g.name} (SIGCONT)`
                          : `冻结 ${g.name} 使其 CPU 归零且保留现场 (SIGSTOP)`
                      }
                      onClick={() => onFreezeGroup(g, !g.is_frozen)}
                      className={`p-1 rounded transition cursor-pointer ${
                        g.is_frozen
                          ? "bg-sky-500/20 text-sky-300 hover:bg-sky-500/35"
                          : "hover:bg-sky-500/20 text-slate-400 hover:text-sky-300"
                      }`}
                    >
                      {g.is_frozen ? (
                        <Play className="w-3.5 h-3.5" />
                      ) : (
                        <Snowflake className="w-3.5 h-3.5" />
                      )}
                    </button>
                    <button
                      title={`Terminate ${g.name} (SIGTERM)`}
                      onClick={() => onKillGroup(g, false)}
                      className="p-1 rounded hover:bg-amber-500/20 text-slate-400 hover:text-amber-300 transition cursor-pointer"
                    >
                      <XCircle className="w-3.5 h-3.5" />
                    </button>
                    <button
                      title={`Force Kill ${g.name} (SIGKILL)`}
                      onClick={() => onKillGroup(g, true)}
                      className="p-1 rounded hover:bg-rose-500/20 text-slate-400 hover:text-rose-400 transition cursor-pointer"
                    >
                      <Skull className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>

                {/* Expanded child processes */}
                {isOpen && (
                  <div className="bg-black/25 border-t border-white/[0.04] divide-y divide-white/[0.03]">
                    {g.processes.slice(0, 25).map((p) => (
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
                          <button
                            title={p.frozen ? `恢复 PID ${p.pid} (SIGCONT)` : `冻结 PID ${p.pid} (SIGSTOP)`}
                            onClick={() => onFreezePid(p.pid, p.name, !p.frozen)}
                            className={`p-1 rounded cursor-pointer ${
                              p.frozen
                                ? "bg-sky-500/20 text-sky-300 hover:bg-sky-500/35"
                                : "hover:bg-sky-500/20 text-slate-500 hover:text-sky-300"
                            }`}
                          >
                            {p.frozen ? (
                              <Play className="w-3 h-3" />
                            ) : (
                              <Snowflake className="w-3 h-3" />
                            )}
                          </button>
                          <button
                            title={`Quit PID ${p.pid}`}
                            onClick={() => onKillPid(p.pid, p.name, false)}
                            className="p-1 rounded hover:bg-amber-500/20 text-slate-500 hover:text-amber-300 cursor-pointer"
                          >
                            <XCircle className="w-3 h-3" />
                          </button>
                          <button
                            title={`Force Kill PID ${p.pid}`}
                            onClick={() => onKillPid(p.pid, p.name, true)}
                            className="p-1 rounded hover:bg-rose-500/20 text-slate-500 hover:text-rose-400 cursor-pointer"
                          >
                            <Skull className="w-3 h-3" />
                          </button>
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
