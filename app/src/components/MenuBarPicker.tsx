import React, { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Check, HardDrive, Battery, Cpu, Droplets, PanelRightClose, PanelRightOpen } from "lucide-react";
import {
  MenuBarConfig,
  MenuBarFillMetric,
  MenuBarLeftClickMode,
  MenuBarPet,
  NotchDisplayStatus,
  SystemSnapshot,
} from "../types";

interface MenuBarPickerProps {
  systemSnap: SystemSnapshot | null;
  onToast: (msg: string) => void;
}

const PET_OPTIONS: { id: MenuBarPet; emoji: string; name: string; desc: string }[] = [
  { id: "rabbit", emoji: "🐇", name: "装水小兔", desc: "跳跃速度=CPU，肚子水位=磁盘" },
  { id: "cat", emoji: "🐱", name: "装水小猫", desc: "奔跑速度=CPU，肚子水位=磁盘" },
  { id: "dog", emoji: "🐕", name: "装水小狗", desc: "小跑速度=CPU，肚子水位=磁盘" },
  { id: "pulse", emoji: "⚡", name: "经典脉冲", desc: "静态极简图标，零动画开销" },
];

interface IceBarStatus {
  accessibility_trusted: boolean;
  hidden_count: number;
}

export const MenuBarPicker: React.FC<MenuBarPickerProps> = ({ systemSnap, onToast }) => {
  const [open, setOpen] = useState(false);
  const [iceStatus, setIceStatus] = useState<IceBarStatus>({
    accessibility_trusted: false,
    hidden_count: 0,
  });
  const [notchStatus, setNotchStatus] = useState<NotchDisplayStatus>({
    supported: false,
    notch_hidden: false,
    current_resolution: "",
    alternate_resolution: "",
  });
  const [cfg, setCfg] = useState<MenuBarConfig>({
    pet: "rabbit",
    fill_metric: "disk",
    show_cpu_mem: false,
    show_disk_health: false,
    show_battery: false,
    organizer_enabled: true,
    organizer_collapsed: false,
    organizer_auto_collapse_secs: 10,
    left_click_mode: "ice_bar",
    hover_show_ice_bar: true,
  });
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    invoke<MenuBarConfig>("get_menubar_config_cmd")
      .then((c) => setCfg(c))
      .catch(() => {});

    let cancelled = false;
    let unlistenCfg: (() => void) | null = null;
    let unlistenNotch: (() => void) | null = null;
    listen<MenuBarConfig>("macpulse-menubar-config", (ev) => {
      if (ev.payload) setCfg(ev.payload);
    })
      .then((fn) => {
        if (cancelled) fn();
        else unlistenCfg = fn;
      })
      .catch(() => {});
    listen<NotchDisplayStatus>("macpulse-notch-status", (ev) => {
      if (ev.payload) setNotchStatus(ev.payload);
    })
      .then((fn) => {
        if (cancelled) fn();
        else unlistenNotch = fn;
      })
      .catch(() => {});

    return () => {
      cancelled = true;
      unlistenCfg?.();
      unlistenNotch?.();
    };
  }, []);

  useEffect(() => {
    if (!open) return;
    invoke<IceBarStatus>("get_ice_bar_status_cmd")
      .then((s) => setIceStatus(s))
      .catch(() => {});
    invoke<NotchDisplayStatus>("get_notch_status_cmd")
      .then((n) => setNotchStatus(n))
      .catch(() => {});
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

          {/* Live Concept Card: Speed = CPU, Water Level = Disk/Memory */}
          <div className="rounded-lg bg-cyan-500/[0.08] border border-cyan-500/25 px-3 py-2 text-[11px] space-y-1">
            <div className="flex items-center justify-between text-cyan-200 font-medium">
              <span className="flex items-center gap-1.5">
                <Droplets className="w-3.5 h-3.5" />
                一图双显 · 无需冗余数字
              </span>
              <span className="font-mono text-[10px]">
                {cfg.fill_metric === "memory"
                  ? `水位 ${memPct}%`
                  : cfg.fill_metric === "solid"
                    ? "实心"
                    : `水位 ${Math.round(diskUsedPct)}%`}
              </span>
            </div>
            <div className="text-[10px] text-slate-300/85">
              奔跑速度 = CPU（{cpuPct}%）· 肚子晃动水位 ={" "}
              {cfg.fill_metric === "memory"
                ? `内存（${memPct}%）`
                : cfg.fill_metric === "solid"
                  ? "关闭水位"
                  : `磁盘已用（${Math.round(diskUsedPct)}%，剩 ${freeGb}G）`}
            </div>
          </div>

          {/* Water Fill Metric Switcher */}
          {cfg.pet !== "pulse" && (
            <div className="flex items-center justify-between text-[11px]">
              <span className="text-slate-400">肚子里的水位表示</span>
              <div className="flex items-center rounded-md bg-white/[0.04] border border-white/[0.08] p-0.5 text-[10px]">
                {(
                  [
                    { id: "disk", label: "💾 磁盘" },
                    { id: "memory", label: "🧠 内存" },
                    { id: "solid", label: "⬛ 实心" },
                  ] as { id: MenuBarFillMetric; label: string }[]
                ).map((opt) => (
                  <button
                    key={opt.id}
                    onClick={() =>
                      updateConfig(
                        { ...cfg, fill_metric: opt.id },
                        `萌宠水位已切换为：${opt.label}`
                      )
                    }
                    className={`px-2 py-0.5 rounded cursor-pointer ${
                      cfg.fill_metric === opt.id
                        ? "bg-cyan-500/25 text-cyan-200 font-semibold"
                        : "text-slate-400 hover:text-slate-200"
                    }`}
                  >
                    {opt.label}
                  </button>
                ))}
              </div>
            </div>
          )}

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

          {/* Optional Extra Numeric Text (Hidden by default!) */}
          <div className="space-y-1.5 pt-2 border-t border-white/[0.07]">
            <div className="text-[10px] text-slate-500 font-medium">
              额外数字显示（默认隐藏以节省状态栏空间）
            </div>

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

          {/* Native Ice Bar Floating Menu Bar Organizer */}
          <div className="space-y-2 pt-2 border-t border-white/[0.08]">
            <div className="flex items-center justify-between">
              <span className="text-[11px] font-semibold text-white flex items-center gap-1.5">
                {cfg.organizer_collapsed ? (
                  <PanelRightOpen className="w-3.5 h-3.5 text-cyan-400" />
                ) : (
                  <PanelRightClose className="w-3.5 h-3.5 text-cyan-400" />
                )}
                Ice Bar 下拉悬浮收纳栏
                {cfg.organizer_enabled && iceStatus.hidden_count > 0 && (
                  <span className="text-[10px] font-mono px-1.5 py-0.2 rounded bg-cyan-500/20 text-cyan-200">
                    {iceStatus.hidden_count} 个
                  </span>
                )}
              </span>
              <button
                onClick={() =>
                  updateConfig(
                    {
                      ...cfg,
                      organizer_enabled: !cfg.organizer_enabled,
                      organizer_collapsed: !cfg.organizer_enabled,
                    },
                    !cfg.organizer_enabled ? "已开启 Ice Bar 状态栏收纳" : "已关闭状态栏收纳"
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
                    onClick={() => invoke("toggle_ice_bar_cmd").catch(() => {})}
                    className="flex-1 py-1.5 px-2.5 rounded-lg text-xs font-medium bg-cyan-500/20 hover:bg-cyan-500/30 border border-cyan-500/40 text-cyan-200 transition cursor-pointer"
                  >
                    🧊 弹出悬浮图标栏
                  </button>
                  <button
                    onClick={async () => {
                      try {
                        const updated = await invoke<MenuBarConfig>("toggle_menubar_organizer_cmd");
                        setCfg(updated);
                      } catch (err) {
                        onToast(String(err));
                      }
                    }}
                    className="py-1.5 px-2.5 rounded-lg text-xs font-medium bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.1] text-slate-200 transition cursor-pointer"
                    title="临时在顶部展开/收起，方便按住 ⌘ 拖拽排序"
                  >
                    {cfg.organizer_collapsed ? "顶部展开" : "立即收起"}
                  </button>
                </div>

                {/* Accessibility permission status for native menu popovers */}
                <div className="flex items-center justify-between text-[10px] px-2.5 py-1.5 rounded-lg bg-white/[0.03] border border-white/[0.07]">
                  <span className="text-slate-300">
                    {iceStatus.accessibility_trusted
                      ? "✅ 辅助功能已授权 · 点击图标直弹原版菜单"
                      : "🔒 未开辅助功能（点图标默认切换应用）"}
                  </span>
                  {!iceStatus.accessibility_trusted && (
                    <button
                      onClick={async () => {
                        const ok = await invoke<boolean>("request_accessibility_cmd").catch(() => false);
                        setIceStatus((s) => ({ ...s, accessibility_trusted: ok }));
                        onToast("请在弹出的系统「辅助功能」设置中勾选 MacPulse");
                      }}
                      className="text-cyan-300 hover:underline shrink-0 ml-2 cursor-pointer font-medium"
                    >
                      一键授权
                    </button>
                  )}
                </div>

                {/* Dedicated 1-click toggle button behavior */}
                <div className="flex items-center justify-between text-[11px]">
                  <span className="text-slate-400">左键点独立按钮 ‹</span>
                  <div className="flex items-center rounded-md bg-white/[0.04] border border-white/[0.08] p-0.5 text-[10px]">
                    {(
                      [
                        { id: "ice_bar", label: "🧊 悬浮栏（免刘海）" },
                        { id: "expand_top", label: "📂 顶部直展" },
                      ] as { id: MenuBarLeftClickMode; label: string }[]
                    ).map((opt) => (
                      <button
                        key={opt.id}
                        onClick={() =>
                          updateConfig(
                            { ...cfg, left_click_mode: opt.id },
                            opt.id === "expand_top"
                              ? "已设为：左键独立按钮 ‹ 直接一键展开/收起顶部图标"
                              : "已设为：左键独立按钮 ‹ 弹出下方毛玻璃悬浮栏 (Ice Bar)"
                          )
                        }
                        className={`px-2 py-0.5 rounded cursor-pointer ${
                          cfg.left_click_mode === opt.id
                            ? "bg-cyan-500/25 text-cyan-200 font-semibold"
                            : "text-slate-400 hover:text-slate-200"
                        }`}
                      >
                        {opt.label}
                      </button>
                    ))}
                  </div>
                </div>

                {/* Native 16:10 120Hz Skip Notch Mode (Say No to Notch) */}
                {notchStatus.supported && (
                  <button
                    onClick={async () => {
                      try {
                        const next = await invoke<NotchDisplayStatus>("set_notch_hidden_cmd", {
                          hide: !notchStatus.notch_hidden,
                        });
                        setNotchStatus(next);
                        onToast(
                          next.notch_hidden
                            ? `已跳过刘海屏（${next.current_resolution}），顶部菜单栏全宽无遮挡`
                            : `已恢复原厂刘海屏（${next.current_resolution}）`
                        );
                      } catch (err) {
                        onToast(String(err));
                      }
                    }}
                    className={`w-full flex items-center justify-between px-2.5 py-1.5 rounded-lg border text-[11px] transition cursor-pointer ${
                      notchStatus.notch_hidden
                        ? "bg-indigo-500/20 border-indigo-400/45 text-indigo-100"
                        : "bg-white/[0.03] hover:bg-white/[0.07] border-white/[0.08] text-slate-200"
                    }`}
                  >
                    <span className="truncate">
                      🖥️ 跳过刘海屏（16:10 无遮挡）
                    </span>
                    <span
                      className={`text-[10px] font-mono px-1.5 py-0.5 rounded shrink-0 ml-2 ${
                        notchStatus.notch_hidden
                          ? "bg-indigo-400/30 text-indigo-100"
                          : "bg-white/[0.06] text-slate-400"
                      }`}
                    >
                      {notchStatus.notch_hidden ? "已跳过" : "关闭"}
                    </span>
                  </button>
                )}

                <div className="flex items-center justify-between text-[11px]">
                  <span className="text-slate-400">顶部展开后自动收起</span>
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

                <div className="text-[10px] text-slate-400 bg-white/[0.03] border border-white/[0.06] rounded-lg px-2.5 py-1.5 leading-relaxed space-y-1.5">
                  <div>
                    <strong>刘海屏完美兼容</strong>：<strong>‹</strong> 独立按钮默认左键 <strong>1 下直接弹出下方毛玻璃悬浮栏</strong>（完全无视刘海，显示全部隐藏图标）；右键展开顶部栏。开启上方<strong>「跳过刘海屏」</strong>后顶部栏全宽 1512px 无遮挡！
                  </div>
                  <div className="flex flex-wrap items-center justify-between gap-1 pt-0.5">
                    <button
                      onClick={() => invoke("open_menubar_settings_cmd").catch(() => {})}
                      className="text-cyan-300 hover:underline cursor-pointer"
                    >
                      打开系统菜单栏设置 →
                    </button>
                    <button
                      onClick={() => invoke("reset_menubar_positions_cmd").catch(() => {})}
                      className="text-amber-300 hover:underline cursor-pointer"
                    >
                      召回被刘海遮挡的图标
                    </button>
                  </div>
                </div>
              </>
            )}
          </div>
        </div>
      )}
    </div>
  );
};
