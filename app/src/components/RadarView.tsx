import React, { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Bot,
  Check,
  FolderOpen,
  Ghost,
  Loader2,
  Minus,
  Radar,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { DevAiRadarResult, TrashItemResult } from "../types";
import { formatBytes } from "../format";
import { useSmartSelection } from "../hooks/useSmartSelection";
import { SortDir, SortHeader, nextSortState } from "./SortHeader";

interface RadarViewProps {
  onRevealPath: (path: string) => void;
  onToast: (msg: string) => void;
  onTrashChanged: () => void;
}

export const RadarView: React.FC<RadarViewProps> = ({
  onRevealPath,
  onToast,
  onTrashChanged,
}) => {
  const [data, setData] = useState<DevAiRadarResult | null>(null);
  const [loading, setLoading] = useState(false);
  const [staleDays, setStaleDays] = useState<number>(14);
  const [onlyZombies, setOnlyZombies] = useState(false);
  const [trashing, setTrashing] = useState(false);
  const [shreddingPaths, setShreddingPaths] = useState<Set<string>>(() => new Set());
  const [vanishingPaths, setVanishingPaths] = useState<Set<string>>(() => new Set());
  const [search, setSearch] = useState("");
  const [sortKey, setSortKey] = useState<"size" | "stale" | "name" | "kind">("size");
  const [sortDir, setSortDir] = useState<SortDir>("desc");

  const handleSort = (col: "size" | "stale" | "name" | "kind") => {
    const next = nextSortState(sortKey, sortDir, col, (k) =>
      k === "size" || k === "stale" ? "desc" : "asc"
    );
    setSortKey(next.key);
    setSortDir(next.dir);
  };

  const runScan = useCallback(
    async (days = staleDays) => {
      setLoading(true);
      try {
        const res = await invoke<DevAiRadarResult>("scan_dev_ai_radar_cmd", {
          path: null,
          staleDays: days,
          minMb: 20,
        });
        setData(res);
      } catch (err) {
        onToast(`AI & 僵尸构建雷达扫描失败: ${String(err)}`);
      } finally {
        setLoading(false);
      }
    },
    [staleDays, onToast]
  );

  useEffect(() => {
    runScan(staleDays);
  }, [runScan, staleDays]);

  const visibleBuilds = useMemo(() => {
    const list = data?.zombie_builds ?? [];
    const q = search.trim().toLowerCase();
    const filtered = list.filter((b) => {
      if (onlyZombies && !b.is_zombie) return false;
      if (
        q &&
        !b.project_name.toLowerCase().includes(q) &&
        !b.artifact_name.toLowerCase().includes(q) &&
        !b.path.toLowerCase().includes(q)
      ) {
        return false;
      }
      return true;
    });
    const m = sortDir === "asc" ? 1 : -1;
    return [...filtered].sort((a, b) => {
      switch (sortKey) {
        case "stale":
          return (a.days_stale - b.days_stale) * m || b.size_bytes - a.size_bytes;
        case "name":
          return a.project_name.localeCompare(b.project_name) * m;
        case "kind":
          return a.artifact_kind.localeCompare(b.artifact_kind) * m || b.size_bytes - a.size_bytes;
        case "size":
        default:
          return (a.size_bytes - b.size_bytes) * m;
      }
    });
  }, [data, onlyZombies, search, sortKey, sortDir]);

  const buildPaths = useMemo(() => visibleBuilds.map((b) => b.path), [visibleBuilds]);
  const buildSel = useSmartSelection(buildPaths);

  const selectedBuildBytes = useMemo(() => {
    return visibleBuilds
      .filter((b) => buildSel.isSelected(b.path))
      .reduce((sum, b) => sum + b.size_bytes, 0);
  }, [visibleBuilds, buildSel]);

  const handleTrashSelectedBuilds = async () => {
    const paths = visibleBuilds.filter((b) => buildSel.isSelected(b.path)).map((b) => b.path);
    if (paths.length === 0) return;
    setTrashing(true);
    setShreddingPaths(new Set(paths));
    const startedAt = performance.now();
    try {
      const results = await invoke<TrashItemResult[]>("trash_paths_cmd", {
        paths,
        permanent: false,
      });
      const ok = results.filter((r) => r.success);
      const freed = ok.reduce((s, r) => s + r.reclaimed_bytes, 0);
      onToast(`已将 ${ok.length}/${results.length} 个构建目录移入废纸篓（释放 ${formatBytes(freed)}）`);
      if (ok.length > 0) {
        const minWait = Math.max(0, 260 - (performance.now() - startedAt));
        if (minWait > 0) await new Promise((r) => setTimeout(r, minWait));
        const okSet = new Set(ok.map((r) => r.path));
        setShreddingPaths(new Set());
        setVanishingPaths(okSet);
        await new Promise((r) => setTimeout(r, 440));
        setData((prev) => {
          if (!prev) return prev;
          const nextBuilds = prev.zombie_builds.filter((b) => !okSet.has(b.path));
          const zombies = nextBuilds.filter((b) => b.is_zombie);
          return {
            ...prev,
            zombie_builds: nextBuilds,
            total_builds_bytes: nextBuilds.reduce((s, b) => s + b.size_bytes, 0),
            total_zombie_bytes: zombies.reduce((s, b) => s + b.size_bytes, 0),
            zombie_count: zombies.length,
          };
        });
        buildSel.setKeys(Array.from(okSet), false);
        setVanishingPaths(new Set());
      } else {
        setShreddingPaths(new Set());
      }
      onTrashChanged();
    } catch (err) {
      setShreddingPaths(new Set());
      setVanishingPaths(new Set());
      onToast(String(err));
    } finally {
      setTrashing(false);
    }
  };

  const handleTrashAiModel = async (path: string, name: string) => {
    setTrashing(true);
    setShreddingPaths(new Set([path]));
    const startedAt = performance.now();
    try {
      const results = await invoke<TrashItemResult[]>("trash_paths_cmd", {
        paths: [path],
        permanent: false,
      });
      const ok = results.find((r) => r.success);
      if (ok) {
        onToast(`已移入废纸篓：${name}（释放 ${formatBytes(ok.reclaimed_bytes)}）`);
        const minWait = Math.max(0, 260 - (performance.now() - startedAt));
        if (minWait > 0) await new Promise((r) => setTimeout(r, minWait));
        setShreddingPaths(new Set());
        setVanishingPaths(new Set([path]));
        await new Promise((r) => setTimeout(r, 440));
        setData((prev) => {
          if (!prev) return prev;
          const nextModels = prev.ai_models.filter((m) => m.path !== path);
          return {
            ...prev,
            ai_models: nextModels,
            total_ai_bytes: nextModels.reduce((s, m) => s + m.size_bytes, 0),
          };
        });
        setVanishingPaths(new Set());
        onTrashChanged();
      } else {
        setShreddingPaths(new Set());
        onToast(`清理失败: ${results[0]?.error ?? "未知错误"}`);
      }
    } catch (err) {
      setShreddingPaths(new Set());
      setVanishingPaths(new Set());
      onToast(String(err));
    } finally {
      setTrashing(false);
    }
  };

  return (
    <div className="flex-1 min-h-0 flex flex-col gap-3">
      {/* Top Banner */}
      <div className="rounded-xl border border-violet-500/25 bg-violet-500/[0.06] px-4 py-3 flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-start gap-3">
          <div className="p-2 rounded-lg bg-violet-500/20 text-violet-300 border border-violet-500/35 shrink-0">
            <Radar className="w-4 h-4" />
          </div>
          <div>
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-sm font-semibold text-white">
                AI 模型 & 僵尸项目吞盘雷达
              </span>
              {data && (
                <>
                  <span className="text-[11px] font-mono px-2 py-0.5 rounded bg-amber-500/20 text-amber-200">
                    僵尸构建 {formatBytes(data.total_zombie_bytes)} ({data.zombie_count} 项)
                  </span>
                  <span className="text-[11px] font-mono px-2 py-0.5 rounded bg-violet-500/20 text-violet-200">
                    本地 AI 模型 {formatBytes(data.total_ai_bytes)} ({data.ai_models.length} 个)
                  </span>
                </>
              )}
            </div>
            <p className="text-[11px] text-slate-400 mt-0.5">
              揪出长期未动项目的 <code className="text-slate-300">node_modules / target / .venv / Pods</code>（绝不动源码和 Git），并集中盘点 Ollama / HuggingFace / LM Studio 模型权重
            </p>
          </div>
        </div>

        <div className="flex items-center gap-2">
          <div className="flex items-center rounded-lg bg-white/[0.04] border border-white/[0.08] p-0.5 text-[11px]">
            {[7, 14, 30, 60].map((d) => (
              <button
                key={d}
                onClick={() => setStaleDays(d)}
                className={`px-2 py-1 rounded-md font-mono transition cursor-pointer ${
                  staleDays === d
                    ? "bg-violet-500/25 text-violet-200 font-semibold"
                    : "text-slate-400 hover:text-slate-200"
                }`}
              >
                &ge;{d}天
              </button>
            ))}
          </div>
          <button
            onClick={() => runScan(staleDays)}
            disabled={loading}
            className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs bg-white/[0.06] hover:bg-white/[0.12] border border-white/[0.1] text-slate-200 transition cursor-pointer disabled:opacity-50"
          >
            {loading ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <RefreshCw className="w-3.5 h-3.5" />
            )}
            重新扫描
          </button>
        </div>
      </div>

      {/* Local AI Models Section */}
      {data && data.ai_models.length > 0 && (
        <div className="rounded-xl border border-white/[0.08] bg-white/[0.02] p-3 space-y-2">
          <div className="flex items-center justify-between text-xs font-medium text-white">
            <span className="flex items-center gap-2">
              <Bot className="w-4 h-4 text-violet-400" />
              本机 AI 大模型与权重缓存（{data.ai_models.length} 项 · {formatBytes(data.total_ai_bytes)}）
            </span>
          </div>
          <div className="grid grid-cols-1 md:grid-cols-2 gap-2 max-h-40 overflow-y-auto">
            {data.ai_models.map((m) => (
              <div
                key={m.id}
                className={`flex items-center justify-between gap-2 px-3 py-2 rounded-lg bg-white/[0.025] border border-white/[0.06] ${
                  vanishingPaths.has(m.path)
                    ? "mp-shred-vanish"
                    : shreddingPaths.has(m.path)
                      ? "mp-shredding bg-amber-500/[0.10]"
                      : ""
                }`}
              >
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-violet-500/20 text-violet-200 border border-violet-500/30 shrink-0">
                      {m.provider}
                    </span>
                    <span className="text-xs font-medium text-slate-100 truncate">{m.name}</span>
                  </div>
                  <div className="text-[10px] text-slate-500 truncate mt-0.5">{m.hint}</div>
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                  <span className="text-xs font-mono font-bold text-violet-300">
                    {formatBytes(m.size_bytes)}
                  </span>
                  <button
                    title="在 Finder 中显示"
                    onClick={() => onRevealPath(m.path)}
                    className="p-1 rounded hover:bg-white/[0.08] text-slate-400 hover:text-slate-200 cursor-pointer"
                  >
                    <FolderOpen className="w-3.5 h-3.5" />
                  </button>
                  {m.can_trash && (
                    <button
                      title="移入废纸篓"
                      disabled={trashing}
                      onClick={() => handleTrashAiModel(m.path, m.name)}
                      className="p-1 rounded hover:bg-rose-500/20 text-slate-400 hover:text-rose-300 cursor-pointer"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  )}
                </div>
              </div>
            ))}
          </div>
        </div>
      )}

      {/* Zombie Build Artifacts Table */}
      <div className="flex-1 min-h-0 rounded-xl border border-white/[0.07] bg-white/[0.02] overflow-hidden flex flex-col">
        {/* Bulk Toolbar */}
        <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 border-b border-white/[0.06] bg-white/[0.02] text-xs">
          <div className="flex items-center gap-2">
            <button
              onClick={buildSel.toggleAll}
              className="flex items-center gap-1.5 text-[11px] text-slate-300 hover:text-white cursor-pointer"
            >
              <span
                className={`w-4 h-4 rounded border flex items-center justify-center ${
                  buildSel.allSelected
                    ? "bg-cyan-500 border-cyan-400 text-slate-950"
                    : buildSel.someSelected
                      ? "bg-cyan-500/30 border-cyan-400 text-cyan-200"
                      : "border-white/20"
                }`}
              >
                {buildSel.allSelected ? (
                  <Check className="w-3 h-3" />
                ) : buildSel.someSelected ? (
                  <Minus className="w-3 h-3" />
                ) : null}
              </span>
              全选 ({buildSel.selectedCount}/{visibleBuilds.length})
            </button>

            <button
              onClick={() => {
                const zombiePaths = visibleBuilds.filter((b) => b.is_zombie).map((b) => b.path);
                buildSel.setKeys(zombiePaths, true);
              }}
              className="px-2 py-0.5 rounded bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/30 text-amber-200 text-[11px] cursor-pointer"
            >
              一键勾选全部僵尸构建
            </button>

            <button
              onClick={() => setOnlyZombies((v) => !v)}
              className={`px-2 py-0.5 rounded border text-[11px] cursor-pointer ${
                onlyZombies
                  ? "bg-violet-500/20 border-violet-500/40 text-violet-200"
                  : "bg-white/[0.03] border-white/[0.08] text-slate-400"
              }`}
            >
              仅看僵尸 (&ge;{staleDays}天未改)
            </button>

            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="筛项目名或路径..."
              className="px-2 py-0.5 text-[11px] w-36 rounded bg-white/[0.04] border border-white/[0.08] text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-violet-500/50"
            />
          </div>

          <div className="flex items-center gap-3">
            <div className="flex items-center gap-2 text-[11px]">
              <SortHeader label="项目" column="name" activeColumn={sortKey} dir={sortDir} onSort={handleSort} />
              <SortHeader label="类型" column="kind" activeColumn={sortKey} dir={sortDir} onSort={handleSort} />
              <SortHeader label="未动天数" column="stale" activeColumn={sortKey} dir={sortDir} onSort={handleSort} />
              <SortHeader label="大小" column="size" activeColumn={sortKey} dir={sortDir} onSort={handleSort} />
            </div>
            {buildSel.selectedCount > 0 && (
              <button
                onClick={handleTrashSelectedBuilds}
                disabled={trashing}
                className="flex items-center gap-1.5 px-3 py-1 rounded-lg text-xs font-medium bg-rose-500/20 hover:bg-rose-500/30 border border-rose-500/40 text-rose-200 transition cursor-pointer disabled:opacity-50"
              >
                {trashing ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <Trash2 className="w-3.5 h-3.5" />
                )}
                移入废纸篓 ({formatBytes(selectedBuildBytes)})
              </button>
            )}
          </div>
        </div>

        <div className="flex-1 overflow-y-auto divide-y divide-white/[0.04] select-none">
          {loading && !data ? (
            <div className="h-44 flex items-center justify-center gap-2 text-xs text-slate-400">
              <Loader2 className="w-4 h-4 animate-spin text-violet-400" />
              正在扫描项目构建产物与本地 AI 模型...
            </div>
          ) : visibleBuilds.length === 0 ? (
            <div className="h-36 flex flex-col items-center justify-center gap-1 text-xs text-slate-500">
              <Ghost className="w-5 h-5 text-slate-600" />
              <span>未发现超过 20 MB 的匹配构建目录（很干净！）</span>
            </div>
          ) : (
            visibleBuilds.map((b, idx) => {
              const checked = buildSel.isSelected(b.path);
              return (
                <div
                  key={b.id}
                  onMouseDown={(e) => buildSel.handlePaintStart(idx, b.path, e)}
                  onMouseEnter={() => buildSel.handlePaintEnter(idx)}
                  onClick={(e) => buildSel.handleClick(idx, b.path, e)}
                  className={`px-3.5 py-2 flex items-center justify-between gap-3 transition cursor-pointer ${
                    checked ? "bg-cyan-500/[0.09]" : "hover:bg-white/[0.03]"
                  } ${
                    vanishingPaths.has(b.path)
                      ? "mp-shred-vanish"
                      : shreddingPaths.has(b.path)
                        ? "mp-shredding bg-amber-500/[0.10] border-l-2 border-l-amber-400"
                        : ""
                  }`}
                >
                  <div className="flex items-center gap-2.5 min-w-0 flex-1">
                    <span
                      className={`w-4 h-4 rounded border flex items-center justify-center shrink-0 ${
                        checked
                          ? "bg-cyan-500 border-cyan-400 text-slate-950"
                          : "border-white/20"
                      }`}
                    >
                      {checked && <Check className="w-3 h-3" />}
                    </span>

                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-xs font-semibold text-slate-100">
                          {b.project_name}
                        </span>
                        <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-white/[0.06] text-cyan-300">
                          {b.artifact_name}
                        </span>
                        <span
                          className={`text-[10px] font-mono px-1.5 py-0.5 rounded border ${
                            b.is_zombie
                              ? "bg-amber-500/15 text-amber-300 border-amber-500/35"
                              : "bg-emerald-500/15 text-emerald-300 border-emerald-500/30"
                          }`}
                        >
                          {b.is_zombie
                            ? `🧟 僵尸 · ${b.days_stale} 天未改`
                            : `活跃 · ${b.days_stale} 天前`}
                        </span>
                        <span className="text-[10px] text-slate-500">{b.artifact_kind}</span>
                      </div>
                      <div className="text-[10px] font-mono text-slate-500 truncate mt-0.5">
                        {b.path}
                      </div>
                    </div>
                  </div>

                  <div
                    className="flex items-center gap-2 shrink-0"
                    onMouseDown={(e) => e.stopPropagation()}
                  >
                    <span className="text-xs font-mono font-bold tabular-nums text-slate-200">
                      {formatBytes(b.size_bytes)}
                    </span>
                    <button
                      title="在 Finder 中打开"
                      onClick={() => onRevealPath(b.path)}
                      className="p-1.5 rounded-lg hover:bg-white/[0.08] text-slate-400 hover:text-slate-200 cursor-pointer"
                    >
                      <FolderOpen className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
};
