import React, { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Box,
  Database,
  FolderOpen,
  HardDrive,
  Loader2,
  MessageSquare,
  RefreshCw,
  ScanSearch,
  Sparkles,
  Trash2,
} from "lucide-react";
import {
  SnapshotActionResult,
  SystemDataXrayResult,
  TrashItemResult,
  XrayCategory,
} from "../types";
import { formatBytes } from "../format";
import { SortDir, SortHeader, nextSortState } from "./SortHeader";

interface XrayViewProps {
  onRevealPath: (path: string) => void;
  onToast: (msg: string) => void;
  onTrashChanged: () => void;
}

const CAT_BADGE: Record<XrayCategory, { label: string; cls: string }> = {
  im_container: {
    label: "聊天/IM 容器",
    cls: "bg-emerald-500/15 text-emerald-300 border-emerald-500/30",
  },
  dev_vm: {
    label: "开发/虚拟机",
    cls: "bg-violet-500/15 text-violet-300 border-violet-500/30",
  },
  backup_system: {
    label: "备份与系统",
    cls: "bg-amber-500/15 text-amber-300 border-amber-500/30",
  },
  container_bloat: {
    label: "膨胀沙盒",
    cls: "bg-cyan-500/15 text-cyan-300 border-cyan-500/30",
  },
  snapshot: {
    label: "APFS 快照",
    cls: "bg-sky-500/15 text-sky-300 border-sky-500/30",
  },
};

export const XrayView: React.FC<XrayViewProps> = ({
  onRevealPath,
  onToast,
  onTrashChanged,
}) => {
  const [data, setData] = useState<SystemDataXrayResult | null>(null);
  const [loading, setLoading] = useState(false);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [shreddingPaths, setShreddingPaths] = useState<Set<string>>(() => new Set());
  const [vanishingPaths, setVanishingPaths] = useState<Set<string>>(() => new Set());
  const [catFilter, setCatFilter] = useState<"all" | XrayCategory>("all");
  const [search, setSearch] = useState("");
  const [sortKey, setSortKey] = useState<"size" | "files" | "name" | "category">("size");
  const [sortDir, setSortDir] = useState<SortDir>("desc");

  const handleSort = (col: "size" | "files" | "name" | "category") => {
    const next = nextSortState(sortKey, sortDir, col, (k) =>
      k === "size" || k === "files" ? "desc" : "asc"
    );
    setSortKey(next.key);
    setSortDir(next.dir);
  };

  const runScan = useCallback(async () => {
    setLoading(true);
    try {
      const res = await invoke<SystemDataXrayResult>("scan_system_data_xray_cmd", {
        minMb: 30,
      });
      setData(res);
    } catch (err) {
      onToast(`系统数据透视失败: ${String(err)}`);
    } finally {
      setLoading(false);
    }
  }, [onToast]);

  useEffect(() => {
    runScan();
  }, [runScan]);

  const handleThinSnapshots = async () => {
    setBusyId("thin-snap");
    try {
      const res = await invoke<SnapshotActionResult>("thin_local_snapshots_cmd");
      onToast(res.message);
      await runScan();
    } catch (err) {
      onToast(String(err));
    } finally {
      setBusyId(null);
    }
  };

  const handleDeleteSnapshot = async (dateTag: string) => {
    setBusyId(`snap-${dateTag}`);
    try {
      const res = await invoke<SnapshotActionResult>("delete_tm_snapshot_cmd", {
        dateTag,
      });
      onToast(res.message);
      await runScan();
    } catch (err) {
      onToast(String(err));
    } finally {
      setBusyId(null);
    }
  };

  const handleTrashItem = async (path: string, name: string) => {
    setBusyId(path);
    setShreddingPaths(new Set([path]));
    const startedAt = performance.now();
    try {
      const res = await invoke<TrashItemResult[]>("trash_paths_cmd", {
        paths: [path],
        permanent: false,
      });
      const ok = res.find((r) => r.success);
      if (ok) {
        onToast(`已移入废纸篓：${name}（释放 ${formatBytes(ok.reclaimed_bytes)}）`);
        const minWait = Math.max(0, 260 - (performance.now() - startedAt));
        if (minWait > 0) await new Promise((r) => setTimeout(r, minWait));
        setShreddingPaths(new Set());
        setVanishingPaths(new Set([path]));
        await new Promise((r) => setTimeout(r, 440));
        setData((prev) => {
          if (!prev) return prev;
          const nextItems = prev.items.filter((i) => i.path !== path);
          const sumCat = (cat: XrayCategory) =>
            nextItems.filter((i) => i.category === cat).reduce((s, i) => s + i.size_bytes, 0);
          return {
            ...prev,
            items: nextItems,
            total_decoded_bytes: nextItems.reduce((s, i) => s + i.size_bytes, 0),
            im_bytes: sumCat("im_container"),
            dev_vm_bytes: sumCat("dev_vm"),
            backup_system_bytes: sumCat("backup_system"),
            container_bloat_bytes: sumCat("container_bloat"),
          };
        });
        setVanishingPaths(new Set());
        onTrashChanged();
      } else {
        setShreddingPaths(new Set());
        onToast(`移入废纸篓失败: ${res[0]?.error ?? "权限不足"}`);
      }
    } catch (err) {
      setShreddingPaths(new Set());
      setVanishingPaths(new Set());
      onToast(String(err));
    } finally {
      setBusyId(null);
    }
  };

  const visibleItems = useMemo(() => {
    const q = search.trim().toLowerCase();
    const filtered = (data?.items ?? []).filter((it) => {
      if (catFilter !== "all" && it.category !== catFilter) return false;
      if (
        q &&
        !it.name.toLowerCase().includes(q) &&
        !it.path.toLowerCase().includes(q) &&
        !it.explanation.toLowerCase().includes(q)
      ) {
        return false;
      }
      return true;
    });
    const m = sortDir === "asc" ? 1 : -1;
    return [...filtered].sort((a, b) => {
      switch (sortKey) {
        case "files":
          return (a.file_count - b.file_count) * m;
        case "name":
          return a.name.localeCompare(b.name) * m;
        case "category":
          return a.category.localeCompare(b.category) * m || b.size_bytes - a.size_bytes;
        case "size":
        default:
          return (a.size_bytes - b.size_bytes) * m;
      }
    });
  }, [data, catFilter, search, sortKey, sortDir]);

  return (
    <div className="flex-1 min-h-0 flex flex-col gap-3">
      {/* Header Banner */}
      <div className="rounded-xl border border-cyan-500/25 bg-cyan-500/[0.05] px-4 py-3 flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-start gap-3">
          <div className="p-2 rounded-lg bg-cyan-500/15 text-cyan-300 border border-cyan-500/30 shrink-0">
            <ScanSearch className="w-4 h-4" />
          </div>
          <div>
            <div className="flex items-center gap-2">
              <span className="text-sm font-semibold text-white">
                macOS「系统数据」X 光透视镜
              </span>
              {data && (
                <span className="text-[11px] font-mono px-2 py-0.5 rounded bg-cyan-500/20 text-cyan-200">
                  已解码 {formatBytes(data.total_decoded_bytes)} · {(data.elapsed_ms / 1000).toFixed(2)}s
                </span>
              )}
            </div>
            <p className="text-[11px] text-slate-400 mt-0.5">
              拆解系统设置里不透明的「系统数据」元凶：APFS 本地快照、微信/QQ/飞书沙盒容器、Docker/Xcode 镜像与隐藏备份
            </p>
          </div>
        </div>
        <button
          onClick={runScan}
          disabled={loading}
          className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs bg-white/[0.06] hover:bg-white/[0.12] border border-white/[0.1] text-slate-200 transition cursor-pointer disabled:opacity-50"
        >
          {loading ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin" />
          ) : (
            <RefreshCw className="w-3.5 h-3.5" />
          )}
          重新透视
        </button>
      </div>

      {/* 4 Breakdown Cards */}
      {data && (
        <div className="grid grid-cols-2 lg:grid-cols-4 gap-2.5">
          {[
            {
              key: "im_container" as const,
              label: "IM / 聊天容器",
              bytes: data.im_bytes,
              icon: MessageSquare,
              accent: "text-emerald-300",
            },
            {
              key: "dev_vm" as const,
              label: "开发 / 虚拟机",
              bytes: data.dev_vm_bytes,
              icon: Box,
              accent: "text-violet-300",
            },
            {
              key: "backup_system" as const,
              label: "备份与系统缓存",
              bytes: data.backup_system_bytes,
              icon: HardDrive,
              accent: "text-amber-300",
            },
            {
              key: "container_bloat" as const,
              label: "其它膨胀沙盒",
              bytes: data.container_bloat_bytes,
              icon: Database,
              accent: "text-cyan-300",
            },
          ].map((c) => {
            const Icon = c.icon;
            const active = catFilter === c.key;
            return (
              <button
                key={c.key}
                onClick={() => setCatFilter(active ? "all" : c.key)}
                className={`text-left rounded-xl border px-3 py-2.5 transition cursor-pointer ${
                  active
                    ? "bg-cyan-500/15 border-cyan-500/40"
                    : "bg-white/[0.025] border-white/[0.07] hover:bg-white/[0.04]"
                }`}
              >
                <div className="flex items-center justify-between text-[11px] text-slate-400">
                  <span>{c.label}</span>
                  <Icon className={`w-3.5 h-3.5 ${c.accent}`} />
                </div>
                <div className="text-base font-bold font-mono text-white mt-1">
                  {formatBytes(c.bytes)}
                </div>
              </button>
            );
          })}
        </div>
      )}

      {/* APFS Snapshots Card */}
      {data && data.snapshots.length > 0 && (
        <div className="rounded-xl border border-white/[0.08] bg-white/[0.02] p-3 space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-xs font-medium text-white">
              <Sparkles className="w-3.5 h-3.5 text-sky-400" />
              <span>
                APFS 本地快照（共 {data.snapshots.length} 个：{data.tm_snapshot_count} 个时间机器 ·{" "}
                {data.os_snapshot_count} 个系统更新）
              </span>
            </div>
            {data.tm_snapshot_count > 0 && (
              <button
                onClick={handleThinSnapshots}
                disabled={busyId === "thin-snap"}
                className="flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-[11px] bg-sky-500/20 hover:bg-sky-500/30 border border-sky-500/35 text-sky-200 transition cursor-pointer"
              >
                {busyId === "thin-snap" && <Loader2 className="w-3 h-3 animate-spin" />}
                一键安全瘦身时间机器快照
              </button>
            )}
          </div>
          <div className="space-y-1 max-h-28 overflow-y-auto">
            {data.snapshots.map((s) => (
              <div
                key={s.name}
                className="flex items-center justify-between gap-2 text-[11px] px-2.5 py-1.5 rounded-lg bg-white/[0.025] border border-white/[0.05]"
              >
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <span
                      className={`text-[10px] font-mono px-1.5 py-0.5 rounded border shrink-0 ${
                        s.deletable
                          ? "bg-amber-500/15 text-amber-300 border-amber-500/30"
                          : "bg-slate-500/15 text-slate-400 border-slate-500/25"
                      }`}
                    >
                      {s.deletable ? "时间机器快照" : "macOS 更新快照"}
                    </span>
                    <span className="font-mono text-slate-300 truncate">{s.name}</span>
                  </div>
                  {s.note && <div className="text-[10px] text-slate-500 mt-0.5">{s.note}</div>}
                </div>
                {s.deletable && s.date_tag && (
                  <button
                    onClick={() => handleDeleteSnapshot(s.date_tag!)}
                    disabled={busyId === `snap-${s.date_tag}`}
                    className="px-2 py-1 rounded text-[10px] bg-rose-500/15 hover:bg-rose-500/25 text-rose-300 border border-rose-500/30 shrink-0 cursor-pointer"
                  >
                    删除快照
                  </button>
                )}
              </div>
            ))}
          </div>
        </div>
      )}

      {/* Culprits List */}
      <div className="flex-1 min-h-0 rounded-xl border border-white/[0.07] bg-white/[0.02] overflow-hidden flex flex-col">
        <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 text-[11px] font-medium text-slate-500 border-b border-white/[0.06] bg-white/[0.02]">
          <div className="flex items-center gap-2">
            <span>隐藏空间元凶明细（{visibleItems.length} 项）</span>
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="筛应用或路径..."
              className="px-2 py-0.5 text-[11px] w-36 rounded bg-white/[0.04] border border-white/[0.08] text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-cyan-500/50"
            />
            {catFilter !== "all" && (
              <button
                onClick={() => setCatFilter("all")}
                className="text-cyan-300 hover:underline cursor-pointer"
              >
                显示全部分类
              </button>
            )}
          </div>
          <div className="flex items-center gap-2.5">
            <SortHeader label="名称" column="name" activeColumn={sortKey} dir={sortDir} onSort={handleSort} />
            <SortHeader label="分类" column="category" activeColumn={sortKey} dir={sortDir} onSort={handleSort} />
            <SortHeader label="文件数" column="files" activeColumn={sortKey} dir={sortDir} onSort={handleSort} />
            <SortHeader label="大小" column="size" activeColumn={sortKey} dir={sortDir} onSort={handleSort} />
          </div>
        </div>

        <div className="flex-1 overflow-y-auto divide-y divide-white/[0.04]">
          {loading && !data ? (
            <div className="h-44 flex items-center justify-center gap-2 text-xs text-slate-400">
              <Loader2 className="w-4 h-4 animate-spin text-cyan-400" />
              正在使用 getattrlistbulk 透视隐藏沙盒容器与系统数据...
            </div>
          ) : visibleItems.length === 0 ? (
            <div className="h-36 flex items-center justify-center text-xs text-slate-500">
              未发现超过 30 MB 的该类系统数据占用
            </div>
          ) : (
            visibleItems.map((it) => {
              const badge = CAT_BADGE[it.category];
              return (
                <div
                  key={it.id}
                  className={`px-3.5 py-2.5 flex items-start justify-between gap-3 hover:bg-white/[0.03] transition ${
                    vanishingPaths.has(it.path)
                      ? "mp-shred-vanish"
                      : shreddingPaths.has(it.path)
                        ? "mp-shredding bg-amber-500/[0.10] border-l-2 border-l-amber-400"
                        : ""
                  }`}
                >
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-xs font-semibold text-slate-100">{it.name}</span>
                      <span className={`text-[10px] px-1.5 py-0.5 rounded border ${badge.cls}`}>
                        {badge.label}
                      </span>
                      <span className="text-[10px] font-mono text-slate-500">
                        {it.file_count.toLocaleString()} 文件
                      </span>
                    </div>
                    <div className="text-[11px] text-slate-400 mt-0.5">{it.explanation}</div>
                    <div className="text-[10px] text-cyan-300/85 mt-0.5">
                      建议：{it.action_hint}
                    </div>
                    <div className="text-[10px] font-mono text-slate-500 truncate mt-0.5">
                      {it.path}
                    </div>
                  </div>

                  <div className="flex items-center gap-2 shrink-0 pt-0.5">
                    <span className="text-xs font-bold font-mono tabular-nums text-amber-300">
                      {formatBytes(it.size_bytes)}
                    </span>
                    <button
                      title="在 Finder 中打开"
                      onClick={() => onRevealPath(it.path)}
                      className="p-1.5 rounded-lg bg-white/[0.04] hover:bg-white/[0.1] text-slate-300 transition cursor-pointer"
                    >
                      <FolderOpen className="w-3.5 h-3.5" />
                    </button>
                    {it.can_trash && (
                      <button
                        title="安全移入废纸篓"
                        disabled={busyId === it.path}
                        onClick={() => handleTrashItem(it.path, it.name)}
                        className="p-1.5 rounded-lg bg-rose-500/15 hover:bg-rose-500/25 text-rose-300 transition cursor-pointer disabled:opacity-50"
                      >
                        {busyId === it.path ? (
                          <Loader2 className="w-3.5 h-3.5 animate-spin" />
                        ) : (
                          <Trash2 className="w-3.5 h-3.5" />
                        )}
                      </button>
                    )}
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
