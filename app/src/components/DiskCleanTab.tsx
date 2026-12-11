import React, { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Check,
  ChevronDown,
  ChevronRight,
  CopyCheck,
  File as FileIcon,
  FileArchive,
  Flame,
  Folder,
  FolderOpen,
  Grid2x2,
  HardDrive,
  Info,
  Layers,
  Loader2,
  Lock,
  Minus,
  Radar,
  RefreshCw,
  ScanSearch,
  Search,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Trash2,
} from "lucide-react";
import {
  CleanCategory,
  CleanScanResult,
  DiskInsightsResult,
  DiskNode,
  DiskScanResult,
  DuplicateScanResult,
  InspectedChild,
  SafetyLevel,
  TrashItemResult,
} from "../types";
import { formatBytes } from "../format";
import { useSmartSelection } from "../hooks/useSmartSelection";
import { XrayView } from "./XrayView";
import { RadarView } from "./RadarView";
import { SortDir, SortHeader, nextSortState } from "./SortHeader";

interface DiskCleanTabProps {
  onRevealPath: (path: string) => void;
  onToast: (msg: string) => void;
}

type SubMode = "cleaner" | "xray" | "radar" | "types" | "large" | "tiny" | "dupes" | "explorer";

const TREEMAP_PALETTE = [
  "from-cyan-500/35 to-cyan-600/20 border-cyan-400/35 hover:border-cyan-300/60",
  "from-indigo-500/35 to-indigo-600/20 border-indigo-400/35 hover:border-indigo-300/60",
  "from-emerald-500/35 to-emerald-600/20 border-emerald-400/35 hover:border-emerald-300/60",
  "from-amber-500/35 to-amber-600/20 border-amber-400/35 hover:border-amber-300/60",
  "from-violet-500/35 to-violet-600/20 border-violet-400/35 hover:border-violet-300/60",
  "from-rose-500/35 to-rose-600/20 border-rose-400/35 hover:border-rose-300/60",
  "from-sky-500/35 to-sky-600/20 border-sky-400/35 hover:border-sky-300/60",
  "from-teal-500/35 to-teal-600/20 border-teal-400/35 hover:border-teal-300/60",
];

const CAT_META: Record<CleanCategory, { label: string; badge: string }> = {
  artifacts: {
    label: "构建产物",
    badge: "bg-cyan-500/15 text-cyan-300 border-cyan-500/30",
  },
  pkg_cache: {
    label: "包缓存",
    badge: "bg-emerald-500/15 text-emerald-300 border-emerald-500/30",
  },
  xcode: {
    label: "Xcode",
    badge: "bg-violet-500/15 text-violet-300 border-violet-500/30",
  },
  app_cache: {
    label: "应用缓存",
    badge: "bg-amber-500/15 text-amber-300 border-amber-500/30",
  },
};

const KIND_BADGE: Record<string, string> = {
  installer: "bg-rose-500/15 text-rose-300 border-rose-500/30",
  archive: "bg-amber-500/15 text-amber-300 border-amber-500/30",
  media: "bg-violet-500/15 text-violet-300 border-violet-500/30",
  photo: "bg-pink-500/15 text-pink-300 border-pink-500/30",
  document: "bg-sky-500/15 text-sky-300 border-sky-500/30",
  model: "bg-cyan-500/15 text-cyan-300 border-cyan-500/30",
  data: "bg-emerald-500/15 text-emerald-300 border-emerald-500/30",
  binary: "bg-indigo-500/15 text-indigo-300 border-indigo-500/30",
  other: "bg-slate-500/15 text-slate-400 border-slate-500/25",
};

const SAFETY_META: Record<
  SafetyLevel,
  { label: string; cls: string; icon: "check" | "warn" | "alert" }
> = {
  recommended: {
    label: "放心清",
    cls: "bg-emerald-500/15 text-emerald-300 border-emerald-500/30",
    icon: "check",
  },
  caution: {
    label: "注意影响",
    cls: "bg-amber-500/15 text-amber-300 border-amber-500/30",
    icon: "warn",
  },
  review: {
    label: "谨慎确认",
    cls: "bg-rose-500/15 text-rose-300 border-rose-500/30",
    icon: "alert",
  },
};

export const DiskCleanTab: React.FC<DiskCleanTabProps> = ({
  onRevealPath,
  onToast,
}) => {
  const [mode, setMode] = useState<SubMode>("cleaner");
  const [hasFda, setHasFda] = useState<boolean | null>(null);
  const [trashing, setTrashing] = useState(false);
  const [trashSize, setTrashSize] = useState<number>(0);
  const [confirmKey, setConfirmKey] = useState<string | null>(null);

  useEffect(() => {
    if (!confirmKey) return;
    const t = setTimeout(() => setConfirmKey(null), 4000);
    return () => clearTimeout(t);
  }, [confirmKey]);

  const refreshTrashSize = useCallback(async () => {
    try {
      const sz = await invoke<number>("get_trash_size_cmd");
      setTrashSize(sz);
    } catch {
      // ignore if FDA not yet granted
    }
  }, []);

  // 1) Cleaner state
  const [cleanData, setCleanData] = useState<CleanScanResult | null>(null);
  const [cleanLoading, setCleanLoading] = useState(false);
  const [cleanCategory, setCleanCategory] = useState<"all" | CleanCategory>("all");
  const [cleanSearch, setCleanSearch] = useState("");
  const [expandedCache, setExpandedCache] = useState<Record<string, boolean>>({});
  const [inspectedMap, setInspectedMap] = useState<Record<string, InspectedChild[]>>({});
  const [inspectLoading, setInspectLoading] = useState<Record<string, boolean>>({});

  // 2) Single-pass Unified Insights state (powers By Type + Large Files + Tiny Files with ONE scan!)
  const [insightsPath, setInsightsPath] = useState("~");
  const [insightsIncludeLib, setInsightsIncludeLib] = useState(false);
  const [insights, setInsights] = useState<DiskInsightsResult | null>(null);
  const [insightsLoading, setInsightsLoading] = useState(false);

  // By Type view state
  const [activeTypeKind, setActiveTypeKind] = useState<string | null>(null);
  const [typeSearch, setTypeSearch] = useState("");

  // Large Files instant client filters
  const [largeMinMb, setLargeMinMb] = useState(50);
  const [largeOlderDays, setLargeOlderDays] = useState<number | null>(null);
  const [largeKindFilter, setLargeKindFilter] = useState<string>("all");
  const [largeSearch, setLargeSearch] = useState("");

  // Tiny Files client filter
  const [tinyMinFiles, setTinyMinFiles] = useState(300);
  const [tinySearch, setTinySearch] = useState("");

  // 5) Duplicate Files state (3-stage ultra-fast deduper)
  const [dupeMinMb, setDupeMinMb] = useState(5);
  const [dupeData, setDupeData] = useState<DuplicateScanResult | null>(null);
  const [dupeLoading, setDupeLoading] = useState(false);
  const [selectedDupes, setSelectedDupes] = useState<Record<string, boolean>>({});

  // 6) Disk Explorer state
  const [scanPath, setScanPath] = useState("~");
  const [diskData, setDiskData] = useState<DiskScanResult | null>(null);
  const [diskLoading, setDiskLoading] = useState(false);
  const [navStack, setNavStack] = useState<DiskNode[]>([]);

  // Live shredding / dissolve animation states (zero full-list rescan!)
  const [shreddingPaths, setShreddingPaths] = useState<Set<string>>(() => new Set());
  const [vanishingPaths, setVanishingPaths] = useState<Set<string>>(() => new Set());
  const [shredPermanent, setShredPermanent] = useState(false);

  const shredRowClass = (path: string) => {
    if (vanishingPaths.has(path)) {
      return shredPermanent ? "mp-shred-vanish mp-shred-vanish-perm" : "mp-shred-vanish";
    }
    if (shreddingPaths.has(path)) {
      return shredPermanent
        ? "mp-shredding mp-shredding-perm bg-rose-500/[0.12] border-l-2 border-l-rose-400"
        : "mp-shredding bg-amber-500/[0.10] border-l-2 border-l-amber-400";
    }
    return "";
  };

  const renderShredBadge = (path: string) => {
    if (vanishingPaths.has(path)) {
      return (
        <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-emerald-500/20 text-emerald-300 border border-emerald-500/35 shrink-0">
          ✨ 已粉碎
        </span>
      );
    }
    if (shreddingPaths.has(path)) {
      return (
        <span
          className={`text-[10px] font-mono px-1.5 py-0.5 rounded border shrink-0 animate-pulse ${
            shredPermanent
              ? "bg-rose-500/20 text-rose-200 border-rose-500/40"
              : "bg-amber-500/20 text-amber-200 border-amber-500/40"
          }`}
        >
          {shredPermanent ? "✂️ 粉碎中..." : "🗑️ 清理中..."}
        </span>
      );
    }
    return null;
  };

  // Per-table column sort states across all 5 DiskClean tables
  const [cleanSortKey, setCleanSortKey] = useState<"name" | "category" | "safety" | "stale" | "size">("size");
  const [cleanSortDir, setCleanSortDir] = useState<SortDir>("desc");
  const [typeSortKey, setTypeSortKey] = useState<"name" | "stale" | "size">("size");
  const [typeSortDir, setTypeSortDir] = useState<SortDir>("desc");
  const [largeSortKey, setLargeSortKey] = useState<"name" | "kind" | "stale" | "size">("size");
  const [largeSortDir, setLargeSortDir] = useState<SortDir>("desc");
  const [tinySortKey, setTinySortKey] = useState<"name" | "count" | "avg" | "size" | "stale">("count");
  const [tinySortDir, setTinySortDir] = useState<SortDir>("desc");
  const [expSortKey, setExpSortKey] = useState<"name" | "files" | "size">("size");
  const [expSortDir, setExpSortDir] = useState<SortDir>("desc");

  const handleCleanSort = (col: "name" | "category" | "safety" | "stale" | "size") => {
    const next = nextSortState(cleanSortKey, cleanSortDir, col, (k) =>
      k === "size" || k === "stale" ? "desc" : "asc"
    );
    setCleanSortKey(next.key);
    setCleanSortDir(next.dir);
  };
  const handleTypeSort = (col: "name" | "stale" | "size") => {
    const next = nextSortState(typeSortKey, typeSortDir, col, (k) => (k === "name" ? "asc" : "desc"));
    setTypeSortKey(next.key);
    setTypeSortDir(next.dir);
  };
  const handleLargeSort = (col: "name" | "kind" | "stale" | "size") => {
    const next = nextSortState(largeSortKey, largeSortDir, col, (k) =>
      k === "size" || k === "stale" ? "desc" : "asc"
    );
    setLargeSortKey(next.key);
    setLargeSortDir(next.dir);
  };
  const handleTinySort = (col: "name" | "count" | "avg" | "size" | "stale") => {
    const next = nextSortState(tinySortKey, tinySortDir, col, (k) => (k === "name" ? "asc" : "desc"));
    setTinySortKey(next.key);
    setTinySortDir(next.dir);
  };
  const handleExpSort = (col: "name" | "files" | "size") => {
    const next = nextSortState(expSortKey, expSortDir, col, (k) => (k === "name" ? "asc" : "desc"));
    setExpSortKey(next.key);
    setExpSortDir(next.dir);
  };

  // Derived filtered lists + smart selection hooks (declared before callbacks that clear them)
  const visibleCleanItems = useMemo(() => {
    if (!cleanData) return [];
    const q = cleanSearch.trim().toLowerCase();
    const filtered = cleanData.items.filter((i) => {
      if (cleanCategory !== "all" && i.category !== cleanCategory) return false;
      if (
        q &&
        !i.name.toLowerCase().includes(q) &&
        !i.path.toLowerCase().includes(q) &&
        !i.hint.toLowerCase().includes(q)
      ) {
        return false;
      }
      return true;
    });
    const m = cleanSortDir === "asc" ? 1 : -1;
    const safetyRank: Record<SafetyLevel, number> = { recommended: 0, review: 1, caution: 2 };
    return [...filtered].sort((a, b) => {
      switch (cleanSortKey) {
        case "name":
          return a.name.localeCompare(b.name) * m;
        case "category":
          return a.category.localeCompare(b.category) * m || b.size_bytes - a.size_bytes;
        case "safety":
          return ((safetyRank[a.safety] ?? 2) - (safetyRank[b.safety] ?? 2)) * m || b.size_bytes - a.size_bytes;
        case "stale":
          return ((a.modified_days_ago ?? -1) - (b.modified_days_ago ?? -1)) * m;
        case "size":
        default:
          return (a.size_bytes - b.size_bytes) * m;
      }
    });
  }, [cleanData, cleanCategory, cleanSearch, cleanSortKey, cleanSortDir]);

  const cleanSel = useSmartSelection(
    useMemo(() => visibleCleanItems.map((i) => i.path), [visibleCleanItems])
  );
  const selectedCleanItems = useMemo(
    () => visibleCleanItems.filter((i) => cleanSel.isSelected(i.path)),
    [visibleCleanItems, cleanSel]
  );
  const selectedCleanBytes = useMemo(
    () => selectedCleanItems.reduce((acc, i) => acc + i.size_bytes, 0),
    [selectedCleanItems]
  );

  const activeBucket = useMemo(() => {
    if (!insights) return null;
    return (
      insights.categories.find((c) => c.kind === activeTypeKind) ??
      insights.categories[0] ??
      null
    );
  }, [insights, activeTypeKind]);

  const visibleTypeFiles = useMemo(() => {
    if (!activeBucket) return [];
    const q = typeSearch.trim().toLowerCase();
    const filtered = q
      ? activeBucket.files.filter(
          (f) => f.name.toLowerCase().includes(q) || f.path.toLowerCase().includes(q)
        )
      : activeBucket.files;
    const m = typeSortDir === "asc" ? 1 : -1;
    return [...filtered].sort((a, b) => {
      if (typeSortKey === "name") return a.name.localeCompare(b.name) * m;
      if (typeSortKey === "stale") {
        return ((a.modified_days_ago ?? -1) - (b.modified_days_ago ?? -1)) * m;
      }
      return (a.size_bytes - b.size_bytes) * m;
    });
  }, [activeBucket, typeSearch, typeSortKey, typeSortDir]);

  const typeSel = useSmartSelection(
    useMemo(() => visibleTypeFiles.map((f) => f.path), [visibleTypeFiles])
  );
  const selectedTypeList = useMemo(
    () => visibleTypeFiles.filter((f) => typeSel.isSelected(f.path)),
    [visibleTypeFiles, typeSel]
  );
  const selectedTypeBytes = useMemo(
    () => selectedTypeList.reduce((sum, f) => sum + f.size_bytes, 0),
    [selectedTypeList]
  );

  const visibleLargeFiles = useMemo(() => {
    if (!insights) return [];
    const minBytes = largeMinMb * 1024 * 1024;
    const q = largeSearch.trim().toLowerCase();
    const filtered = insights.large_files.filter((f) => {
      if (f.size_bytes < minBytes) return false;
      if (largeKindFilter !== "all" && f.kind !== largeKindFilter) return false;
      if (largeOlderDays !== null && (f.modified_days_ago ?? 0) < largeOlderDays) {
        return false;
      }
      if (q && !f.name.toLowerCase().includes(q) && !f.path.toLowerCase().includes(q)) {
        return false;
      }
      return true;
    });
    const m = largeSortDir === "asc" ? 1 : -1;
    return [...filtered].sort((a, b) => {
      switch (largeSortKey) {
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
  }, [insights, largeMinMb, largeKindFilter, largeOlderDays, largeSearch, largeSortKey, largeSortDir]);

  const largeSel = useSmartSelection(
    useMemo(() => visibleLargeFiles.map((f) => f.path), [visibleLargeFiles])
  );
  const selectedLargeFiles = useMemo(
    () => visibleLargeFiles.filter((f) => largeSel.isSelected(f.path)),
    [visibleLargeFiles, largeSel]
  );
  const selectedLargeBytes = useMemo(
    () => selectedLargeFiles.reduce((acc, f) => acc + f.size_bytes, 0),
    [selectedLargeFiles]
  );

  const visibleTinyDirs = useMemo(() => {
    if (!insights) return [];
    const q = tinySearch.trim().toLowerCase();
    const filtered = insights.fragmented_dirs.filter((d) => {
      if (d.tiny_file_count < tinyMinFiles) return false;
      if (q && !d.name.toLowerCase().includes(q) && !d.path.toLowerCase().includes(q)) {
        return false;
      }
      return true;
    });
    const m = tinySortDir === "asc" ? 1 : -1;
    return [...filtered].sort((a, b) => {
      switch (tinySortKey) {
        case "name":
          return a.name.localeCompare(b.name) * m;
        case "avg":
          return (a.avg_file_bytes - b.avg_file_bytes) * m;
        case "size":
          return (a.total_bytes - b.total_bytes) * m;
        case "stale":
          return ((a.modified_days_ago ?? -1) - (b.modified_days_ago ?? -1)) * m;
        case "count":
        default:
          return (a.tiny_file_count - b.tiny_file_count) * m;
      }
    });
  }, [insights, tinyMinFiles, tinySearch, tinySortKey, tinySortDir]);

  const tinySel = useSmartSelection(
    useMemo(() => visibleTinyDirs.map((d) => d.path), [visibleTinyDirs])
  );
  const selectedTinyDirs = useMemo(
    () => visibleTinyDirs.filter((d) => tinySel.isSelected(d.path)),
    [visibleTinyDirs, tinySel]
  );
  const selectedTinyBytes = useMemo(
    () => selectedTinyDirs.reduce((sum, d) => sum + d.total_bytes, 0),
    [selectedTinyDirs]
  );

  const toggleAllSafeClean = () => {
    const safePaths = visibleCleanItems.filter((i) => i.safe).map((i) => i.path);
    const allSafe = safePaths.length > 0 && safePaths.every((p) => cleanSel.isSelected(p));
    cleanSel.setKeys(safePaths, !allSafe);
  };

  const checkFda = useCallback(async () => {
    try {
      const ok = await invoke<boolean>("check_full_disk_access_cmd");
      setHasFda(ok);
    } catch {
      setHasFda(false);
    }
  }, []);

  useEffect(() => {
    checkFda();
    refreshTrashSize();
    // Instant Everything-style cache hydration (< 20ms) if a previous scan snapshot exists
    invoke<DiskInsightsResult | null>("load_cached_insights_cmd")
      .then((cached) => {
        if (cached) {
          setInsights(cached);
          setActiveTypeKind(cached.categories[0]?.kind ?? null);
        }
      })
      .catch(() => {});
  }, [checkFda, refreshTrashSize]);

  const handleOpenFdaSettings = async () => {
    try {
      await invoke("open_full_disk_access_settings");
      onToast("已打开系统设置 → 完全磁盘访问，勾选 MacPulse 一次即可永久免弹窗");
    } catch (err) {
      onToast(`无法打开系统设置: ${String(err)}`);
    }
  };

  const runCleanerScan = useCallback(async () => {
    setCleanLoading(true);
    try {
      const res = await invoke<CleanScanResult>("scan_cleanable_cmd", { minMb: 20 });
      setCleanData(res);
      cleanSel.clear();
      setInspectedMap({});
      setExpandedCache({});
    } catch (err) {
      onToast(`缓存扫描失败: ${String(err)}`);
    } finally {
      setCleanLoading(false);
    }
  }, [onToast, cleanSel.clear]);

  const runUnifiedInsights = useCallback(
    async (target = insightsPath, includeLib = insightsIncludeLib) => {
      setInsightsLoading(true);
      setInsightsPath(target);
      try {
        const res = await invoke<DiskInsightsResult>("scan_disk_insights_cmd", {
          path: target,
          minLargeMb: 50,
          minTinyFiles: 200,
          maxTinyKb: 64,
          includeLibrary: includeLib,
        });
        setInsights(res);
        largeSel.clear();
        typeSel.clear();
        tinySel.clear();
        setActiveTypeKind((prev) =>
          prev && res.categories.some((c) => c.kind === prev)
            ? prev
            : res.categories[0]?.kind ?? null
        );
      } catch (err) {
        onToast(`全盘扫描失败: ${String(err)}`);
      } finally {
        setInsightsLoading(false);
      }
    },
    [insightsPath, insightsIncludeLib, onToast, largeSel.clear, typeSel.clear, tinySel.clear]
  );

  const runDupeScan = useCallback(
    async (minMb = dupeMinMb) => {
      setDupeLoading(true);
      setDupeMinMb(minMb);
      try {
        const res = await invoke<DuplicateScanResult>("find_duplicate_files_cmd", {
          path: "~",
          minMb,
          includeLibrary: false,
        });
        setDupeData(res);
        setSelectedDupes({});
      } catch (err) {
        onToast(`重复文件扫描失败: ${String(err)}`);
      } finally {
        setDupeLoading(false);
      }
    },
    [dupeMinMb, onToast]
  );

  const selectSmartKeepOneDupe = () => {
    if (!dupeData) return;
    const next: Record<string, boolean> = {};
    for (const g of dupeData.groups) {
      g.files.forEach((f, idx) => {
        if (idx > 0) next[f.path] = true;
      });
    }
    setSelectedDupes(next);
    onToast("已自动保留每组第 1 份，勾选其余全部重复副本");
  };

  const selectedDupeEntries = useMemo(() => {
    if (!dupeData) return [];
    const out: { path: string; size_bytes: number }[] = [];
    for (const g of dupeData.groups) {
      for (const f of g.files) {
        if (selectedDupes[f.path]) {
          out.push({ path: f.path, size_bytes: g.size_bytes });
        }
      }
    }
    return out;
  }, [dupeData, selectedDupes]);

  const selectedDupeBytes = useMemo(
    () => selectedDupeEntries.reduce((sum, x) => sum + x.size_bytes, 0),
    [selectedDupeEntries]
  );

  const runDiskScan = useCallback(
    async (targetPath: string) => {
      setDiskLoading(true);
      setScanPath(targetPath);
      try {
        const res = await invoke<DiskScanResult>("scan_disk_cmd", {
          path: targetPath,
          maxDepth: 3,
          maxChildren: 30,
        });
        setDiskData(res);
        setNavStack([res.root]);
      } catch (err) {
        onToast(`空间扫描失败: ${String(err)}`);
      } finally {
        setDiskLoading(false);
      }
    },
    [onToast]
  );

  useEffect(() => {
    if (mode === "cleaner" && !cleanData && !cleanLoading) runCleanerScan();
    if (
      (mode === "types" || mode === "large" || mode === "tiny") &&
      !insights &&
      !insightsLoading
    ) {
      runUnifiedInsights();
    }
    if (mode === "dupes" && !dupeData && !dupeLoading) runDupeScan(dupeMinMb);
    if (mode === "explorer" && !diskData && !diskLoading) runDiskScan("~");
  }, [
    mode,
    cleanData,
    cleanLoading,
    insights,
    insightsLoading,
    dupeData,
    dupeLoading,
    dupeMinMb,
    diskData,
    diskLoading,
    runCleanerScan,
    runUnifiedInsights,
    runDupeScan,
    runDiskScan,
  ]);

  const toggleInspectCache = async (path: string) => {
    const nextOpen = !expandedCache[path];
    setExpandedCache((prev) => ({ ...prev, [path]: nextOpen }));
    if (nextOpen && !inspectedMap[path]) {
      setInspectLoading((prev) => ({ ...prev, [path]: true }));
      try {
        const children = await invoke<InspectedChild[]>("inspect_dir_children_cmd", {
          path,
          limit: 20,
        });
        setInspectedMap((prev) => ({ ...prev, [path]: children }));
      } catch (err) {
        onToast(`透视内部失败: ${String(err)}`);
      } finally {
        setInspectLoading((prev) => ({ ...prev, [path]: false }));
      }
    }
  };

  /** Surgically removes successfully cleaned paths across all local lists IN-PLACE (zero full rescan!). */
  const pruneCleanedPathsInPlace = useCallback(
    (reclaimedByPath: Map<string, number>) => {
      if (reclaimedByPath.size === 0) return;
      const deletedList = Array.from(reclaimedByPath.keys());
      const isDeletedOrUnder = (candidate: string) =>
        reclaimedByPath.has(candidate) ||
        deletedList.some((dp) => candidate.startsWith(dp.endsWith("/") ? dp : `${dp}/`));

      // 1) Cache Clean list + parent size deduction when a child inside an expanded cache dir was deleted
      setCleanData((prev) => {
        if (!prev) return prev;
        const nextItems = prev.items
          .filter((it) => !isDeletedOrUnder(it.path))
          .map((it) => {
            const prefix = it.path.endsWith("/") ? it.path : `${it.path}/`;
            let childReclaimed = 0;
            for (const [dp, bytes] of reclaimedByPath.entries()) {
              if (dp.startsWith(prefix)) childReclaimed += bytes;
            }
            if (childReclaimed > 0) {
              return { ...it, size_bytes: Math.max(0, it.size_bytes - childReclaimed) };
            }
            return it;
          })
          .filter((it) => it.size_bytes > 0);
        const total_bytes = nextItems.reduce((s, i) => s + i.size_bytes, 0);
        const total_safe_bytes = nextItems
          .filter((i) => i.safe)
          .reduce((s, i) => s + i.size_bytes, 0);
        return { ...prev, items: nextItems, total_bytes, total_safe_bytes };
      });

      // 2) Expanded cache sub-items
      setInspectedMap((prev) => {
        let changed = false;
        const next: Record<string, InspectedChild[]> = {};
        for (const [parentPath, children] of Object.entries(prev)) {
          if (isDeletedOrUnder(parentPath)) {
            changed = true;
            continue;
          }
          const filtered = children.filter((c) => !isDeletedOrUnder(c.path));
          if (filtered.length !== children.length) changed = true;
          next[parentPath] = filtered;
        }
        return changed ? next : prev;
      });

      // 3) Unified insights (File Types, Large Files, Tiny Dirs)
      setInsights((prev) => {
        if (!prev) return prev;
        const nextLarge = prev.large_files.filter((f) => !isDeletedOrUnder(f.path));
        const nextTiny = prev.fragmented_dirs.filter((d) => !isDeletedOrUnder(d.path));
        const nextCats = prev.categories
          .map((cat) => {
            const kept = cat.files.filter((f) => !isDeletedOrUnder(f.path));
            const removedCount = cat.files.length - kept.length;
            if (removedCount === 0) return cat;
            const removedBytes = cat.files
              .filter((f) => isDeletedOrUnder(f.path))
              .reduce((s, f) => s + f.size_bytes, 0);
            return {
              ...cat,
              files: kept,
              file_count: Math.max(0, cat.file_count - removedCount),
              total_bytes: Math.max(0, cat.total_bytes - removedBytes),
            };
          })
          .filter((cat) => cat.file_count > 0 || cat.files.length > 0);
        const totalFreed = Array.from(reclaimedByPath.values()).reduce((s, b) => s + b, 0);
        return {
          ...prev,
          total_bytes: Math.max(0, prev.total_bytes - totalFreed),
          categories: nextCats,
          large_files: nextLarge,
          fragmented_dirs: nextTiny,
        };
      });

      // 4) Duplicate files
      setDupeData((prev) => {
        if (!prev) return prev;
        const nextGroups = prev.groups
          .map((g) => {
            const kept = g.files.filter((f) => !isDeletedOrUnder(f.path));
            return {
              ...g,
              files: kept,
              wasted_bytes: kept.length > 1 ? g.size_bytes * (kept.length - 1) : 0,
            };
          })
          .filter((g) => g.files.length >= 2);
        const total_wasted_bytes = nextGroups.reduce((s, g) => s + g.wasted_bytes, 0);
        return { ...prev, groups: nextGroups, total_wasted_bytes };
      });

      // 5) Disk explorer tree
      const pruneNode = (node: DiskNode): DiskNode => {
        let removedBytes = 0;
        let removedFiles = 0;
        const nextChildren: DiskNode[] = [];
        for (const ch of node.children) {
          if (isDeletedOrUnder(ch.path)) {
            removedBytes += ch.size_bytes;
            removedFiles += ch.file_count;
          } else {
            const pruned = ch.children.length > 0 ? pruneNode(ch) : ch;
            removedBytes += ch.size_bytes - pruned.size_bytes;
            removedFiles += ch.file_count - pruned.file_count;
            nextChildren.push(pruned);
          }
        }
        return {
          ...node,
          size_bytes: Math.max(0, node.size_bytes - removedBytes),
          file_count: Math.max(0, node.file_count - removedFiles),
          children: nextChildren,
        };
      };
      setDiskData((prev) => (prev ? { ...prev, root: pruneNode(prev.root) } : prev));
      setNavStack((prev) => prev.map((n) => pruneNode(n)));

      // 6) Clear only the removed paths from selection hooks
      cleanSel.setKeys(deletedList, false);
      typeSel.setKeys(deletedList, false);
      largeSel.setKeys(deletedList, false);
      tinySel.setKeys(deletedList, false);
      setSelectedDupes((prev) => {
        const next = { ...prev };
        for (const p of deletedList) delete next[p];
        return next;
      });
    },
    [cleanSel.setKeys, typeSel.setKeys, largeSel.setKeys, tinySel.setKeys]
  );

  const trashPathsHelper = async (paths: string[], permanent = false) => {
    if (paths.length === 0) return;
    setTrashing(true);
    setConfirmKey(null);
    setShredPermanent(permanent);
    setShreddingPaths(new Set(paths));
    const startedAt = performance.now();
    try {
      const results = await invoke<TrashItemResult[]>("trash_paths_cmd", {
        paths,
        permanent,
      });
      const ok = results.filter((r) => r.success);
      const freed = ok.reduce((sum, r) => sum + r.reclaimed_bytes, 0);
      const failed = results.length - ok.length;
      const verb = permanent ? "彻底粉碎并释放" : "移入废纸篓";
      if (failed === 0) {
        onToast(`已将 ${ok.length} 项${verb}（${formatBytes(freed)}）`);
      } else {
        const firstErr = results.find((r) => !r.success)?.error;
        onToast(
          `已${verb} ${ok.length}/${results.length} 项（${formatBytes(freed)}）${
            firstErr ? ` · ${firstErr}` : ""
          }`
        );
      }

      if (ok.length > 0) {
        const minShredMs = Math.max(0, 260 - (performance.now() - startedAt));
        if (minShredMs > 0) {
          await new Promise((r) => setTimeout(r, minShredMs));
        }

        const reclaimedMap = new Map<string, number>();
        const okSet = new Set<string>();
        for (const r of ok) {
          reclaimedMap.set(r.path, r.reclaimed_bytes);
          okSet.add(r.path);
        }

        setShreddingPaths(new Set());
        setVanishingPaths(okSet);
        await new Promise((r) => setTimeout(r, 440));

        pruneCleanedPathsInPlace(reclaimedMap);
        setVanishingPaths(new Set());
      } else {
        setShreddingPaths(new Set());
      }

      refreshTrashSize();
    } catch (err) {
      setShreddingPaths(new Set());
      setVanishingPaths(new Set());
      onToast(`清理失败: ${String(err)}`);
    } finally {
      setTrashing(false);
    }
  };

  const handleEmptyTrash = async () => {
    if (confirmKey !== "empty_trash") {
      setConfirmKey("empty_trash");
      return;
    }
    setTrashing(true);
    setConfirmKey(null);
    try {
      const freed = await invoke<number>("empty_trash_cmd");
      onToast(`已清空废纸篓，彻底释放 ${formatBytes(freed)}`);
      await refreshTrashSize();
    } catch (err) {
      onToast(`清空废纸篓失败: ${String(err)}`);
    } finally {
      setTrashing(false);
    }
  };

  const triggerPermanent = (key: string, paths: string[]) => {
    if (confirmKey !== key) {
      setConfirmKey(key);
      return;
    }
    trashPathsHelper(paths, true);
  };

  // Explorer derived
  const currentNode = navStack[navStack.length - 1] ?? diskData?.root ?? null;
  const drillInto = (child: DiskNode) => {
    if (!child.is_dir) return;
    if (child.children.length > 0) {
      setNavStack((prev) => [...prev, child]);
    } else {
      runDiskScan(child.path);
    }
  };

  const isInsightsTab = mode === "types" || mode === "large" || mode === "tiny";

  const renderSelectAllBox = (
    totalCount: number,
    selectedCount: number,
    onToggle: () => void
  ) => {
    const all = totalCount > 0 && selectedCount === totalCount;
    const some = selectedCount > 0 && selectedCount < totalCount;
    return (
      <button
        type="button"
        title={all ? "取消全选" : "全选当前列表"}
        onClick={onToggle}
        disabled={totalCount === 0}
        className={`w-4 h-4 rounded flex items-center justify-center border transition cursor-pointer disabled:opacity-30 ${
          all || some
            ? "bg-cyan-500 border-cyan-400 text-slate-950"
            : "border-white/25 bg-white/[0.04] hover:border-white/50"
        }`}
      >
        {all ? (
          <Check className="w-3 h-3 stroke-[3]" />
        ) : some ? (
          <Minus className="w-3 h-3 stroke-[3]" />
        ) : null}
      </button>
    );
  };

  const renderDualCleanButtons = (key: string, paths: string[], bytes: number) => {
    const isConfirming = confirmKey === key;
    const disabled = paths.length === 0 || trashing;
    return (
      <div className="flex items-center gap-1.5">
        <button
          onClick={() => trashPathsHelper(paths, false)}
          disabled={disabled}
          className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs font-medium bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/35 text-amber-200 transition cursor-pointer disabled:opacity-40"
        >
          {trashing ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin" />
          ) : (
            <Trash2 className="w-3.5 h-3.5" />
          )}
          移入废纸篓{bytes > 0 ? ` (${formatBytes(bytes)})` : ""}
        </button>
        <button
          onClick={() => triggerPermanent(key, paths)}
          disabled={disabled}
          title="移出后直接彻底删除，立即释放硬盘空间（不可从废纸篓恢复）"
          className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs font-medium border transition cursor-pointer disabled:opacity-40 ${
            isConfirming
              ? "bg-rose-600 text-white border-rose-400 animate-pulse"
              : "bg-rose-500/20 hover:bg-rose-500/30 border-rose-500/40 text-rose-200"
          }`}
        >
          <Flame className="w-3.5 h-3.5" />
          {isConfirming
            ? `确认彻底清除 (${formatBytes(bytes)})?`
            : `彻底清除`}
        </button>
      </div>
    );
  };

  return (
    <div className="flex flex-col h-full gap-3">
      {/* One-time Full Disk Access banner */}
      {hasFda === false && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-amber-500/25 bg-amber-500/[0.06] px-3.5 py-2 text-xs">
          <div className="flex items-center gap-2 text-amber-200/90 min-w-0">
            <Lock className="w-3.5 h-3.5 text-amber-400 shrink-0" />
            <span className="truncate">
              已自动跳过桌面/文稿/下载以防反复弹窗 · 授予一次「完全磁盘访问」即可永久免弹窗扫描全盘
            </span>
          </div>
          <div className="flex items-center gap-1.5 shrink-0">
            <button
              onClick={handleOpenFdaSettings}
              className="px-2.5 py-1 rounded-md bg-amber-500/20 hover:bg-amber-500/30 border border-amber-500/40 text-amber-100 text-[11px] font-medium transition cursor-pointer"
            >
              一键去授权
            </button>
            <button
              onClick={async () => {
                await checkFda();
                onToast("已重新检测（勾选后重启 MacPulse 生效）");
              }}
              className="px-2 py-1 rounded-md bg-white/[0.05] hover:bg-white/[0.1] text-slate-300 text-[11px] transition cursor-pointer"
            >
              重新检测
            </button>
          </div>
        </div>
      )}

      {/* Top Mode Switcher */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center rounded-lg bg-white/[0.03] border border-white/[0.08] p-0.5 text-xs">
          {(
            [
              { id: "cleaner", label: "缓存与产物", icon: Sparkles },
              { id: "xray", label: "系统数据透视", icon: ScanSearch },
              { id: "radar", label: "AI & 僵尸构建", icon: Radar },
              { id: "types", label: "按类型清理", icon: Layers },
              { id: "large", label: "大文件", icon: FileArchive },
              { id: "tiny", label: "碎文件热点", icon: Grid2x2 },
              { id: "dupes", label: "重复文件", icon: CopyCheck },
              { id: "explorer", label: "空间图", icon: HardDrive },
            ] as const
          ).map((m) => {
            const Icon = m.icon;
            return (
              <button
                key={m.id}
                onClick={() => setMode(m.id)}
                className={`flex items-center gap-1.5 px-2.5 py-1.5 rounded-md transition cursor-pointer ${
                  mode === m.id
                    ? "bg-cyan-500/20 text-cyan-200 font-medium"
                    : "text-slate-400 hover:text-slate-200"
                }`}
              >
                <Icon className="w-3.5 h-3.5" />
                {m.label}
              </button>
            );
          })}
        </div>

        {/* Shared Controls for Unified Insights Tabs */}
        {isInsightsTab && (
          <div className="flex items-center gap-2 text-[11px]">
            {insights && (
              <span className="font-mono text-slate-400 hidden xl:inline">
                单次扫完 {insights.scanned_files.toLocaleString()} 文件 ·{" "}
                {(insights.elapsed_ms / 1000).toFixed(2)}s
              </span>
            )}
            <button
              onClick={() => {
                const next = !insightsIncludeLib;
                setInsightsIncludeLib(next);
                runUnifiedInsights(insightsPath, next);
              }}
              className={`px-2 py-1 rounded border font-mono cursor-pointer ${
                insightsIncludeLib
                  ? "bg-cyan-500/15 text-cyan-200 border-cyan-500/35"
                  : "bg-white/[0.03] text-slate-400 border-white/[0.08]"
              }`}
            >
              + ~/Library
            </button>
            <button
              onClick={() => runUnifiedInsights(insightsPath, insightsIncludeLib)}
              disabled={insightsLoading}
              className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.08] text-slate-200 cursor-pointer disabled:opacity-50"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${insightsLoading ? "animate-spin" : ""}`} />
              重新扫描
            </button>
          </div>
        )}

        {mode === "cleaner" && (
          <div className="flex items-center gap-2">
            {trashSize > 0 && (
              <button
                onClick={handleEmptyTrash}
                disabled={trashing}
                title="直接清空 ~/.Trash 释放空间"
                className={`flex items-center gap-1 px-2.5 py-1.5 rounded-lg text-xs border transition cursor-pointer ${
                  confirmKey === "empty_trash"
                    ? "bg-rose-600 text-white border-rose-400 animate-pulse"
                    : "bg-white/[0.04] hover:bg-rose-500/20 border-white/[0.08] text-slate-300 hover:text-rose-200"
                }`}
              >
                <Flame className="w-3.5 h-3.5" />
                {confirmKey === "empty_trash"
                  ? `确认清空废纸篓 (${formatBytes(trashSize)})?`
                  : `清空废纸篓 (${formatBytes(trashSize)})`}
              </button>
            )}
            {cleanData && (
              <span className="text-[11px] font-mono text-slate-400 hidden xl:inline">
                <span className="text-amber-300 font-semibold">
                  {formatBytes(cleanData.total_reclaimable_bytes)}
                </span>{" "}
                in {(cleanData.elapsed_ms / 1000).toFixed(2)}s
              </span>
            )}
            <button
              onClick={runCleanerScan}
              disabled={cleanLoading}
              className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.08] text-slate-200 transition cursor-pointer disabled:opacity-50"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${cleanLoading ? "animate-spin" : ""}`} />
              重新扫描
            </button>
          </div>
        )}

        {mode === "explorer" && (
          <div className="flex items-center gap-1.5">
            {["~", "~/Projects", "~/Library", "~/Downloads"].map((preset) => (
              <button
                key={preset}
                onClick={() => runDiskScan(preset)}
                disabled={diskLoading}
                className={`px-2.5 py-1 rounded-lg text-[11px] font-mono border transition cursor-pointer ${
                  scanPath === preset
                    ? "bg-white/[0.12] text-white border-white/[0.2]"
                    : "bg-white/[0.03] text-slate-400 border-white/[0.07] hover:text-slate-200"
                }`}
              >
                {preset}
              </button>
            ))}
          </div>
        )}
      </div>

      {/* 1) CLEANER VIEW */}
      {mode === "cleaner" && (
        <div className="flex-1 min-h-0 flex flex-col gap-3">
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-white/[0.07] bg-white/[0.025] px-3.5 py-2.5">
            <div className="flex items-center gap-1.5 text-[11px]">
              {(
                [
                  { id: "all", label: "全部" },
                  { id: "artifacts", label: "构建产物" },
                  { id: "pkg_cache", label: "包缓存" },
                  { id: "xcode", label: "Xcode" },
                  { id: "app_cache", label: "应用缓存" },
                ] as const
              ).map((c) => (
                <button
                  key={c.id}
                  onClick={() => setCleanCategory(c.id)}
                  className={`px-2.5 py-1 rounded-md transition cursor-pointer ${
                    cleanCategory === c.id
                      ? "bg-white/[0.12] text-white font-medium"
                      : "text-slate-400 hover:text-slate-200"
                  }`}
                >
                  {c.label}
                </button>
              ))}
            </div>

            <div className="flex flex-wrap items-center gap-1.5">
              <div className="relative">
                <Search className="w-3 h-3 text-slate-500 absolute left-2 top-1/2 -translate-y-1/2" />
                <input
                  type="text"
                  value={cleanSearch}
                  onChange={(e) => setCleanSearch(e.target.value)}
                  placeholder="筛名称/路径..."
                  className="w-32 pl-6 pr-2 py-1 text-[11px] rounded-lg bg-white/[0.04] border border-white/[0.08] text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-cyan-500/50"
                />
              </div>
              <button
                onClick={toggleAllSafeClean}
                disabled={!cleanData || cleanLoading}
                className="px-2 py-1.5 rounded-lg text-[11px] bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-500/35 text-emerald-200 transition cursor-pointer disabled:opacity-40"
              >
                只选放心清
              </button>
              <button
                onClick={() =>
                  cleanSel.setKeys(
                    visibleCleanItems
                      .filter((i) => i.size_bytes >= 500 * 1024 * 1024)
                      .map((i) => i.path),
                    true
                  )
                }
                disabled={visibleCleanItems.length === 0}
                className="px-2 py-1.5 rounded-lg text-[11px] bg-white/[0.04] hover:bg-white/[0.1] border border-white/[0.08] text-slate-300 cursor-pointer disabled:opacity-40"
              >
                选&gt;500MB
              </button>
              <button
                onClick={cleanSel.invert}
                disabled={visibleCleanItems.length === 0}
                className="px-2 py-1.5 rounded-lg text-[11px] bg-white/[0.04] hover:bg-white/[0.1] border border-white/[0.08] text-slate-300 cursor-pointer disabled:opacity-40"
              >
                反选
              </button>
              {cleanSel.selectedCount > 0 && (
                <button
                  onClick={cleanSel.clear}
                  className="px-2 py-1.5 rounded-lg text-[11px] text-slate-400 hover:text-slate-200 cursor-pointer"
                >
                  清空
                </button>
              )}
              {renderDualCleanButtons(
                "clean_perm",
                selectedCleanItems.map((i) => i.path),
                selectedCleanBytes
              )}
            </div>
          </div>

          <div className="flex-1 min-h-0 rounded-xl border border-white/[0.07] bg-white/[0.02] overflow-hidden flex flex-col">
            <div className="grid grid-cols-[32px_24px_1fr_76px_82px_52px_92px_38px] items-center px-3.5 py-2 text-[11px] font-medium text-slate-500 border-b border-white/[0.06] bg-white/[0.02]">
              <div className="flex items-center">
                {renderSelectAllBox(
                  visibleCleanItems.length,
                  cleanSel.selectedCount,
                  cleanSel.toggleAll
                )}
              </div>
              <span />
              <SortHeader
                label={`缓存 / 构建产物 (${cleanSel.selectedCount}/${visibleCleanItems.length})`}
                column="name"
                activeColumn={cleanSortKey}
                dir={cleanSortDir}
                onSort={handleCleanSort}
              />
              <SortHeader
                label="分类"
                column="category"
                activeColumn={cleanSortKey}
                dir={cleanSortDir}
                onSort={handleCleanSort}
              />
              <SortHeader
                label="安全建议"
                column="safety"
                activeColumn={cleanSortKey}
                dir={cleanSortDir}
                onSort={handleCleanSort}
              />
              <SortHeader
                label="未动"
                column="stale"
                activeColumn={cleanSortKey}
                dir={cleanSortDir}
                onSort={handleCleanSort}
                align="right"
              />
              <SortHeader
                label="大小"
                column="size"
                activeColumn={cleanSortKey}
                dir={cleanSortDir}
                onSort={handleCleanSort}
                align="right"
              />
              <span />
            </div>

            {cleanLoading ? (
              <div className="flex-1 flex flex-col items-center justify-center gap-2 text-xs text-slate-400">
                <Loader2 className="w-5 h-5 text-cyan-400 animate-spin" />
                <span>Rust 多线程并行扫描缓存与构建产物...</span>
              </div>
            ) : visibleCleanItems.length === 0 ? (
              <div className="flex-1 flex items-center justify-center text-xs text-slate-500">
                当前分类没有大于 20 MB 的可清理项。
              </div>
            ) : (
              <div className="flex-1 overflow-y-auto divide-y divide-white/[0.04]">
                {visibleCleanItems.map((item, idx) => {
                  const checked = cleanSel.isSelected(item.path);
                  const isOpen = !!expandedCache[item.path];
                  const subItems = inspectedMap[item.path];
                  const subLoading = !!inspectLoading[item.path];
                  const meta = CAT_META[item.category];
                  const safety = SAFETY_META[item.safety] ?? SAFETY_META.caution;

                  return (
                    <div key={item.id} className={shredRowClass(item.path)}>
                      <div
                        onMouseEnter={() => cleanSel.handlePaintEnter(idx)}
                        className={`grid grid-cols-[32px_24px_1fr_76px_82px_52px_92px_38px] items-center px-3.5 py-2.5 text-xs transition ${
                          checked ? "bg-cyan-500/[0.08]" : "hover:bg-white/[0.035]"
                        }`}
                      >
                        <div
                          onMouseDown={(e) => cleanSel.handlePaintStart(idx, item.path, e)}
                          className="flex items-center py-1 pr-2 cursor-pointer"
                        >
                          <span
                            className={`w-4 h-4 rounded flex items-center justify-center border transition ${
                              checked
                                ? "bg-cyan-500 border-cyan-400 text-slate-950"
                                : "border-white/20 bg-white/[0.03] hover:border-white/40"
                            }`}
                          >
                            {checked && <Check className="w-3 h-3 stroke-[3]" />}
                          </span>
                        </div>

                        <button
                          title="透视内部子目录与文件"
                          onClick={() => toggleInspectCache(item.path)}
                          className="w-5 h-5 flex items-center justify-center rounded hover:bg-white/[0.08] text-slate-400 hover:text-cyan-300 cursor-pointer"
                        >
                          {isOpen ? (
                            <ChevronDown className="w-3.5 h-3.5" />
                          ) : (
                            <ChevronRight className="w-3.5 h-3.5" />
                          )}
                        </button>

                        <div
                          onClick={() => toggleInspectCache(item.path)}
                          className="min-w-0 pr-3 cursor-pointer"
                        >
                          <div className="flex items-center gap-2">
                            <span className="font-medium text-slate-100 truncate">
                              {item.name}
                            </span>
                            {renderShredBadge(item.path)}
                            <span className="text-[10px] text-slate-500 truncate hidden sm:inline">
                              · {item.hint}
                            </span>
                          </div>
                          <div className="text-[11px] text-slate-400 truncate mt-0.5 flex items-center gap-1">
                            <Info className="w-3 h-3 text-slate-500 shrink-0" />
                            <span className="truncate">{item.impact}</span>
                          </div>
                        </div>

                        <div>
                          <span
                            className={`text-[10px] px-1.5 py-0.5 rounded border font-mono ${meta.badge}`}
                          >
                            {meta.label}
                          </span>
                        </div>

                        <div>
                          <span
                            className={`inline-flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded border ${safety.cls}`}
                          >
                            {safety.icon === "check" ? (
                              <ShieldCheck className="w-3 h-3" />
                            ) : (
                              <ShieldAlert className="w-3 h-3" />
                            )}
                            {safety.label}
                          </span>
                        </div>

                        <div className="text-right font-mono text-[11px] text-slate-500">
                          {item.modified_days_ago !== null ? `${item.modified_days_ago}d` : "-"}
                        </div>

                        <div className="text-right font-mono tabular-nums font-medium text-slate-100">
                          {formatBytes(item.size_bytes)}
                        </div>

                        <div className="flex justify-end">
                          <button
                            title={`在 Finder 中打开 ${item.path}`}
                            onClick={() => onRevealPath(item.path)}
                            className="p-1 rounded hover:bg-white/[0.08] text-slate-400 hover:text-slate-200 cursor-pointer"
                          >
                            <FolderOpen className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      </div>

                      {isOpen && (
                        <div className="bg-black/30 border-t border-white/[0.05] px-4 py-2.5 pl-12 space-y-1.5">
                          <div className="flex items-center justify-between text-[10px] font-mono text-slate-500">
                            <span>内部结构透视 · {item.path}</span>
                            <span>可按子项单独移入废纸篓</span>
                          </div>
                          {subLoading ? (
                            <div className="py-3 flex items-center gap-2 text-xs text-slate-400">
                              <Loader2 className="w-3.5 h-3.5 animate-spin text-cyan-400" />
                              正在分析内部子目录...
                            </div>
                          ) : !subItems || subItems.length === 0 ? (
                            <div className="py-2 text-xs text-slate-500">
                              无法读取子项或目录为空。
                            </div>
                          ) : (
                            <div className="divide-y divide-white/[0.04] rounded-lg border border-white/[0.06] bg-white/[0.015] overflow-hidden">
                              {subItems.map((sub) => {
                                const subSafety =
                                  SAFETY_META[sub.safety] ?? SAFETY_META.caution;
                                return (
                                  <div
                                    key={sub.path}
                                    className={`grid grid-cols-[1fr_78px_84px_66px] items-center px-3 py-1.5 text-[11px] hover:bg-white/[0.03] ${shredRowClass(
                                      sub.path
                                    )}`}
                                  >
                                    <div className="min-w-0 pr-2">
                                      <div className="flex items-center gap-1.5 text-slate-200 font-medium truncate">
                                        {sub.is_dir ? (
                                          <Folder className="w-3 h-3 text-cyan-400 shrink-0" />
                                        ) : (
                                          <FileIcon className="w-3 h-3 text-slate-500 shrink-0" />
                                        )}
                                        <span className="truncate">{sub.name}</span>
                                        {renderShredBadge(sub.path)}
                                        <span className="text-[10px] font-mono text-slate-500 shrink-0">
                                          ({sub.file_count} files)
                                        </span>
                                      </div>
                                      <div className="text-[10px] text-slate-500 truncate pl-4">
                                        {sub.advice}
                                      </div>
                                    </div>
                                    <div>
                                      <span
                                        className={`text-[9px] px-1.5 py-0.5 rounded border ${subSafety.cls}`}
                                      >
                                        {subSafety.label}
                                      </span>
                                    </div>
                                    <div className="text-right font-mono tabular-nums text-slate-200">
                                      {formatBytes(sub.size_bytes)}
                                    </div>
                                    <div className="flex items-center justify-end gap-1">
                                      <button
                                        title="在 Finder 中查看"
                                        onClick={() => onRevealPath(sub.path)}
                                        className="p-1 rounded hover:bg-white/[0.08] text-slate-400 hover:text-slate-200 cursor-pointer"
                                      >
                                        <FolderOpen className="w-3 h-3" />
                                      </button>
                                      <button
                                        title={`单独将 ${sub.name} 移入废纸篓`}
                                        onClick={() => trashPathsHelper([sub.path], false)}
                                        className="p-1 rounded hover:bg-rose-500/20 text-slate-400 hover:text-rose-400 cursor-pointer"
                                      >
                                        <Trash2 className="w-3 h-3" />
                                      </button>
                                    </div>
                                  </div>
                                );
                              })}
                            </div>
                          )}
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

      {/* 2) BY FILE TYPE VIEW (with whole-category batch cleanup!) */}
      {mode === "types" && (
        <div className="flex-1 min-h-0 flex gap-3">
          {insightsLoading && !insights ? (
            <div className="flex-1 rounded-xl border border-white/[0.07] bg-white/[0.02] flex flex-col items-center justify-center gap-2 text-xs text-slate-400">
              <Loader2 className="w-5 h-5 text-cyan-400 animate-spin" />
              <span>单次高速遍历中（同时生成分类汇总、大文件与碎文件热点）...</span>
            </div>
          ) : insights ? (
            <>
              {/* Left Category Cards */}
              <div className="w-64 shrink-0 rounded-xl border border-white/[0.07] bg-white/[0.02] overflow-y-auto divide-y divide-white/[0.04]">
                {insights.categories.map((cat) => {
                  const active = activeBucket?.kind === cat.kind;
                  const share =
                    insights.total_bytes > 0
                      ? (cat.total_bytes / insights.total_bytes) * 100
                      : 0;
                  return (
                    <button
                      key={cat.kind}
                      onClick={() => {
                        setActiveTypeKind(cat.kind);
                        setTypeSearch("");
                        typeSel.clear();
                      }}
                      className={`w-full text-left px-3 py-2.5 transition cursor-pointer ${
                        active
                          ? "bg-cyan-500/[0.12] border-l-2 border-cyan-400"
                          : "hover:bg-white/[0.035]"
                      }`}
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-xs font-medium text-slate-100 truncate">
                          {cat.label}
                        </span>
                        <span className="text-xs font-mono font-semibold text-amber-200 shrink-0">
                          {formatBytes(cat.total_bytes)}
                        </span>
                      </div>
                      <div className="mt-1.5 flex items-center gap-2">
                        <div className="flex-1 h-1.5 rounded-full bg-white/[0.06] overflow-hidden">
                          <div
                            className="h-full rounded-full bg-cyan-400"
                            style={{ width: `${Math.max(2, share)}%` }}
                          />
                        </div>
                        <span className="text-[10px] font-mono text-slate-500">
                          {cat.file_count.toLocaleString()} 文件
                        </span>
                      </div>
                    </button>
                  );
                })}
              </div>

              {/* Right Selected Category Files + Batch Action */}
              <div className="flex-1 min-w-0 rounded-xl border border-white/[0.07] bg-white/[0.02] flex flex-col overflow-hidden">
                {activeBucket && (
                  <>
                    <div className="px-4 py-3 border-b border-white/[0.06] bg-white/[0.015] flex flex-wrap items-center justify-between gap-2">
                      <div className="min-w-0">
                        <div className="text-sm font-semibold text-white">
                          {activeBucket.label}{" "}
                          <span className="text-xs font-mono font-normal text-amber-300">
                            ({formatBytes(activeBucket.total_bytes)} ·{" "}
                            {activeBucket.file_count.toLocaleString()} 个)
                          </span>
                        </div>
                        <div className="text-[11px] text-slate-400 mt-0.5">
                          {activeBucket.hint}（展示本类 Top {activeBucket.files.length} 个 ≥ 1 MB 文件）
                        </div>
                      </div>
                      <div className="flex flex-wrap items-center gap-1.5">
                        <div className="relative">
                          <Search className="w-3 h-3 text-slate-500 absolute left-2 top-1/2 -translate-y-1/2" />
                          <input
                            type="text"
                            value={typeSearch}
                            onChange={(e) => setTypeSearch(e.target.value)}
                            placeholder="筛文件名..."
                            className="w-28 pl-6 pr-2 py-1 text-[11px] rounded-lg bg-white/[0.04] border border-white/[0.08] text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-cyan-500/50"
                          />
                        </div>
                        <button
                          onClick={typeSel.invert}
                          disabled={visibleTypeFiles.length === 0}
                          className="px-2 py-1.5 rounded-lg text-[11px] bg-white/[0.04] hover:bg-white/[0.1] border border-white/[0.08] text-slate-300 cursor-pointer disabled:opacity-40"
                        >
                          反选
                        </button>
                        <button
                          onClick={() =>
                            typeSel.setKeys(
                              visibleTypeFiles
                                .filter((f) => (f.modified_days_ago ?? 0) >= 90)
                                .map((f) => f.path),
                              true
                            )
                          }
                          disabled={visibleTypeFiles.length === 0}
                          className="px-2 py-1.5 rounded-lg text-[11px] bg-white/[0.04] hover:bg-white/[0.1] border border-white/[0.08] text-slate-300 cursor-pointer disabled:opacity-40"
                        >
                          选&gt;90天
                        </button>
                        {renderDualCleanButtons(
                          "types_perm",
                          selectedTypeList.map((f) => f.path),
                          selectedTypeBytes
                        )}
                      </div>
                    </div>

                    <div className="grid grid-cols-[32px_1fr_54px_92px_38px] items-center px-3.5 py-2 text-[11px] font-medium text-slate-500 border-b border-white/[0.06] bg-white/[0.02]">
                      <div className="flex items-center">
                        {renderSelectAllBox(
                          visibleTypeFiles.length,
                          typeSel.selectedCount,
                          typeSel.toggleAll
                        )}
                      </div>
                      <SortHeader
                        label={`文件 (${typeSel.selectedCount}/${visibleTypeFiles.length})`}
                        column="name"
                        activeColumn={typeSortKey}
                        dir={typeSortDir}
                        onSort={handleTypeSort}
                      />
                      <SortHeader
                        label="未动"
                        column="stale"
                        activeColumn={typeSortKey}
                        dir={typeSortDir}
                        onSort={handleTypeSort}
                        align="right"
                      />
                      <SortHeader
                        label="大小"
                        column="size"
                        activeColumn={typeSortKey}
                        dir={typeSortDir}
                        onSort={handleTypeSort}
                        align="right"
                      />
                      <span />
                    </div>

                    <div className="flex-1 overflow-y-auto divide-y divide-white/[0.04]">
                      {visibleTypeFiles.length === 0 ? (
                        <div className="py-12 text-center text-xs text-slate-500">
                          本类别下没有匹配的 ≥ 1 MB 文件。
                        </div>
                      ) : (
                        visibleTypeFiles.map((f, idx) => {
                          const checked = typeSel.isSelected(f.path);
                          return (
                            <div
                              key={f.path}
                              onClick={(e) => typeSel.handleClick(idx, f.path, e)}
                              onMouseEnter={() => typeSel.handlePaintEnter(idx)}
                              className={`grid grid-cols-[32px_1fr_54px_92px_38px] items-center px-3.5 py-2 text-xs cursor-pointer transition ${
                                checked ? "bg-cyan-500/[0.08]" : "hover:bg-white/[0.035]"
                              } ${shredRowClass(f.path)}`}
                            >
                              <div
                                onMouseDown={(e) => typeSel.handlePaintStart(idx, f.path, e)}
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
                                <div className="flex items-center gap-2">
                                  <span className="text-slate-100 font-medium truncate">{f.name}</span>
                                  {renderShredBadge(f.path)}
                                </div>
                                <div className="text-[10px] font-mono text-slate-500 truncate">
                                  {f.path}
                                </div>
                              </div>
                              <div className="text-right font-mono text-[11px] text-slate-500">
                                {f.modified_days_ago !== null ? `${f.modified_days_ago}d` : "-"}
                              </div>
                              <div className="text-right font-mono tabular-nums text-amber-200 font-medium">
                                {formatBytes(f.size_bytes)}
                              </div>
                              <div
                                className="flex justify-end"
                                onClick={(e) => e.stopPropagation()}
                              >
                                <button
                                  title="在 Finder 中显示"
                                  onClick={() => onRevealPath(f.path)}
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
                )}
              </div>
            </>
          ) : null}
        </div>
      )}

      {/* 3) LARGE FILES VIEW (instant 0ms filter over unified insights!) */}
      {mode === "large" && (
        <div className="flex-1 min-h-0 flex flex-col gap-3">
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-white/[0.07] bg-white/[0.025] px-3.5 py-2.5 text-[11px]">
            <div className="flex flex-wrap items-center gap-2">
              <div className="flex items-center gap-1">
                <span className="text-slate-500">大于:</span>
                {[50, 100, 500].map((mb) => (
                  <button
                    key={mb}
                    onClick={() => setLargeMinMb(mb)}
                    className={`px-2 py-1 rounded font-mono cursor-pointer ${
                      largeMinMb === mb
                        ? "bg-white/[0.12] text-white"
                        : "text-slate-400 hover:text-slate-200"
                    }`}
                  >
                    {mb}MB
                  </button>
                ))}
              </div>

              <div className="flex items-center gap-1">
                <span className="text-slate-500">沉睡:</span>
                {[
                  { label: "全部", days: null },
                  { label: "30天+", days: 30 },
                  { label: "90天+", days: 90 },
                  { label: "1年+", days: 365 },
                ].map((opt) => (
                  <button
                    key={opt.label}
                    onClick={() => setLargeOlderDays(opt.days)}
                    className={`px-2 py-1 rounded font-mono cursor-pointer ${
                      largeOlderDays === opt.days
                        ? "bg-amber-500/20 text-amber-200"
                        : "text-slate-400 hover:text-slate-200"
                    }`}
                  >
                    {opt.label}
                  </button>
                ))}
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-1.5">
              <div className="relative">
                <Search className="w-3 h-3 text-slate-500 absolute left-2 top-1/2 -translate-y-1/2" />
                <input
                  type="text"
                  value={largeSearch}
                  onChange={(e) => setLargeSearch(e.target.value)}
                  placeholder="筛文件名/路径..."
                  className="w-28 pl-6 pr-2 py-1 text-[11px] rounded-lg bg-white/[0.04] border border-white/[0.08] text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-cyan-500/50"
                />
              </div>
              <div className="flex items-center gap-1">
                {["all", "installer", "archive", "media", "model", "data"].map((k) => (
                  <button
                    key={k}
                    onClick={() => setLargeKindFilter(k)}
                    className={`px-2 py-1 rounded capitalize cursor-pointer ${
                      largeKindFilter === k
                        ? "bg-white/[0.12] text-white"
                        : "text-slate-400 hover:text-slate-200"
                    }`}
                  >
                    {k}
                  </button>
                ))}
              </div>
              <button
                onClick={largeSel.invert}
                disabled={visibleLargeFiles.length === 0}
                className="px-2 py-1.5 rounded-lg text-[11px] bg-white/[0.04] hover:bg-white/[0.1] border border-white/[0.08] text-slate-300 cursor-pointer disabled:opacity-40"
              >
                反选
              </button>
              {renderDualCleanButtons(
                "large_perm",
                selectedLargeFiles.map((f) => f.path),
                selectedLargeBytes
              )}
            </div>
          </div>

          <div className="flex-1 min-h-0 rounded-xl border border-white/[0.07] bg-white/[0.02] overflow-hidden flex flex-col">
            <div className="grid grid-cols-[36px_1fr_84px_64px_96px_40px] items-center px-3.5 py-2 text-[11px] font-medium text-slate-500 border-b border-white/[0.06] bg-white/[0.02]">
              <div className="flex items-center">
                {renderSelectAllBox(
                  visibleLargeFiles.length,
                  largeSel.selectedCount,
                  largeSel.toggleAll
                )}
              </div>
              <SortHeader
                label={`大文件 (${largeSel.selectedCount}/${visibleLargeFiles.length})`}
                column="name"
                activeColumn={largeSortKey}
                dir={largeSortDir}
                onSort={handleLargeSort}
              />
              <SortHeader
                label="类型"
                column="kind"
                activeColumn={largeSortKey}
                dir={largeSortDir}
                onSort={handleLargeSort}
              />
              <SortHeader
                label="未动"
                column="stale"
                activeColumn={largeSortKey}
                dir={largeSortDir}
                onSort={handleLargeSort}
                align="right"
              />
              <SortHeader
                label="大小"
                column="size"
                activeColumn={largeSortKey}
                dir={largeSortDir}
                onSort={handleLargeSort}
                align="right"
              />
              <span />
            </div>

            {insightsLoading && !insights ? (
              <div className="flex-1 flex flex-col items-center justify-center gap-2 text-xs text-slate-400">
                <Loader2 className="w-5 h-5 text-cyan-400 animate-spin" />
                <span>高速扫描大文件中...</span>
              </div>
            ) : visibleLargeFiles.length === 0 ? (
              <div className="flex-1 flex items-center justify-center text-xs text-slate-500">
                当前筛选条件下没有大文件。
              </div>
            ) : (
              <div className="flex-1 overflow-y-auto divide-y divide-white/[0.04]">
                {visibleLargeFiles.map((f, idx) => {
                  const checked = largeSel.isSelected(f.path);
                  return (
                    <div
                      key={f.path}
                      onClick={(e) => largeSel.handleClick(idx, f.path, e)}
                      onMouseEnter={() => largeSel.handlePaintEnter(idx)}
                      className={`grid grid-cols-[36px_1fr_84px_64px_96px_40px] items-center px-3.5 py-2.5 text-xs transition cursor-pointer ${
                        checked ? "bg-cyan-500/[0.08]" : "hover:bg-white/[0.035]"
                      } ${shredRowClass(f.path)}`}
                    >
                      <div
                        onMouseDown={(e) => largeSel.handlePaintStart(idx, f.path, e)}
                        className="flex items-center py-1 pr-2"
                      >
                        <span
                          className={`w-4 h-4 rounded flex items-center justify-center border transition ${
                            checked
                              ? "bg-cyan-500 border-cyan-400 text-slate-950"
                              : "border-white/20 bg-white/[0.03]"
                          }`}
                        >
                          {checked && <Check className="w-3 h-3 stroke-[3]" />}
                        </span>
                      </div>
                      <div className="min-w-0 pr-3">
                        <div className="flex items-center gap-2">
                          <span className="font-medium text-slate-100 truncate">{f.name}</span>
                          {renderShredBadge(f.path)}
                        </div>
                        <div className="text-[10px] font-mono text-slate-500 truncate">
                          {f.path}
                        </div>
                      </div>
                      <div>
                        <span
                          className={`text-[10px] px-1.5 py-0.5 rounded border font-mono uppercase ${
                            KIND_BADGE[f.kind] ?? KIND_BADGE.other
                          }`}
                        >
                          {f.kind}
                        </span>
                      </div>
                      <div className="text-right font-mono text-[11px] text-slate-400">
                        {f.modified_days_ago !== null ? `${f.modified_days_ago}d` : "-"}
                      </div>
                      <div className="text-right font-mono tabular-nums font-semibold text-amber-200">
                        {formatBytes(f.size_bytes)}
                      </div>
                      <div
                        className="flex justify-end"
                        onClick={(e) => e.stopPropagation()}
                      >
                        <button
                          title="在 Finder 中显示"
                          onClick={() => onRevealPath(f.path)}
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

      {/* 4) FRAGMENTED / TINY FILES VIEW (with Select-All + batch Trash & Permanent Delete!) */}
      {mode === "tiny" && (
        <div className="flex-1 min-h-0 flex flex-col gap-3">
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-white/[0.07] bg-white/[0.025] px-3.5 py-2.5 text-[11px]">
            <div className="flex items-center gap-2">
              <span className="text-slate-400">
                显示包含 ≥ <strong className="text-white">{tinyMinFiles}</strong> 个碎文件（≤ 64 KB）的目录：
              </span>
              {[200, 500, 2000].map((n) => (
                <button
                  key={n}
                  onClick={() => setTinyMinFiles(n)}
                  className={`px-2 py-1 rounded font-mono cursor-pointer ${
                    tinyMinFiles === n
                      ? "bg-white/[0.12] text-white"
                      : "text-slate-400 hover:text-slate-200"
                  }`}
                >
                  {n}+
                </button>
              ))}
            </div>
            <div className="flex flex-wrap items-center gap-1.5">
              <div className="relative">
                <Search className="w-3 h-3 text-slate-500 absolute left-2 top-1/2 -translate-y-1/2" />
                <input
                  type="text"
                  value={tinySearch}
                  onChange={(e) => setTinySearch(e.target.value)}
                  placeholder="筛目录..."
                  className="w-28 pl-6 pr-2 py-1 text-[11px] rounded-lg bg-white/[0.04] border border-white/[0.08] text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-cyan-500/50"
                />
              </div>
              <button
                onClick={tinySel.invert}
                disabled={visibleTinyDirs.length === 0}
                className="px-2 py-1.5 rounded-lg text-[11px] bg-white/[0.04] hover:bg-white/[0.1] border border-white/[0.08] text-slate-300 cursor-pointer disabled:opacity-40"
              >
                反选
              </button>
              {renderDualCleanButtons(
                "tiny_perm",
                selectedTinyDirs.map((d) => d.path),
                selectedTinyBytes
              )}
            </div>
          </div>

          <div className="flex-1 min-h-0 rounded-xl border border-white/[0.07] bg-white/[0.02] overflow-hidden flex flex-col">
            <div className="grid grid-cols-[34px_1fr_90px_76px_84px_52px_68px] items-center px-3.5 py-2 text-[11px] font-medium text-slate-500 border-b border-white/[0.06] bg-white/[0.02]">
              <div className="flex items-center">
                {renderSelectAllBox(
                  visibleTinyDirs.length,
                  tinySel.selectedCount,
                  tinySel.toggleAll
                )}
              </div>
              <SortHeader
                label={`碎文件聚集目录 (${tinySel.selectedCount}/${visibleTinyDirs.length})`}
                column="name"
                activeColumn={tinySortKey}
                dir={tinySortDir}
                onSort={handleTinySort}
              />
              <SortHeader
                label="碎文件数"
                column="count"
                activeColumn={tinySortKey}
                dir={tinySortDir}
                onSort={handleTinySort}
                align="right"
              />
              <SortHeader
                label="平均大小"
                column="avg"
                activeColumn={tinySortKey}
                dir={tinySortDir}
                onSort={handleTinySort}
                align="right"
              />
              <SortHeader
                label="总占用"
                column="size"
                activeColumn={tinySortKey}
                dir={tinySortDir}
                onSort={handleTinySort}
                align="right"
              />
              <SortHeader
                label="未动"
                column="stale"
                activeColumn={tinySortKey}
                dir={tinySortDir}
                onSort={handleTinySort}
                align="right"
              />
              <span className="text-right">操作</span>
            </div>

            {insightsLoading && !insights ? (
              <div className="flex-1 flex flex-col items-center justify-center gap-2 text-xs text-slate-400">
                <Loader2 className="w-5 h-5 text-cyan-400 animate-spin" />
                <span>定位碎文件热点目录中...</span>
              </div>
            ) : visibleTinyDirs.length === 0 ? (
              <div className="flex-1 flex items-center justify-center text-xs text-slate-500">
                没有超过 {tinyMinFiles} 个碎文件的聚集目录。
              </div>
            ) : (
              <div className="flex-1 overflow-y-auto divide-y divide-white/[0.04]">
                {visibleTinyDirs.map((d, idx) => {
                  const checked = tinySel.isSelected(d.path);
                  return (
                    <div
                      key={d.path}
                      onClick={(e) => tinySel.handleClick(idx, d.path, e)}
                      onMouseEnter={() => tinySel.handlePaintEnter(idx)}
                      className={`grid grid-cols-[34px_1fr_90px_76px_84px_52px_68px] items-center px-3.5 py-2.5 text-xs cursor-pointer transition ${
                        checked ? "bg-cyan-500/[0.08]" : "hover:bg-white/[0.035]"
                      } ${shredRowClass(d.path)}`}
                    >
                      <div
                        onMouseDown={(e) => tinySel.handlePaintStart(idx, d.path, e)}
                        className="flex items-center py-1 pr-2"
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
                        <div className="font-medium text-slate-100 truncate flex items-center gap-1.5">
                          <Folder className="w-3.5 h-3.5 text-amber-400 shrink-0" />
                          <span className="truncate">{d.name}</span>
                          {renderShredBadge(d.path)}
                        </div>
                        <div className="text-[10px] font-mono text-slate-500 truncate pl-5">
                          {d.path}
                        </div>
                      </div>
                      <div className="text-right font-mono tabular-nums font-semibold text-amber-300">
                        {d.tiny_file_count.toLocaleString()}
                      </div>
                      <div className="text-right font-mono text-[11px] text-slate-400">
                        {formatBytes(d.avg_file_bytes)}
                      </div>
                      <div className="text-right font-mono tabular-nums text-slate-200">
                        {formatBytes(d.total_bytes)}
                      </div>
                      <div className="text-right font-mono text-[11px] text-slate-500">
                        {d.modified_days_ago !== null ? `${d.modified_days_ago}d` : "-"}
                      </div>
                      <div
                        className="flex items-center justify-end gap-1"
                        onClick={(e) => e.stopPropagation()}
                      >
                        <button
                          title="在 Finder 中显示"
                          onClick={() => onRevealPath(d.path)}
                          className="p-1 rounded hover:bg-white/[0.08] text-slate-400 hover:text-slate-200 cursor-pointer"
                        >
                          <FolderOpen className="w-3.5 h-3.5" />
                        </button>
                        <button
                          title={`将 ${d.name} 移入废纸篓`}
                          onClick={() => trashPathsHelper([d.path], false)}
                          className="p-1 rounded hover:bg-rose-500/20 text-slate-400 hover:text-rose-400 cursor-pointer"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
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

      {/* 5) DUPLICATE FILES VIEW (3-stage ultra-fast deduper!) */}
      {mode === "dupes" && (
        <div className="flex-1 min-h-0 flex flex-col gap-3">
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-white/[0.07] bg-white/[0.025] px-3.5 py-2.5 text-xs">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-slate-400">最小文件:</span>
              {[1, 5, 20].map((mb) => (
                <button
                  key={mb}
                  onClick={() => runDupeScan(mb)}
                  disabled={dupeLoading}
                  className={`px-2 py-1 rounded font-mono text-[11px] cursor-pointer ${
                    dupeMinMb === mb
                      ? "bg-white/[0.12] text-white"
                      : "text-slate-400 hover:text-slate-200"
                  }`}
                >
                  {mb}MB+
                </button>
              ))}
              {dupeData && (
                <span className="font-mono text-[11px] text-slate-400">
                  发现 <strong className="text-amber-300">{dupeData.groups.length}</strong> 组 · 可省{" "}
                  <strong className="text-amber-200">
                    {formatBytes(dupeData.total_wasted_bytes)}
                  </strong>{" "}
                  ({(dupeData.elapsed_ms / 1000).toFixed(2)}s)
                </span>
              )}
            </div>

            <div className="flex items-center gap-1.5">
              <button
                onClick={selectSmartKeepOneDupe}
                disabled={!dupeData || dupeData.groups.length === 0}
                className="px-2.5 py-1.5 rounded-lg text-[11px] bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-500/35 text-emerald-200 cursor-pointer disabled:opacity-40"
              >
                智能保留每组 1 份
              </button>
              <button
                onClick={() => setSelectedDupes({})}
                disabled={selectedDupeEntries.length === 0}
                className="px-2 py-1.5 rounded-lg text-[11px] text-slate-400 hover:text-slate-200 cursor-pointer disabled:opacity-30"
              >
                清空
              </button>
              {renderDualCleanButtons(
                "dupes_perm",
                selectedDupeEntries.map((x) => x.path),
                selectedDupeBytes
              )}
            </div>
          </div>

          <div className="flex-1 min-h-0 rounded-xl border border-white/[0.07] bg-white/[0.02] overflow-y-auto p-3 space-y-2.5">
            {dupeLoading ? (
              <div className="h-full flex flex-col items-center justify-center gap-2 text-xs text-slate-400">
                <Loader2 className="w-5 h-5 text-cyan-400 animate-spin" />
                <span>三级去重扫描中（大小分组 → 首尾 4KB 哈希 → 全量校验）...</span>
              </div>
            ) : !dupeData || dupeData.groups.length === 0 ? (
              <div className="h-full flex items-center justify-center text-xs text-slate-500">
                太干净了，没有发现大于 {dupeMinMb} MB 的完全重复文件！
              </div>
            ) : (
              dupeData.groups.map((g) => (
                <div
                  key={g.hash}
                  className="rounded-xl border border-white/[0.07] bg-white/[0.015] overflow-hidden"
                >
                  <div className="px-3.5 py-2 bg-white/[0.025] border-b border-white/[0.05] flex items-center justify-between text-[11px]">
                    <span className="font-mono text-slate-200">
                      单份 <strong className="text-white">{formatBytes(g.size_bytes)}</strong> ×{" "}
                      {g.files.length} 份完全相同
                    </span>
                    <span className="font-mono text-amber-300">
                      冗余占用 {formatBytes(g.wasted_bytes)}
                    </span>
                  </div>
                  <div className="divide-y divide-white/[0.04]">
                    {g.files.map((f, idx) => {
                      const checked = !!selectedDupes[f.path];
                      return (
                        <div
                          key={f.path}
                          onClick={() => {
                            const willSelect = !selectedDupes[f.path];
                            if (willSelect) {
                              const othersUnselected = g.files.filter(
                                (other) => other.path !== f.path && !selectedDupes[other.path]
                              ).length;
                              if (othersUnselected === 0) {
                                onToast("🛡️ 为防文件彻底丢失，每组重复文件至少保留 1 份副本！");
                                return;
                              }
                            }
                            setSelectedDupes((p) => ({ ...p, [f.path]: willSelect }));
                          }}
                          className={`grid grid-cols-[32px_58px_1fr_54px_38px] items-center px-3.5 py-2 text-xs cursor-pointer transition ${
                            checked ? "bg-cyan-500/[0.08]" : "hover:bg-white/[0.03]"
                          } ${shredRowClass(f.path)}`}
                        >
                          <div>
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
                          <div>
                            <span
                              className={`text-[9px] font-mono px-1.5 py-0.5 rounded border ${
                                idx === 0
                                  ? "bg-emerald-500/15 text-emerald-300 border-emerald-500/30"
                                  : "bg-amber-500/15 text-amber-300 border-amber-500/30"
                              }`}
                            >
                              {idx === 0 ? "建议保留" : "重复副本"}
                            </span>
                          </div>
                          <div className="min-w-0 pr-3">
                            <div className="flex items-center gap-2">
                              <span className="text-slate-100 font-medium truncate">{f.name}</span>
                              {renderShredBadge(f.path)}
                            </div>
                            <div className="text-[10px] font-mono text-slate-500 truncate">
                              {f.path}
                            </div>
                          </div>
                          <div className="text-right font-mono text-[11px] text-slate-500">
                            {f.modified_days_ago !== null ? `${f.modified_days_ago}d` : "-"}
                          </div>
                          <div
                            className="flex justify-end"
                            onClick={(e) => e.stopPropagation()}
                          >
                            <button
                              title="在 Finder 中显示"
                              onClick={() => onRevealPath(f.path)}
                              className="p-1 rounded hover:bg-white/[0.08] text-slate-400 hover:text-slate-200 cursor-pointer"
                            >
                              <FolderOpen className="w-3.5 h-3.5" />
                            </button>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>
              ))
            )}
          </div>
        </div>
      )}

      {/* 6) DISK EXPLORER VIEW */}
      {mode === "explorer" && (
        <div className="flex-1 min-h-0 flex flex-col gap-3">
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-white/[0.07] bg-white/[0.025] px-3.5 py-2">
            <div className="flex items-center gap-1 text-xs overflow-x-auto">
              {navStack.map((node, idx) => (
                <React.Fragment key={`${node.path}-${idx}`}>
                  {idx > 0 && <ChevronRight className="w-3.5 h-3.5 text-slate-600 shrink-0" />}
                  <button
                    onClick={() => setNavStack((prev) => prev.slice(0, idx + 1))}
                    className={`px-1.5 py-0.5 rounded font-mono transition cursor-pointer shrink-0 ${
                      idx === navStack.length - 1
                        ? "text-cyan-300 bg-cyan-500/10"
                        : "text-slate-400 hover:text-slate-200"
                    }`}
                  >
                    {node.name}
                  </button>
                </React.Fragment>
              ))}
            </div>

            {diskData && currentNode && (
              <div className="text-[11px] font-mono text-slate-400 shrink-0">
                <span className="text-white font-semibold">
                  {formatBytes(currentNode.size_bytes)}
                </span>{" "}
                · {currentNode.file_count.toLocaleString()} 文件 ·{" "}
                {(diskData.elapsed_ms / 1000).toFixed(2)}s
              </div>
            )}
          </div>

          {diskLoading ? (
            <div className="flex-1 rounded-xl border border-white/[0.07] bg-white/[0.02] flex flex-col items-center justify-center gap-2 text-xs text-slate-400">
              <Loader2 className="w-5 h-5 text-cyan-400 animate-spin" />
              <span>APFS 物理空间扫描 {scanPath}...</span>
            </div>
          ) : currentNode ? (
            <>
              <div className="rounded-xl border border-white/[0.07] bg-white/[0.02] p-3">
                <div className="text-[11px] text-slate-500 mb-2 flex items-center justify-between">
                  <span>可视化空间色块（点击任意目录继续下钻）</span>
                  <span className="font-mono">{currentNode.path}</span>
                </div>
                <div className="flex flex-wrap gap-1.5 min-h-[120px]">
                  {currentNode.children.slice(0, 12).map((child, idx) => {
                    const share =
                      currentNode.size_bytes > 0
                        ? (child.size_bytes / currentNode.size_bytes) * 100
                        : 0;
                    const basis = Math.max(12, Math.min(100, share * 1.4));
                    const palette = TREEMAP_PALETTE[idx % TREEMAP_PALETTE.length];
                    return (
                      <button
                        key={`${child.path}-${child.name}`}
                        onClick={() => drillInto(child)}
                        title={`${child.name} — ${formatBytes(child.size_bytes)} (${share.toFixed(1)}%)`}
                        style={{
                          flexGrow: Math.max(1, Math.round(share)),
                          flexBasis: `${basis}%`,
                        }}
                        className={`min-w-[115px] h-[56px] rounded-lg border bg-gradient-to-br p-2 text-left flex flex-col justify-between transition ${palette} ${
                          child.is_dir ? "cursor-pointer" : "cursor-default opacity-85"
                        }`}
                      >
                        <div className="flex items-center gap-1 text-[11px] font-medium text-white truncate">
                          {child.is_dir ? (
                            <Folder className="w-3 h-3 shrink-0 opacity-80" />
                          ) : (
                            <FileIcon className="w-3 h-3 shrink-0 opacity-80" />
                          )}
                          <span className="truncate">{child.name}</span>
                        </div>
                        <div className="flex items-center justify-between text-[10px] font-mono text-slate-200/90">
                          <span>{formatBytes(child.size_bytes)}</span>
                          <span>{share.toFixed(1)}%</span>
                        </div>
                      </button>
                    );
                  })}
                </div>
              </div>

              <div className="flex-1 min-h-0 rounded-xl border border-white/[0.07] bg-white/[0.02] overflow-hidden flex flex-col">
                <div className="grid grid-cols-[1fr_110px_70px_86px_74px] px-3.5 py-2 text-[11px] font-medium text-slate-500 border-b border-white/[0.06] bg-white/[0.02]">
                  <SortHeader
                    label="名称"
                    column="name"
                    activeColumn={expSortKey}
                    dir={expSortDir}
                    onSort={handleExpSort}
                  />
                  <SortHeader
                    label="占比"
                    column="size"
                    activeColumn={expSortKey}
                    dir={expSortDir}
                    onSort={handleExpSort}
                  />
                  <SortHeader
                    label="文件数"
                    column="files"
                    activeColumn={expSortKey}
                    dir={expSortDir}
                    onSort={handleExpSort}
                    align="right"
                  />
                  <SortHeader
                    label="大小"
                    column="size"
                    activeColumn={expSortKey}
                    dir={expSortDir}
                    onSort={handleExpSort}
                    align="right"
                  />
                  <span className="text-right">操作</span>
                </div>
                <div className="flex-1 overflow-y-auto divide-y divide-white/[0.04]">
                  {[...currentNode.children]
                    .sort((a, b) => {
                      const m = expSortDir === "asc" ? 1 : -1;
                      if (expSortKey === "name") return a.name.localeCompare(b.name) * m;
                      if (expSortKey === "files") return (a.file_count - b.file_count) * m;
                      return (a.size_bytes - b.size_bytes) * m;
                    })
                    .map((child) => {
                    const share =
                      currentNode.size_bytes > 0
                        ? (child.size_bytes / currentNode.size_bytes) * 100
                        : 0;
                    const isSynthetic = child.name.startsWith("(");
                    return (
                      <div
                        key={`${child.path}-${child.name}`}
                        onClick={() => child.is_dir && !isSynthetic && drillInto(child)}
                        className={`grid grid-cols-[1fr_110px_70px_86px_74px] items-center px-3.5 py-2 text-xs hover:bg-white/[0.035] transition ${
                          child.is_dir && !isSynthetic ? "cursor-pointer" : ""
                        } ${shredRowClass(child.path)}`}
                      >
                        <div className="flex items-center gap-2 min-w-0 pr-2">
                          {child.is_dir ? (
                            <Folder className="w-3.5 h-3.5 text-cyan-400 shrink-0" />
                          ) : (
                            <FileIcon className="w-3.5 h-3.5 text-slate-500 shrink-0" />
                          )}
                          <span className="truncate text-slate-200">{child.name}</span>
                          {renderShredBadge(child.path)}
                        </div>
                        <div className="flex items-center gap-2 pr-2">
                          <div className="flex-1 h-1.5 rounded-full bg-white/[0.06] overflow-hidden">
                            <div
                              className="h-full rounded-full bg-cyan-400"
                              style={{ width: `${Math.max(2, share)}%` }}
                            />
                          </div>
                          <span className="text-[10px] font-mono text-slate-400 w-9 text-right">
                            {share.toFixed(0)}%
                          </span>
                        </div>
                        <div className="text-right font-mono text-[11px] text-slate-500">
                          {child.file_count.toLocaleString()}
                        </div>
                        <div className="text-right font-mono tabular-nums text-slate-200">
                          {formatBytes(child.size_bytes)}
                        </div>
                        <div
                          className="flex items-center justify-end gap-1"
                          onClick={(e) => e.stopPropagation()}
                        >
                          {!isSynthetic && (
                            <>
                              <button
                                title="在 Finder 中显示"
                                onClick={() => onRevealPath(child.path)}
                                className="p-1 rounded hover:bg-white/[0.08] text-slate-400 hover:text-slate-200 cursor-pointer"
                              >
                                <FolderOpen className="w-3.5 h-3.5" />
                              </button>
                              <button
                                title={`将 ${child.name} 移入废纸篓`}
                                onClick={() => trashPathsHelper([child.path], false)}
                                className="p-1 rounded hover:bg-rose-500/20 text-slate-400 hover:text-rose-400 cursor-pointer"
                              >
                                <Trash2 className="w-3.5 h-3.5" />
                              </button>
                            </>
                          )}
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
            </>
          ) : null}
        </div>
      )}

      {/* ==================== X-RAY MODE ==================== */}
      {mode === "xray" && (
        <XrayView
          onRevealPath={onRevealPath}
          onToast={onToast}
          onTrashChanged={refreshTrashSize}
        />
      )}

      {/* ==================== AI & ZOMBIE BUILD RADAR MODE ==================== */}
      {mode === "radar" && (
        <RadarView
          onRevealPath={onRevealPath}
          onToast={onToast}
          onTrashChanged={refreshTrashSize}
        />
      )}
    </div>
  );
};
