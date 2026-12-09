import React, { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  AlertTriangle,
  Bot,
  Camera,
  ClipboardX,
  Coffee,
  Copy,
  Eye,
  EyeOff,
  FolderOpen,
  Globe,
  Laptop,
  Loader2,
  MonitorOff,
  Moon,
  RefreshCw,
  Snowflake,
  Sparkles,
  XCircle,
  Zap,
} from "lucide-react";
import { SleepAuditReport, SleepGuardStatus, SystemSnapshot, ToolboxState } from "../types";

interface ToolboxTabProps {
  systemSnap: SystemSnapshot | null;
  sleepGuard: SleepGuardStatus | null;
  onToggleSleepGuard: (durationSecs: number | null) => void;
  onRevealPath: (path: string) => void;
  onToast: (msg: string) => void;
  onLidStateChange?: (active: boolean) => void;
  onFreezePid?: (pid: number, name: string, freeze: boolean) => void;
  onKillPid?: (pid: number, name: string, force: boolean) => void;
  onCopyText?: (text: string, label: string) => void;
}

const MCP_CONFIG_SNIPPET = `{
  "mcpServers": {
    "macpulse": {
      "command": "macpulse",
      "args": ["mcp"]
    }
  }
}`;

export const ToolboxTab: React.FC<ToolboxTabProps> = ({
  systemSnap,
  sleepGuard,
  onToggleSleepGuard,
  onRevealPath,
  onToast,
  onLidStateChange,
  onFreezePid,
  onKillPid,
  onCopyText,
}) => {
  const [state, setState] = useState<ToolboxState | null>(null);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [sleepAudit, setSleepAudit] = useState<SleepAuditReport | null>(null);
  const [auditLoading, setAuditLoading] = useState(false);

  const loadSleepAudit = useCallback(async () => {
    setAuditLoading(true);
    try {
      const rep = await invoke<SleepAuditReport>("audit_sleep_cmd", { maxEvents: 40 });
      setSleepAudit(rep);
    } catch (err) {
      onToast(`睡眠侦探读取失败: ${String(err)}`);
    } finally {
      setAuditLoading(false);
    }
  }, [onToast]);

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
    loadSleepAudit();
  }, [loadState, loadSleepAudit]);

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

      {/* Sleep Blocker & Overnight Wake Detective */}
      <div className="rounded-2xl border border-indigo-500/25 bg-indigo-500/[0.05] p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2.5">
            <div className="p-2 rounded-lg bg-indigo-500/20 text-indigo-300 border border-indigo-500/35">
              <Moon className="w-4 h-4" />
            </div>
            <div>
              <div className="flex flex-wrap items-center gap-2">
                <h3 className="text-sm font-semibold text-white">
                  睡眠阻断 & 夜间偷电真凶侦探
                </h3>
                {sleepAudit && (
                  <>
                    <span
                      className={`text-[10px] font-mono px-2 py-0.5 rounded-full border ${
                        sleepAudit.active_sleep_blocker_count > 0
                          ? "bg-amber-500/20 text-amber-200 border-amber-500/35"
                          : "bg-emerald-500/15 text-emerald-300 border-emerald-500/30"
                      }`}
                    >
                      {sleepAudit.active_sleep_blocker_count > 0
                        ? `⚠️ ${sleepAudit.active_sleep_blocker_count} 个应用正在阻止休眠`
                        : "✓ 当前无应用阻止休眠"}
                    </span>
                    {sleepAudit.last_cycle_dark_wakes !== null && (
                      <span className="text-[10px] font-mono px-2 py-0.5 rounded-full bg-violet-500/20 text-violet-200 border border-violet-500/35">
                        上次休眠周期 DarkWake {sleepAudit.last_cycle_dark_wakes} 次
                      </span>
                    )}
                  </>
                )}
              </div>
              <p className="text-[11px] text-slate-400 mt-0.5">
                实时解析 <code className="text-slate-300">pmset -g assertions / log</code>，直接点名阻止合盖休眠的进程与夜间反复唤醒元凶
              </p>
            </div>
          </div>

          <button
            onClick={loadSleepAudit}
            disabled={auditLoading}
            className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs bg-white/[0.06] hover:bg-white/[0.12] border border-white/[0.1] text-slate-200 transition cursor-pointer disabled:opacity-50"
          >
            {auditLoading ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <RefreshCw className="w-3.5 h-3.5" />
            )}
            刷新诊断
          </button>
        </div>

        {sleepAudit && (
          <div className="grid grid-cols-1 lg:grid-cols-2 gap-3">
            {/* Active Blockers */}
            <div className="rounded-xl border border-white/[0.07] bg-black/20 p-3 space-y-2">
              <div className="text-[11px] font-medium text-slate-300">
                当前活跃的防休眠断言（{sleepAudit.blockers.length}）
              </div>
              {sleepAudit.blockers.length === 0 ? (
                <div className="text-xs text-emerald-300/80 py-4 text-center">
                  一切正常，没有进程阻止系统休眠
                </div>
              ) : (
                <div className="space-y-1.5 max-h-44 overflow-y-auto">
                  {sleepAudit.blockers.map((b, i) => (
                    <div
                      key={`${b.pid}-${b.assertion_type}-${i}`}
                      className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg bg-white/[0.03] border border-white/[0.05] text-[11px]"
                    >
                      <div className="min-w-0">
                        <div className="flex items-center gap-1.5">
                          <span
                            className={`text-[9px] font-mono px-1.5 py-0.5 rounded uppercase ${
                              b.is_system
                                ? "bg-slate-500/20 text-slate-400"
                                : "bg-amber-500/20 text-amber-200 font-semibold"
                            }`}
                          >
                            {b.is_system ? "SYS" : "APP"}
                          </span>
                          <span className="font-medium text-slate-100 truncate">
                            {b.process_name}
                          </span>
                          <span className="font-mono text-[10px] text-slate-500">#{b.pid}</span>
                          <span className="font-mono text-[10px] text-cyan-300">
                            持续 {b.duration_text}
                          </span>
                        </div>
                        <div className="text-[10px] text-slate-500 truncate mt-0.5">
                          {b.assertion_type}
                          {b.reason ? ` · ${b.reason}` : ""}
                        </div>
                      </div>

                      {!b.is_system && (
                        <div className="flex items-center gap-1 shrink-0">
                          {onFreezePid && (
                            <button
                              title={`冻结 ${b.process_name} (SIGSTOP)`}
                              onClick={() => {
                                onFreezePid(b.pid, b.process_name, true);
                                setTimeout(loadSleepAudit, 450);
                              }}
                              className="p-1 rounded hover:bg-sky-500/20 text-slate-400 hover:text-sky-300 cursor-pointer"
                            >
                              <Snowflake className="w-3.5 h-3.5" />
                            </button>
                          )}
                          {onKillPid && (
                            <button
                              title={`结束 ${b.process_name} (SIGTERM)`}
                              onClick={() => {
                                onKillPid(b.pid, b.process_name, false);
                                setTimeout(loadSleepAudit, 450);
                              }}
                              className="p-1 rounded hover:bg-rose-500/20 text-slate-400 hover:text-rose-300 cursor-pointer"
                            >
                              <XCircle className="w-3.5 h-3.5" />
                            </button>
                          )}
                        </div>
                      )}
                    </div>
                  ))}
                </div>
              )}
            </div>

            {/* Wake History & Top Culprits */}
            <div className="rounded-xl border border-white/[0.07] bg-black/20 p-3 space-y-2">
              <div className="flex items-center justify-between text-[11px] font-medium text-slate-300">
                <span>近期休眠 / DarkWake 唤醒时间线</span>
                <span className="font-mono text-[10px] text-slate-500">
                  DarkWake {sleepAudit.dark_wake_count} · 正常唤醒 {sleepAudit.full_wake_count}
                </span>
              </div>

              {sleepAudit.top_culprits.length > 0 && (
                <div className="flex flex-wrap gap-1.5">
                  {sleepAudit.top_culprits.slice(0, 4).map((c) => (
                    <span
                      key={c.label}
                      className="text-[10px] px-2 py-0.5 rounded-full bg-indigo-500/15 text-indigo-200 border border-indigo-500/30"
                    >
                      {c.label} ×{c.count}
                    </span>
                  ))}
                </div>
              )}

              <div className="space-y-1 max-h-36 overflow-y-auto">
                {sleepAudit.recent_events.slice(0, 12).map((ev, idx) => (
                  <div
                    key={`${ev.timestamp}-${idx}`}
                    className="flex items-center justify-between gap-2 text-[10px] px-2 py-1 rounded bg-white/[0.025]"
                  >
                    <div className="flex items-center gap-2 min-w-0">
                      <span className="font-mono text-slate-500 shrink-0">
                        {ev.timestamp.slice(5)}
                      </span>
                      <span
                        className={`font-mono px-1 rounded shrink-0 ${
                          ev.kind === "dark_wake"
                            ? "bg-violet-500/20 text-violet-300"
                            : ev.kind === "wake"
                              ? "bg-emerald-500/20 text-emerald-300"
                              : "bg-cyan-500/15 text-cyan-300"
                        }`}
                      >
                        {ev.kind === "dark_wake"
                          ? "DARKWAKE"
                          : ev.kind === "wake"
                            ? "WAKE"
                            : "SLEEP"}
                      </span>
                      <span className="text-slate-300 truncate">{ev.reason_label}</span>
                    </div>
                    {ev.charge_percent !== null && (
                      <span className="font-mono text-slate-400 shrink-0">
                        {ev.charge_percent}% {ev.power_source}
                      </span>
                    )}
                  </div>
                ))}
              </div>
            </div>
          </div>
        )}
      </div>

      {/* Built-in AI Agent MCP Server Integration */}
      <div className="rounded-2xl border border-emerald-500/25 bg-emerald-500/[0.05] p-4 flex flex-col md:flex-row items-start justify-between gap-4">
        <div className="space-y-1.5 flex-1">
          <div className="flex items-center gap-2">
            <Bot className="w-4 h-4 text-emerald-400" />
            <h3 className="text-sm font-semibold text-white">
              内置 AI Agent MCP Server（<code className="text-emerald-300">macpulse mcp</code>）
            </h3>
            <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-emerald-500/20 text-emerald-200 border border-emerald-500/35">
              10 Tools · Stdio JSON-RPC
            </span>
          </div>
          <p className="text-[11px] text-slate-400 leading-relaxed">
            将以下配置粘贴到 Claude Desktop / Cursor / Windsurf / Antigravity 的 MCP 配置中，即可让 AI 直接帮你排查系统卡顿、杀冲突端口、冻结失控进程、透视「系统数据」和扫描僵尸构建。
          </p>
        </div>

        <div className="w-full md:w-80 shrink-0 space-y-1.5">
          <pre className="text-[10px] font-mono text-emerald-200 bg-black/35 border border-white/[0.08] rounded-xl p-2.5 overflow-x-auto leading-relaxed">
            {MCP_CONFIG_SNIPPET}
          </pre>
          <button
            onClick={() =>
              onCopyText
                ? onCopyText(MCP_CONFIG_SNIPPET, "MCP Server JSON 配置")
                : navigator.clipboard.writeText(MCP_CONFIG_SNIPPET)
            }
            className="w-full flex items-center justify-center gap-1.5 py-1.5 rounded-lg text-xs bg-emerald-500/20 hover:bg-emerald-500/30 border border-emerald-500/35 text-emerald-200 font-medium transition cursor-pointer"
          >
            <Copy className="w-3.5 h-3.5" />
            一键复制 MCP 配置
          </button>
        </div>
      </div>
    </div>
  );
};
