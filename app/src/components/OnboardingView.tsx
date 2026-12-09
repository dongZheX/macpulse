import React, { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Activity,
  ArrowRight,
  CheckCircle2,
  ExternalLink,
  FolderOpen,
  HardDrive,
  RotateCw,
  ShieldCheck,
  Terminal,
} from "lucide-react";

interface OnboardingViewProps {
  hasFda: boolean;
  onRefreshFda: () => Promise<boolean>;
  onContinue: () => void;
  onSkip: () => void;
  onToast: (msg: string) => void;
}

export const OnboardingView: React.FC<OnboardingViewProps> = ({
  hasFda,
  onRefreshFda,
  onContinue,
  onSkip,
  onToast,
}) => {
  const [bundlePath, setBundlePath] = useState("/Applications/MacPulse.app");
  const [openedSettings, setOpenedSettings] = useState(false);

  useEffect(() => {
    invoke<string>("get_self_bundle_path")
      .then((p) => setBundlePath(p))
      .catch(() => {});
  }, []);

  // Poll FDA status every 1.5s while on the onboarding page so granting turns green immediately
  useEffect(() => {
    if (hasFda) return;
    const id = setInterval(() => {
      onRefreshFda();
    }, 1500);
    return () => clearInterval(id);
  }, [hasFda, onRefreshFda]);

  const handleOpenSettings = async () => {
    try {
      await invoke("open_full_disk_access_settings");
      setOpenedSettings(true);
    } catch (err) {
      onToast(`无法打开系统设置: ${String(err)}`);
    }
  };

  const handleRevealSelf = async () => {
    try {
      await invoke("reveal_in_finder", { path: bundlePath });
      onToast("已定位 MacPulse.app，可直接拖入系统设置的「完全磁盘访问」列表中");
    } catch (err) {
      onToast(`无法定位应用: ${String(err)}`);
    }
  };

  const handleRestart = async () => {
    try {
      await invoke("restart_app_cmd");
    } catch (err) {
      onToast(`重启失败: ${String(err)}`);
    }
  };

  return (
    <div className="mp-shell h-screen w-screen text-slate-100 flex flex-col overflow-hidden">
      {/* Draggable macOS Overlay Titlebar */}
      <div
        data-tauri-drag-region
        className="drag-region h-11 shrink-0 flex items-center justify-end px-4"
      >
        <span className="pointer-events-none text-[10px] font-mono text-slate-500">
          MacPulse Setup
        </span>
      </div>

      <div className="flex-1 overflow-y-auto flex items-center justify-center px-6 pb-8">
        <div className="w-full max-w-xl space-y-6">
          {/* Hero */}
          <div className="text-center space-y-2.5">
            <div className="mx-auto w-14 h-14 rounded-2xl bg-gradient-to-br from-cyan-400/20 via-indigo-500/20 to-violet-500/20 border border-cyan-400/35 flex items-center justify-center shadow-[0_0_40px_rgba(34,211,238,0.15)]">
              <Activity className="w-7 h-7 text-cyan-300" />
            </div>
            <h1 className="text-2xl font-semibold tracking-tight text-white">
              欢迎使用 MacPulse
            </h1>
            <p className="text-xs text-slate-400 max-w-md mx-auto leading-relaxed">
              Rust 驱动的极速 macOS 系统监控、大文件/碎文件清理与深度卸载工具。
              只需在首次启动时授权一次，后续扫描全盘不再反复弹窗。
            </p>
          </div>

          {/* Primary Permission Card: Full Disk Access */}
          <div
            className={`rounded-2xl border p-5 transition ${
              hasFda
                ? "border-emerald-500/35 bg-emerald-500/[0.06]"
                : "border-white/[0.1] bg-white/[0.03]"
            }`}
          >
            <div className="flex items-start justify-between gap-3">
              <div className="flex items-start gap-3">
                <div
                  className={`p-2.5 rounded-xl border shrink-0 ${
                    hasFda
                      ? "bg-emerald-500/20 border-emerald-500/40 text-emerald-300"
                      : "bg-cyan-500/15 border-cyan-500/30 text-cyan-300"
                  }`}
                >
                  {hasFda ? (
                    <CheckCircle2 className="w-5 h-5" />
                  ) : (
                    <HardDrive className="w-5 h-5" />
                  )}
                </div>
                <div>
                  <div className="flex items-center gap-2">
                    <h2 className="text-sm font-semibold text-white">
                      完全磁盘访问权限（Full Disk Access）
                    </h2>
                    <span
                      className={`text-[10px] font-mono px-2 py-0.5 rounded-full border ${
                        hasFda
                          ? "bg-emerald-500/20 text-emerald-200 border-emerald-500/40"
                          : "bg-amber-500/15 text-amber-200 border-amber-500/35"
                      }`}
                    >
                      {hasFda ? "已授权" : "推荐开启 · 仅需一次"}
                    </span>
                  </div>
                  <p className="text-xs text-slate-400 mt-1 leading-relaxed">
                    用于无弹窗扫描桌面/下载/文稿大文件、透视 ~/Library 应用缓存以及深度扫描软件残留。所有数据仅在本地处理，绝不联网上传。
                  </p>
                </div>
              </div>
            </div>

            {!hasFda ? (
              <div className="mt-4 space-y-3">
                {/* 3-step Alfred-style visual instructions */}
                <div className="rounded-xl bg-black/30 border border-white/[0.06] p-3.5 space-y-2 text-xs text-slate-300">
                  <div className="flex items-start gap-2.5">
                    <span className="w-5 h-5 rounded-full bg-cyan-500/20 text-cyan-300 font-mono text-[11px] flex items-center justify-center shrink-0">
                      1
                    </span>
                    <span>
                      点击下方 <strong className="text-white">「打开系统设置」</strong>，直达 macOS 隐私与安全性 → 完全磁盘访问。
                    </span>
                  </div>
                  <div className="flex items-start gap-2.5">
                    <span className="w-5 h-5 rounded-full bg-cyan-500/20 text-cyan-300 font-mono text-[11px] flex items-center justify-center shrink-0">
                      2
                    </span>
                    <span>
                      开启 <strong className="text-white">MacPulse</strong> 开关（若列表里还没有，点右侧「显示应用」直接把{" "}
                      <code className="text-[11px] text-cyan-300">MacPulse.app</code> 拖进去）。
                    </span>
                  </div>
                  <div className="flex items-start gap-2.5">
                    <span className="w-5 h-5 rounded-full bg-cyan-500/20 text-cyan-300 font-mono text-[11px] flex items-center justify-center shrink-0">
                      3
                    </span>
                    <span>
                      系统提示“退出并重新打开”时点击确认，或点下方 <strong className="text-white">「立即重启生效」</strong> 即可永久免弹窗。
                    </span>
                  </div>
                </div>

                {/* Action buttons */}
                <div className="flex flex-wrap items-center gap-2">
                  <button
                    onClick={handleOpenSettings}
                    className="flex items-center gap-1.5 px-4 py-2 rounded-xl text-xs font-medium bg-cyan-500 hover:bg-cyan-400 text-slate-950 transition cursor-pointer shadow-sm"
                  >
                    <ExternalLink className="w-3.5 h-3.5" />
                    打开完全磁盘访问设置
                  </button>

                  <button
                    onClick={handleRevealSelf}
                    className="flex items-center gap-1.5 px-3 py-2 rounded-xl text-xs bg-white/[0.06] hover:bg-white/[0.12] border border-white/[0.1] text-slate-200 transition cursor-pointer"
                  >
                    <FolderOpen className="w-3.5 h-3.5" />
                    在 Finder 显示 MacPulse.app
                  </button>

                  {openedSettings && (
                    <button
                      onClick={handleRestart}
                      className="flex items-center gap-1.5 px-3 py-2 rounded-xl text-xs font-medium bg-emerald-500/20 hover:bg-emerald-500/30 border border-emerald-500/40 text-emerald-200 transition cursor-pointer"
                    >
                      <RotateCw className="w-3.5 h-3.5" />
                      已勾选，立即重启生效
                    </button>
                  )}
                </div>
              </div>
            ) : (
              <div className="mt-3 flex items-center gap-2 text-xs text-emerald-300">
                <ShieldCheck className="w-4 h-4" />
                <span>完全磁盘访问已就绪，全盘扫描与深度卸载将零弹窗运行！</span>
              </div>
            )}
          </div>

          {/* Secondary Info Card: Local Privacy & CLI */}
          <div className="grid grid-cols-2 gap-3 text-xs">
            <div className="rounded-xl border border-white/[0.07] bg-white/[0.02] p-3.5">
              <div className="flex items-center gap-1.5 font-medium text-slate-200">
                <ShieldCheck className="w-3.5 h-3.5 text-emerald-400" />
                100% 本地安全
              </div>
              <p className="text-[11px] text-slate-500 mt-1 leading-relaxed">
                所有清理与卸载均走 macOS 原生废纸篓（支持 Finder 放回原处），绝不静默永久删除。
              </p>
            </div>
            <div className="rounded-xl border border-white/[0.07] bg-white/[0.02] p-3.5">
              <div className="flex items-center gap-1.5 font-medium text-slate-200">
                <Terminal className="w-3.5 h-3.5 text-cyan-400" />
                附带 824KB 极速 CLI
              </div>
              <p className="text-[11px] text-slate-500 mt-1 leading-relaxed">
                终端直接支持 <code className="text-slate-300">macpulse top</code> /{" "}
                <code className="text-slate-300">ports</code> /{" "}
                <code className="text-slate-300">types</code> /{" "}
                <code className="text-slate-300">orphans</code>。
              </p>
            </div>
          </div>

          {/* Footer CTA */}
          <div className="flex items-center justify-between pt-2">
            {!hasFda ? (
              <button
                onClick={onSkip}
                className="text-xs text-slate-500 hover:text-slate-300 transition cursor-pointer"
              >
                暂不授权，先以受限模式体验 →
              </button>
            ) : (
              <span className="text-xs text-slate-500">所有权限检查已通过</span>
            )}

            <button
              onClick={hasFda ? onContinue : onSkip}
              className={`flex items-center gap-1.5 px-5 py-2.5 rounded-xl text-xs font-semibold transition cursor-pointer ${
                hasFda
                  ? "bg-gradient-to-r from-cyan-400 to-indigo-400 text-slate-950 hover:opacity-95 shadow-md"
                  : "bg-white/[0.08] hover:bg-white/[0.14] text-slate-200 border border-white/[0.1]"
              }`}
            >
              {hasFda ? "进入 MacPulse" : "跳过并进入"}
              <ArrowRight className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};
