import React, { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  AlertTriangle,
  Camera,
  ClipboardX,
  Coffee,
  Eye,
  EyeOff,
  FolderOpen,
  Globe,
  Laptop,
  Loader2,
  MonitorOff,
  Sparkles,
  Zap,
} from "lucide-react";
import { SleepGuardStatus, SystemSnapshot, ToolboxState } from "../types";

interface ToolboxTabProps {
  systemSnap: SystemSnapshot | null;
  sleepGuard: SleepGuardStatus | null;
  onToggleSleepGuard: (durationSecs: number | null) => void;
  onRevealPath: (path: string) => void;
  onToast: (msg: string) => void;
  onLidStateChange?: (active: boolean) => void;
}

export const ToolboxTab: React.FC<ToolboxTabProps> = ({
  systemSnap,
  sleepGuard,
  onToggleSleepGuard,
  onRevealPath,
  onToast,
  onLidStateChange,
}) => {
  const [state, setState] = useState<ToolboxState | null>(null);
  const [busyKey, setBusyKey] = useState<string | null>(null);

  const loadState = useCallback(async () => {
    try {
      const s = await invoke<ToolboxState>("get_toolbox_state_cmd");
      setState(s);
      onLidStateChange?.(s.lid_sleep_disabled);
    } catch (err) {
      onToast(`读取系统开关失败: ${String(err)}`);
    }
  }, [onToast, onLidStateChange]);

  useEffect(() => {
    loadState();
  }, [loadState]);

  const handleToggleLid = async () => {
    if (!state) return;
    const next = !state.lid_sleep_disabled;
    setBusyKey("lid");
    try {
      const actual = await invoke<boolean>("set_lid_sleep_disabled_cmd", {
        disableSleep: next,
      });
      setState((prev) => (prev ? { ...prev, lid_sleep_disabled: actual } : prev));
      onLidStateChange?.(actual);
      onToast(
        actual
          ? "⚡ 已开启合盖不休眠（SleepDisabled = 1），装包前记得关闭！"
          : "已恢复 macOS 正常合盖休眠"
      );
    } catch (err) {
      onToast(String(err));
    } finally {
      setBusyKey(null);
    }
  };

  const handleSleepDisplay = async () => {
    setBusyKey("display");
    try {
      await invoke("sleep_display_now_cmd");
    } catch (err) {
      onToast(`息屏失败: ${String(err)}`);
    } finally {
      setBusyKey(null);
    }
  };

  const handleToggleHiddenFiles = async () => {
    if (!state) return;
    const next = !state.show_hidden_files;
    setBusyKey("hidden");
    try {
      const actual = await invoke<boolean>("set_show_hidden_files_cmd", { show: next });
      setState((prev) => (prev ? { ...prev, show_hidden_files: actual } : prev));
      onToast(actual ? "Finder 已显示隐藏文件 (dotfiles)" : "Finder 已隐藏 dotfiles");
    } catch (err) {
      onToast(String(err));
    } finally {
      setBusyKey(null);
    }
  };

  const handleToggleDesktopIcons = async () => {
    if (!state) return;
    const next = !state.show_desktop_icons;
    setBusyKey("desktop");
    try {
      const actual = await invoke<boolean>("set_show_desktop_icons_cmd", { show: next });
      setState((prev) => (prev ? { ...prev, show_desktop_icons: actual } : prev));
      onToast(actual ? "已恢复显示桌面图标" : "已隐藏桌面图标（演示/录屏模式）");
    } catch (err) {
      onToast(String(err));
    } finally {
      setBusyKey(null);
    }
  };

  const handleScreenshotFormat = async (format: string) => {
    setBusyKey("shot_fmt");
    try {
      const actual = await invoke<string>("set_screenshot_format_cmd", { format });
      setState((prev) => (prev ? { ...prev, screenshot_format: actual } : prev));
      onToast(`截图格式已切换为 ${actual.toUpperCase()}`);
    } catch (err) {
      onToast(String(err));
    } finally {
      setBusyKey(null);
    }
  };

  const handleScreenshotShadow = async () => {
    if (!state) return;
    const next = !state.screenshot_no_shadow;
    setBusyKey("shot_shadow");
    try {
      const actual = await invoke<boolean>("set_screenshot_no_shadow_cmd", {
        disableShadow: next,
      });
      setState((prev) => (prev ? { ...prev, screenshot_no_shadow: actual } : prev));
      onToast(actual ? "已去除窗口截图阴影" : "已恢复窗口截图阴影");
    } catch (err) {
      onToast(String(err));
    } finally {
      setBusyKey(null);
    }
  };

  const handleClearClipboard = async () => {
    setBusyKey("clip");
    try {
      await invoke("clear_clipboard_cmd");
      onToast("系统剪贴板已清空");
    } catch (err) {
      onToast(String(err));
    } finally {
      setBusyKey(null);
    }
  };

  const handleFlushDns = async () => {
    setBusyKey("dns");
    try {
      await invoke("flush_dns_cache_cmd");
      onToast("已刷新 macOS DNS 缓存");
    } catch (err) {
      onToast(String(err));
    } finally {
      setBusyKey(null);
    }
  };

  const lidActive = state?.lid_sleep_disabled ?? false;

  return (
    <div className="space-y-4 pb-4">
      {/* HERO FEATURE: Closed-Lid Awake (合盖不休眠) */}
      <div
        className={`rounded-2xl border p-5 transition ${
          lidActive
            ? "border-amber-500/45 bg-amber-500/[0.08]"
            : "border-white/[0.08] bg-white/[0.025]"
        }`}
      >
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex items-start gap-3.5 max-w-2xl">
            <div
              className={`p-2.5 rounded-xl border shrink-0 ${
                lidActive
                  ? "bg-amber-500/20 border-amber-500/40 text-amber-300"
                  : "bg-cyan-500/15 border-cyan-500/30 text-cyan-300"
              }`}
            >
              <Laptop className="w-5 h-5" />
            </div>
            <div>
              <div className="flex flex-wrap items-center gap-2">
                <h2 className="text-base font-semibold text-white">
                  合盖不休眠模式（Closed-Lid Awake）
                </h2>
                <span
                  className={`text-[10px] font-mono px-2 py-0.5 rounded-full border ${
                    lidActive
                      ? "bg-amber-500/20 text-amber-200 border-amber-500/40"
                      : "bg-white/[0.06] text-slate-400 border-white/[0.1]"
                  }`}
                >
                  {lidActive ? "⚡ 已开启 · 合盖继续运行" : "已关闭 · 正常休眠"}
                </span>
              </div>
              <p className="text-xs text-slate-400 mt-1.5 leading-relaxed">
                通过 macOS 原生电源管理 <code className="text-slate-300">pmset -a disablesleep</code>{" "}
                实现合上笔记本盖子依然保持联网、SSH、下载或跑代码不中断（无需外接显示器）。开启/关闭时会弹出系统管理员密码或 Touch ID 授权框。
              </p>

              {/* Safety notice */}
              <div className="mt-2.5 flex flex-wrap items-center gap-3 text-[11px]">
                <span
                  className={`inline-flex items-center gap-1.5 ${
                    lidActive ? "text-amber-200" : "text-slate-500"
                  }`}
                >
                  <AlertTriangle className="w-3.5 h-3.5 text-amber-400 shrink-0" />
                  注意：此设置重启后依然生效，将 Mac 放进背包前请务必关闭以防积热耗电！
                </span>
                {systemSnap?.battery.present && systemSnap.battery.percent !== null && (
                  <span className="font-mono text-slate-400 px-2 py-0.5 rounded bg-white/[0.05]">
                    电量 {systemSnap.battery.percent}% ·{" "}
                    {systemSnap.battery.plugged_in ? "已接电源" : "电池供电"}
                  </span>
                )}
              </div>
            </div>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <button
              onClick={handleSleepDisplay}
              disabled={busyKey === "display"}
              title="立刻熄灭屏幕，但保持系统与后台任务运行"
              className="flex items-center gap-1.5 px-3 py-2 rounded-xl text-xs bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.09] text-slate-200 transition cursor-pointer"
            >
              <MonitorOff className="w-3.5 h-3.5" />
              仅息屏
            </button>
            <button
              onClick={handleToggleLid}
              disabled={busyKey === "lid" || !state}
              className={`flex items-center gap-1.5 px-4 py-2 rounded-xl text-xs font-semibold border transition cursor-pointer disabled:opacity-50 ${
                lidActive
                  ? "bg-amber-500 text-slate-950 border-amber-400 hover:bg-amber-400"
                  : "bg-cyan-500/20 hover:bg-cyan-500/30 text-cyan-200 border-cyan-500/40"
              }`}
            >
              {busyKey === "lid" ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <Zap className="w-3.5 h-3.5" />
              )}
              {lidActive ? "关闭并恢复正常休眠" : "开启合盖不休眠"}
            </button>
          </div>
        </div>
      </div>

      {/* 2x2 Utility Cards Grid */}
      <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
        {/* 1) Sleep Guard (No admin required, open-lid awake) */}
        <div className="rounded-xl border border-white/[0.07] bg-white/[0.025] p-4 flex flex-col justify-between gap-3">
          <div className="flex items-start justify-between gap-2">
            <div className="flex items-start gap-2.5">
              <div
                className={`p-2 rounded-lg ${
                  sleepGuard?.active
                    ? "bg-amber-500/20 text-amber-300"
                    : "bg-white/[0.06] text-slate-400"
                }`}
              >
                <Coffee className="w-4 h-4" />
              </div>
              <div>
                <div className="text-sm font-medium text-white">屏幕常亮防休眠（免密码）</div>
                <div className="text-[11px] text-slate-500 mt-0.5">
                  开盖状态下阻止息屏与系统休眠（caffeinate），退出 App 自动恢复
                </div>
              </div>
            </div>
            <button
              onClick={() => onToggleSleepGuard(null)}
              className={`px-3 py-1 rounded-lg text-xs font-medium border transition cursor-pointer shrink-0 ${
                sleepGuard?.active
                  ? "bg-amber-500/20 text-amber-200 border-amber-500/40"
                  : "bg-white/[0.06] text-slate-200 border-white/[0.08] hover:bg-white/[0.12]"
              }`}
            >
              {sleepGuard?.active ? "停止" : "开启"}
            </button>
          </div>
          <div className="flex items-center gap-1.5">
            {[
              { label: "30 分钟", secs: 1800 },
              { label: "1 小时", secs: 3600 },
              { label: "2 小时", secs: 7200 },
              { label: "4 小时", secs: 14400 },
            ].map((p) => (
              <button
                key={p.label}
                onClick={() => onToggleSleepGuard(p.secs)}
                className="flex-1 py-1.5 rounded-lg text-[11px] font-mono bg-white/[0.04] hover:bg-white/[0.1] border border-white/[0.06] text-slate-300 transition cursor-pointer"
              >
                {p.label}
              </button>
            ))}
          </div>
        </div>

        {/* 2) Finder & Desktop Hygiene */}
        <div className="rounded-xl border border-white/[0.07] bg-white/[0.025] p-4 space-y-3">
          <div className="flex items-center gap-2 text-sm font-medium text-white">
            <Sparkles className="w-4 h-4 text-cyan-400" />
            Finder 与桌面快捷开关
          </div>

          <div className="flex items-center justify-between py-1 border-b border-white/[0.05]">
            <div>
              <div className="text-xs font-medium text-slate-200">显示隐藏文件 (.env / .git)</div>
              <div className="text-[10px] text-slate-500">开发者查看隐藏配置必备</div>
            </div>
            <button
              onClick={handleToggleHiddenFiles}
              disabled={!state || busyKey === "hidden"}
              className={`flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs border transition cursor-pointer ${
                state?.show_hidden_files
                  ? "bg-cyan-500/20 text-cyan-200 border-cyan-500/40"
                  : "bg-white/[0.05] text-slate-400 border-white/[0.08] hover:text-slate-200"
              }`}
            >
              {state?.show_hidden_files ? (
                <Eye className="w-3.5 h-3.5" />
              ) : (
                <EyeOff className="w-3.5 h-3.5" />
              )}
              {state?.show_hidden_files ? "已显示" : "已隐藏"}
            </button>
          </div>

          <div className="flex items-center justify-between py-1">
            <div>
              <div className="text-xs font-medium text-slate-200">演示模式（隐藏桌面图标）</div>
              <div className="text-[10px] text-slate-500">开会投屏/录屏一键让桌面变干净</div>
            </div>
            <button
              onClick={handleToggleDesktopIcons}
              disabled={!state || busyKey === "desktop"}
              className={`flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs border transition cursor-pointer ${
                state && !state.show_desktop_icons
                  ? "bg-emerald-500/20 text-emerald-200 border-emerald-500/40"
                  : "bg-white/[0.05] text-slate-400 border-white/[0.08] hover:text-slate-200"
              }`}
            >
              {state && !state.show_desktop_icons ? "演示中（已隐藏）" : "正常显示"}
            </button>
          </div>
        </div>

        {/* 3) Screenshot Settings */}
        <div className="rounded-xl border border-white/[0.07] bg-white/[0.025] p-4 space-y-3">
          <div className="flex items-center gap-2 text-sm font-medium text-white">
            <Camera className="w-4 h-4 text-violet-400" />
            系统截图增强设置
          </div>

          <div className="flex items-center justify-between">
            <div>
              <div className="text-xs font-medium text-slate-200">默认截图保存格式</div>
              <div className="text-[10px] text-slate-500">选 JPG/WEBP 可大幅减小截图体积</div>
            </div>
            <div className="flex items-center rounded-lg bg-white/[0.04] border border-white/[0.08] p-0.5 text-[11px]">
              {["png", "jpg", "webp"].map((fmt) => (
                <button
                  key={fmt}
                  onClick={() => handleScreenshotFormat(fmt)}
                  disabled={!state || busyKey === "shot_fmt"}
                  className={`px-2.5 py-1 rounded-md font-mono uppercase transition cursor-pointer ${
                    state?.screenshot_format === fmt
                      ? "bg-cyan-500/20 text-cyan-200 font-semibold"
                      : "text-slate-400 hover:text-slate-200"
                  }`}
                >
                  {fmt}
                </button>
              ))}
            </div>
          </div>

          <div className="flex items-center justify-between pt-1 border-t border-white/[0.05]">
            <div>
              <div className="text-xs font-medium text-slate-200">去掉窗口截图外圈阴影</div>
              <div className="text-[10px] text-slate-500">写文档/发博客截图更干净利落</div>
            </div>
            <button
              onClick={handleScreenshotShadow}
              disabled={!state || busyKey === "shot_shadow"}
              className={`px-2.5 py-1 rounded-lg text-xs border transition cursor-pointer ${
                state?.screenshot_no_shadow
                  ? "bg-cyan-500/20 text-cyan-200 border-cyan-500/40"
                  : "bg-white/[0.05] text-slate-400 border-white/[0.08]"
              }`}
            >
              {state?.screenshot_no_shadow ? "已去阴影" : "保留阴影"}
            </button>
          </div>
        </div>

        {/* 4) Quick Maintenance & Shortcuts */}
        <div className="rounded-xl border border-white/[0.07] bg-white/[0.025] p-4 space-y-3">
          <div className="flex items-center gap-2 text-sm font-medium text-white">
            <Globe className="w-4 h-4 text-emerald-400" />
            常用运维与直达目录
          </div>

          <div className="grid grid-cols-2 gap-2">
            <button
              onClick={handleFlushDns}
              disabled={busyKey === "dns"}
              className="flex items-center justify-center gap-1.5 py-2 px-3 rounded-lg text-xs bg-white/[0.04] hover:bg-white/[0.1] border border-white/[0.07] text-slate-200 transition cursor-pointer"
            >
              {busyKey === "dns" ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <Globe className="w-3.5 h-3.5 text-emerald-400" />
              )}
              刷新 DNS 缓存
            </button>
            <button
              onClick={handleClearClipboard}
              disabled={busyKey === "clip"}
              className="flex items-center justify-center gap-1.5 py-2 px-3 rounded-lg text-xs bg-white/[0.04] hover:bg-white/[0.1] border border-white/[0.07] text-slate-200 transition cursor-pointer"
            >
              <ClipboardX className="w-3.5 h-3.5 text-amber-400" />
              一键清空剪贴板
            </button>
          </div>

          <div className="pt-1 border-t border-white/[0.05]">
            <div className="text-[10px] text-slate-500 mb-1.5">Finder 快捷直达</div>
            <div className="flex flex-wrap gap-1.5">
              {[
                { label: "~/.ssh", path: "~/.ssh" },
                { label: "~/Library/Caches", path: "~/Library/Caches" },
                { label: "/etc/hosts", path: "/etc/hosts" },
                { label: "~/Downloads", path: "~/Downloads" },
              ].map((s) => (
                <button
                  key={s.path}
                  onClick={() => onRevealPath(s.path)}
                  className="inline-flex items-center gap-1 px-2 py-1 rounded-md text-[11px] font-mono bg-white/[0.04] hover:bg-white/[0.1] border border-white/[0.06] text-slate-300 transition cursor-pointer"
                >
                  <FolderOpen className="w-3 h-3 text-cyan-400" />
                  {s.label}
                </button>
              ))}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
};
