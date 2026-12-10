import React from "react";
import { ArrowDown, ArrowUp, ArrowUpDown } from "lucide-react";

export type SortDir = "asc" | "desc";

interface SortHeaderProps<K extends string> {
  label: string;
  column: K;
  activeColumn: K;
  dir: SortDir;
  onSort: (column: K) => void;
  align?: "left" | "right";
  className?: string;
}

export function SortHeader<K extends string>({
  label,
  column,
  activeColumn,
  dir,
  onSort,
  align = "left",
  className = "",
}: SortHeaderProps<K>) {
  const active = activeColumn === column;
  return (
    <button
      type="button"
      onClick={() => onSort(column)}
      title={`按「${label}」排序（再次点击切换升序/降序）`}
      className={`inline-flex items-center gap-1 select-none transition cursor-pointer hover:text-slate-200 ${
        align === "right" ? "justify-end w-full" : "justify-start"
      } ${active ? "text-cyan-300 font-semibold" : "text-slate-500"} ${className}`}
    >
      <span>{label}</span>
      {active ? (
        dir === "asc" ? (
          <ArrowUp className="w-3 h-3 text-cyan-300 shrink-0" />
        ) : (
          <ArrowDown className="w-3 h-3 text-cyan-300 shrink-0" />
        )
      ) : (
        <ArrowUpDown className="w-2.5 h-2.5 opacity-40 shrink-0" />
      )}
    </button>
  );
}

/** Standard helper: clicking active column flips direction; clicking a new column uses its natural default. */
export function nextSortState<K extends string>(
  currentKey: K,
  currentDir: SortDir,
  clickedKey: K,
  defaultDirForKey: (k: K) => SortDir
): { key: K; dir: SortDir } {
  if (currentKey === clickedKey) {
    return { key: currentKey, dir: currentDir === "desc" ? "asc" : "desc" };
  }
  return { key: clickedKey, dir: defaultDirForKey(clickedKey) };
}
