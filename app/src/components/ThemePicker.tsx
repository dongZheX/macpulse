import React, { useEffect, useRef, useState } from "react";
import { Check, Palette } from "lucide-react";
import { THEMES, ThemeId } from "../themes";

interface ThemePickerProps {
  theme: ThemeId;
  onChange: (id: ThemeId) => void;
}

export const ThemePicker: React.FC<ThemePickerProps> = ({ theme, onChange }) => {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDocClick = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    document.addEventListener("mousedown", onDocClick);
    return () => document.removeEventListener("mousedown", onDocClick);
  }, [open]);

  const current = THEMES.find((t) => t.id === theme) ?? THEMES[0];

  return (
    <div ref={ref} className="relative no-drag">
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        title="切换界面主题"
        className="flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs bg-white/[0.04] hover:bg-white/[0.09] border border-white/[0.07] text-slate-300 transition cursor-pointer"
      >
        <Palette className="w-3.5 h-3.5 text-cyan-400" />
        <span className="hidden md:inline">{current.name}</span>
      </button>

      {open && (
        <div
          style={{ backgroundColor: "var(--mp-popover)" }}
          className="theme-popover absolute right-0 mt-1.5 w-52 rounded-xl border border-white/[0.14] shadow-2xl p-1.5 z-[100] opacity-100"
        >
          <div className="px-2 py-1 text-[10px] font-mono uppercase tracking-wider text-slate-500">
            界面主题
          </div>
          <div className="space-y-0.5">
            {THEMES.map((t) => {
              const active = t.id === theme;
              return (
                <button
                  key={t.id}
                  type="button"
                  onClick={() => {
                    onChange(t.id);
                    setOpen(false);
                  }}
                  className={`w-full flex items-center justify-between px-2 py-1.5 rounded-lg text-left transition cursor-pointer ${
                    active
                      ? "bg-cyan-500/15 text-white"
                      : "text-slate-300 hover:bg-white/[0.06]"
                  }`}
                >
                  <div className="flex items-center gap-2.5 min-w-0">
                    <div className="flex items-center -space-x-1 shrink-0">
                      {t.swatches.map((hex, i) => (
                        <span
                          key={i}
                          className="w-3.5 h-3.5 rounded-full border border-black/30"
                          style={{ backgroundColor: hex }}
                        />
                      ))}
                    </div>
                    <div className="min-w-0">
                      <div className="text-xs font-medium leading-tight truncate">
                        {t.name}
                      </div>
                      <div className="text-[10px] text-slate-500 leading-tight truncate">
                        {t.subtitle}
                      </div>
                    </div>
                  </div>
                  {active && <Check className="w-3.5 h-3.5 text-cyan-400 shrink-0" />}
                </button>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
};
