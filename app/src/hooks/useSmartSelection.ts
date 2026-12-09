import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";

export interface SmartSelection {
  selectedMap: Record<string, boolean>;
  selectedCount: number;
  allSelected: boolean;
  someSelected: boolean;
  isSelected: (key: string) => boolean;
  isDragging: boolean;
  /** Click handler supporting Shift+Click range selection & single toggle. */
  handleClick: (index: number, key: string, e: React.MouseEvent) => void;
  /** Mousedown on checkbox cell starts smooth drag-to-paint selection. */
  handlePaintStart: (index: number, key: string, e: React.MouseEvent) => void;
  /** Mouseenter on row/checkbox paints continuously (interpolating skipped rows). */
  handlePaintEnter: (index: number) => void;
  toggleAll: () => void;
  invert: () => void;
  clear: () => void;
  setKeys: (keys: string[], checked: boolean) => void;
  replaceAll: (next: Record<string, boolean>) => void;
}

/**
 * Finder-grade multi-selection hook:
 * - Shift + Click: contiguous range selection (adds or removes matching anchor state)
 * - Hold & Drag across checkboxes: smooth drag-to-paint with fast-move interpolation
 * - Toggle All / Invert / Clear / Rule-based batch selection
 */
export function useSmartSelection(visibleKeys: string[]): SmartSelection {
  const [selectedMap, setSelectedMap] = useState<Record<string, boolean>>({});
  const [isDragging, setIsDragging] = useState(false);

  const anchorIndexRef = useRef<number | null>(null);
  const paintActiveRef = useRef(false);
  const paintTargetValRef = useRef(true);
  const lastPaintIndexRef = useRef<number | null>(null);
  const suppressNextClickRef = useRef(false);
  const keysRef = useRef(visibleKeys);
  keysRef.current = visibleKeys;

  useEffect(() => {
    const stopPaint = () => {
      if (paintActiveRef.current) {
        paintActiveRef.current = false;
        lastPaintIndexRef.current = null;
        setIsDragging(false);
      }
    };
    window.addEventListener("mouseup", stopPaint);
    window.addEventListener("blur", stopPaint);
    return () => {
      window.removeEventListener("mouseup", stopPaint);
      window.removeEventListener("blur", stopPaint);
    };
  }, []);

  const applyRange = useCallback((fromIdx: number, toIdx: number, value: boolean) => {
    const keys = keysRef.current;
    const lo = Math.max(0, Math.min(fromIdx, toIdx));
    const hi = Math.min(keys.length - 1, Math.max(fromIdx, toIdx));
    setSelectedMap((prev) => {
      const next = { ...prev };
      for (let i = lo; i <= hi; i++) {
        next[keys[i]] = value;
      }
      return next;
    });
  }, []);

  const handlePaintStart = useCallback(
    (index: number, key: string, e: React.MouseEvent) => {
      if (e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation();

      if (e.shiftKey && anchorIndexRef.current !== null) {
        const targetVal = !selectedMap[key];
        applyRange(anchorIndexRef.current, index, targetVal);
        anchorIndexRef.current = index;
        suppressNextClickRef.current = true;
        return;
      }

      const targetVal = !selectedMap[key];
      paintActiveRef.current = true;
      paintTargetValRef.current = targetVal;
      lastPaintIndexRef.current = index;
      anchorIndexRef.current = index;
      suppressNextClickRef.current = true;
      setIsDragging(true);

      setSelectedMap((prev) => ({ ...prev, [key]: targetVal }));
    },
    [selectedMap, applyRange]
  );

  const handlePaintEnter = useCallback(
    (index: number) => {
      if (!paintActiveRef.current) return;
      const from = lastPaintIndexRef.current ?? index;
      applyRange(from, index, paintTargetValRef.current);
      lastPaintIndexRef.current = index;
      anchorIndexRef.current = index;
    },
    [applyRange]
  );

  const handleClick = useCallback(
    (index: number, key: string, e: React.MouseEvent) => {
      if (suppressNextClickRef.current) {
        suppressNextClickRef.current = false;
        return;
      }
      if (e.shiftKey && anchorIndexRef.current !== null) {
        const targetVal = !selectedMap[key];
        applyRange(anchorIndexRef.current, index, targetVal);
        anchorIndexRef.current = index;
        return;
      }
      anchorIndexRef.current = index;
      setSelectedMap((prev) => ({ ...prev, [key]: !prev[key] }));
    },
    [selectedMap, applyRange]
  );

  const selectedCount = useMemo(
    () => visibleKeys.reduce((acc, k) => (selectedMap[k] ? acc + 1 : acc), 0),
    [visibleKeys, selectedMap]
  );

  const allSelected = visibleKeys.length > 0 && selectedCount === visibleKeys.length;
  const someSelected = selectedCount > 0 && selectedCount < visibleKeys.length;

  const isSelected = useCallback((key: string) => !!selectedMap[key], [selectedMap]);

  const toggleAll = useCallback(() => {
    const keys = keysRef.current;
    setSelectedMap((prev) => {
      const all = keys.length > 0 && keys.every((k) => prev[k]);
      const next = { ...prev };
      for (const k of keys) next[k] = !all;
      return next;
    });
  }, []);

  const invert = useCallback(() => {
    const keys = keysRef.current;
    setSelectedMap((prev) => {
      const next = { ...prev };
      for (const k of keys) next[k] = !prev[k];
      return next;
    });
  }, []);

  const clear = useCallback(() => {
    anchorIndexRef.current = null;
    setSelectedMap({});
  }, []);

  const setKeys = useCallback((keys: string[], checked: boolean) => {
    setSelectedMap((prev) => {
      const next = { ...prev };
      for (const k of keys) next[k] = checked;
      return next;
    });
  }, []);

  const replaceAll = useCallback((next: Record<string, boolean>) => {
    anchorIndexRef.current = null;
    setSelectedMap(next);
  }, []);

  return useMemo(
    () => ({
      selectedMap,
      selectedCount,
      allSelected,
      someSelected,
      isSelected,
      isDragging,
      handleClick,
      handlePaintStart,
      handlePaintEnter,
      toggleAll,
      invert,
      clear,
      setKeys,
      replaceAll,
    }),
    [
      selectedMap,
      selectedCount,
      allSelected,
      someSelected,
      isSelected,
      isDragging,
      handleClick,
      handlePaintStart,
      handlePaintEnter,
      toggleAll,
      invert,
      clear,
      setKeys,
      replaceAll,
    ]
  );
}
