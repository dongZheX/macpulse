import React, { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Check, HardDrive, Battery, Cpu, PanelRightClose, PanelRightOpen } from "lucide-react";
import { MenuBarConfig, MenuBarPet, SystemSnapshot } from "../types";

interface MenuBarPickerProps {
  systemSnap: SystemSnapshot | null;
  onToast: (msg: string) => void;
}

const PET_OPTIONS: { id: MenuBarPet; emoji: string; name: string; desc: string }[] = [
  { id: "cat", emoji: "🐱", name: "奔跑小猫", desc: "CPU 负载越高，跑得越快" },
  { id: "dog", emoji: "🐕", name: "奔跑小狗", desc: "欢快小跑，活力反馈系统负载" },
  { id: "rabbit", emoji: "🐇", name: "蹦跳小兔", desc: "弹性跳跃，高负载冲刺模式" },
  { id: "pulse", emoji: "⚡", name: "经典脉冲", desc: "静态极简图标，零动画开销" },
];

export const MenuBarPicker: React.FC<MenuBarPickerProps> = ({ systemSnap, onToast }) => {
  const [open, setOpen] = useState(false);
  const [cfg, setCfg] = useState<MenuBarConfig>({
    pet: "cat",
    show_cpu_mem: true,
    show_disk_health: true,
    show_battery: false,
    organizer_enabled: true,
    organizer_collapsed: false,
    organizer_auto_collapse_secs: 10,
  });
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    invoke<MenuBarConfig>("get_menubar_config_cmd")
      .then((c) => setCfg(c))
      .catch(() => {});

    let unlisten: (() => void) | null = null;
    listen<MenuBarConfig>("macpulse-menubar-config", (ev) => {
      if (ev.payload) setCfg(ev.payload);
    })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});

    return () => {
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (!open) return;
    const onDocClick = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    window.addEventListener("mousedown", onDocClick);
    return () => window.removeEventListener("mousedown", onDocClick);
  }, [open]);

  const updateConfig = async (next: MenuBarConfig, toastMsg?: string) => {
    setCfg(next);
    try {
      const saved = await invoke<MenuBarConfig>("set_menubar_config_cmd", { config: next });
      setCfg(saved);
      if (toastMsg) onToast(toastMsg);
    } catch (err) {
      onToast(`保存菜单栏设置失败: ${String(err)}`);
    }
  };

  const activePet = PET_OPTIONS.find((p) => p.id === cfg.pet) ?? PET_OPTIONS[0];
  const cpuPct = Math.round(systemSnap?.cpu.total_usage ?? 12);
  const memPct = Math.round(systemSnap?.memory.used_percent ?? 58);
  const freeGb = Math.round((systemSnap?.disk.available_bytes ?? 45_000_000_000) / 1_000_000_000);
  const diskUsedPct = systemSnap?.disk.used_percent ?? 72;
  const diskDot = diskUsedPct >= 90 ? "🔴" : diskUsedPct >= 80 ? "🟡" : "🟢";
  const speedText =
    cfg.pet === "pulse"
      ? "静态"
      : cpuPct >= 85
        ? "极速冲刺"
        : cpuPct >= 40
          ? "加速奔跑"
          : cpuPct >= 15
            ? "轻快慢跑"
            : "悠闲散步";

  return (
    <div ref={ref} className="relative">
      <button
        onClick={() => setOpen((v) => !v)}
        title="自定义顶部菜单栏萌宠动画与磁盘健康状态"
        className="flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs bg-white/[0.04] hover:bg-white/[0.09] border border-white/[0.08] text-slate-200 transition cursor-pointer"
      >
        <span className="text-sm leading-none">{activePet.emoji}</span>
        <span className="hidden md:inline">菜单栏</span>
      </button>

      {open && (
        <div
          style={{ backgroundColor: "var(--mp-popover)" }}
          className="absolute right-0 mt-2 w-80 rounded-xl border border-white/[0.14] shadow-2xl p-3 z-50 space-y-3"
        >
          <div className="flex items-center justify-between">
            <span className="text-xs font-semibold text-white">顶部菜单栏萌宠与状态</span>
            <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-cyan-500/15 text-cyan-300">
              {speedText}
            </span>
          </div>

          {/* Live macOS Menu Bar Preview */}
          <div className="rounded-lg bg-black/35 border border-white/[0.08] px-3 py-2 flex items-center justify-between text-[11px] font-mono text-slate-200">
            <span className="text-[10px] text-slate-500">预览</span>
            <span className="flex items-center gap-1.5">
              <span>{activePet.emoji}</span>
              {cfg.show_cpu_mem && (
                <span>
                  {cpuPct}%·{memPct}%
                </span>
              )}
              {cfg.show_disk_health && (
                <span>
                  {diskDot}
                  {freeGb}G
                </span>
              )}
              {cfg.show_battery && systemSnap?.battery.percent !== null && (
                <span>🔋{systemSnap?.battery.percent ?? 90}%</span>
              )}
            </span>
          </div>

          {/* Pet Selector */}
          <div className="space-y-1">
            <div className="text-[10px] text-slate-500 font-medium">
              奔跑萌宠（速度实时反映 CPU 运行程度）
            </div>
            <div className="grid grid-cols-2 gap-1.5">
              {PET_OPTIONS.map((p) => {
                const selected = cfg.pet === p.id;
                return (
                  <button
                    key={p.id}
                    onClick={() =>
                      updateConfig({ ...cfg, pet: p.id }, `顶部菜单栏已切换为 ${p.emoji} ${p.name}`)
                    }
                    className={`flex items-center gap-2 px-2.5 py-2 rounded-lg text-left border transition cursor-pointer ${
                      selected
                        ? "bg-cyan-500/20 border-cyan-500/45 text-white"
                        : "bg-white/[0.03] border-white/[0.07] text-slate-300 hover:bg-white/[0.07]"
                    }`}
                  >
                    <span className="text-base leading-none">{p.emoji}</span>
                    <div className="min-w-0 flex-1">
                      <div className="text-[11px] font-medium truncate">{p.name}</div>
                    </div>
                    {selected && <Check className="w-3 h-3 text-cyan-300 shrink-0" />}
                  </button>
                );
              })}
            </div>
          </div>

          {/* Status Toggles */}
          <div className="space-y-1.5 pt-2 border-t border-white/[0.07]">
            <div className="text-[10px] text-slate-500 font-medium">状态栏附加指标</div>

            <button
              onClick={() => updateConfig({ ...cfg, show_cpu_mem: !cfg.show_cpu_mem })}
              className="w-full flex items-center justify-between px-2.5 py-1.5 rounded-lg bg-white/[0.03] hover:bg-white/[0.07] text-xs text-slate-200 cursor-pointer"
            >
              <span className="flex items-center gap-2">
                <Cpu className="w-3.5 h-3.5 text-cyan-400" />
                CPU 与内存占比
              </span>
              <span
                className={`text-[10px] font-mono px-1.5 py-0.5 rounded ${
                  cfg.show_cpu_mem
                    ? "bg-emerald-500/20 text-emerald-300"
                    : "bg-white/[0.06] text-slate-500"
                }`}
              >
                {cfg.show_cpu_mem ? "显示" : "隐藏"}
              </span>
            </button>

            <button
              onClick={() => updateConfig({ ...cfg, show_disk_health: !cfg.show_disk_health })}
              className="w-full flex items-center justify-between px-2.5 py-1.5 rounded-lg bg-white/[0.03] hover:bg-white/[0.07] text-xs text-slate-200 cursor-pointer"
            >
              <span className="flex items-center gap-2">
                <HardDrive className="w-3.5 h-3.5 text-emerald-400" />
                磁盘健康与剩余空间
              </span>
              <span
                className={`text-[10px] font-mono px-1.5 py-0.5 rounded ${
                  cfg.show_disk_health
                    ? "bg-emerald-500/20 text-emerald-300"
                    : "bg-white/[0.06] text-slate-500"
                }`}
              >
                {cfg.show_disk_health ? "显示" : "隐藏"}
              </span>
            </button>

            <button
              onClick={() => updateConfig({ ...cfg, show_battery: !cfg.show_battery })}
              className="w-full flex items-center justify-between px-2.5 py-1.5 rounded-lg bg-white/[0.03] hover:bg-white/[0.07] text-xs text-slate-200 cursor-pointer"
            >
              <span className="flex items-center gap-2">
                <Battery className="w-3.5 h-3.5 text-amber-400" />
                电池电量百分比
              </span>
              <span
                className={`text-[10px] font-mono px-1.5 py-0.5 rounded ${
                  cfg.show_battery
                    ? "bg-emerald-500/20 text-emerald-300"
                    : "bg-white/[0.06] text-slate-500"
                }`}
              >
                {cfg.show_battery ? "显示" : "隐藏"}
              </span>
            </button>

            <div className="text-[10px] text-slate-500 pt-0.5 leading-relaxed">
              磁盘灯：🟢 &lt;80% 健康 · 🟡 80–89% 偏紧 · 🔴 ≥90% 告急
            </div>
          </div>

          {/* Zero-Permission Menu Bar Icon Organizer (Hidden Bar Style) */}
          <div className="space-y-2 pt-2 border-t border-white/[0.08]">
            <div className="flex items-center justify-between">
              <span className="text-[11px] font-semibold text-white flex items-center gap-1.5">
                {cfg.organizer_collapsed ? (
                  <PanelRightOpen className="w-3.5 h-3.5 text-cyan-400" />
                ) : (
                  <PanelRightClose className="w-3.5 h-3.5 text-cyan-400" />
                )}
                顶部图标收纳（免权限折叠）
              </span>
              <button
                onClick={() =>
                  updateConfig(
                    {
                      ...cfg,
                      organizer_enabled: !cfg.organizer_enabled,
                      organizer_collapsed: false,
                    },
                    !cfg.organizer_enabled ? "已开启顶部状态栏图标收纳" : "已关闭顶部状态栏图标收纳"
                  )
                }
                className={`text-[10px] font-mono px-2 py-0.5 rounded border cursor-pointer transition ${
                  cfg.organizer_enabled
                    ? "bg-emerald-500/20 text-emerald-300 border-emerald-500/35"
                    : "bg-white/[0.05] text-slate-400 border-white/[0.08]"
                }`}
              >
                {cfg.organizer_enabled ? "已开启" : "已关闭"}
              </button>
            </div>

            {cfg.organizer_enabled && (
              <>
                <div className="flex items-center gap-1.5">
                  <button
                    onClick={async () => {
                      try {
                        const updated = await invoke<MenuBarConfig>("toggle_menubar_organizer_cmd");
                        setCfg(updated);
                      } catch (err) {
                        onToast(String(err));
                      }
                    }}
                    className="flex-1 py-1.5 px-2.5 rounded-lg text-xs font-medium bg-cyan-500/20 hover:bg-cyan-500/30 border border-cyan-500/40 text-cyan-200 transition cursor-pointer"
                  >
                    {cfg.organizer_collapsed ? "‹ 立即展开隐藏图标" : "› 一键收起左侧图标"}
                  </button>
                </div>

                <div className="flex items-center justify-between text-[11px]">
                  <span className="text-slate-400">展开后自动收起</span>
                  <div className="flex items-center rounded-md bg-white/[0.04] border border-white/[0.08] p-0.5 font-mono text-[10px]">
                    {[
                      { label: "关", secs: 0 },
                      { label: "5s", secs: 5 },
                      { label: "10s", secs: 10 },
                      { label: "15s", secs: 15 },
                    ].map((opt) => (
                      <button
                        key={opt.secs}
                        onClick={() =>
                          updateConfig({ ...cfg, organizer_auto_collapse_secs: opt.secs })
                        }
                        className={`px-1.5 py-0.5 rounded cursor-pointer ${
                          cfg.organizer_auto_collapse_secs === opt.secs
                            ? "bg-cyan-500/25 text-cyan-200 font-semibold"
                            : "text-slate-400 hover:text-slate-200"
                        }`}
                      >
                        {opt.label}
                      </button>
                    ))}
                  </div>
                </div>

                <div className="text-[10px] text-slate-400 bg-white/[0.03] border border-white/[0.06] rounded-lg px-2.5 py-1.5 leading-relaxed">
                  用法：按住 <kbd className="px-1 rounded bg-white/[0.08] text-slate-200">⌘</kbd> 将想藏起来的图标拖到顶部{" "}
                  <code className="text-cyan-300">│</code> 分隔符左侧，点击 <code className="text-cyan-300">›</code> 瞬间隐藏（零录屏/辅助功能权限）。
                </div>
              </>
            )}
          </div>
        </div>
      )}
    </div>
  );
};
