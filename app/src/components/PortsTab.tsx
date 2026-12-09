import React, { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Copy,
  ExternalLink,
  FolderOpen,
  Globe,
  Radio,
  RefreshCw,
  Search,
  Skull,
  XCircle,
} from "lucide-react";
import { OutboundConn, PortEntry } from "../types";
import { formatBytes } from "../format";

interface PortsTabProps {
  ports: PortEntry[];
  filter: string;
  onFilterChange: (q: string) => void;
  onRefresh: () => void;
  onKillPort: (port: PortEntry, force: boolean) => void;
  onKillPid: (pid: number, name: string, force: boolean) => void;
  onOpenUrl: (url: string) => void;
  onRevealPath: (path: string) => void;
  onCopyText: (text: string, label: string) => void;
}

type NetMode = "listening" | "outbound";

export const PortsTab: React.FC<PortsTabProps> = ({
  ports,
  filter,
  onFilterChange,
  onRefresh,
  onKillPort,
  onKillPid,
  onOpenUrl,
  onRevealPath,
  onCopyText,
}) => {
  const [mode, setMode] = useState<NetMode>("listening");
  const [devOnly, setDevOnly] = useState(false);

  // Outbound connections state
  const [outbound, setOutbound] = useState<OutboundConn[]>([]);
  const [outboundFilter, setOutboundFilter] = useState("");
  const [externalOnly, setExternalOnly] = useState(true);
  const [loadingOutbound, setLoadingOutbound] = useState(false);

  const fetchOutbound = useCallback(async () => {
    setLoadingOutbound(true);
    try {
      const list = await invoke<OutboundConn[]>("get_outbound_connections", {
        filter: outboundFilter.trim() || null,
      });
      setOutbound(list);
    } catch {
      // ignore
    } finally {
      setLoadingOutbound(false);
    }
  }, [outboundFilter]);

  useEffect(() => {
    if (mode !== "outbound") return;
    fetchOutbound();
    const id = setInterval(fetchOutbound, 3000);
    return () => clearInterval(id);
  }, [mode, fetchOutbound]);

  const visiblePorts = devOnly ? ports.filter((p) => p.is_dev) : ports;
  const devCount = ports.filter((p) => p.is_dev).length;

  const visibleOutbound = externalOnly
    ? outbound.filter((c) => !c.is_local_loopback)
    : outbound;
  const externalCount = outbound.filter((c) => !c.is_local_loopback).length;

  return (
    <div className="flex flex-col h-full gap-3">
      {/* Top Sub-Mode Switcher */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center rounded-lg bg-white/[0.03] border border-white/[0.08] p-0.5 text-xs">
          <button
            onClick={() => setMode("listening")}
            className={`flex items-center gap-1.5 px-3 py-1.5 rounded-md transition cursor-pointer ${
              mode === "listening"
                ? "bg-cyan-500/20 text-cyan-200 font-medium"
                : "text-slate-400 hover:text-slate-200"
            }`}
          >
            <Radio className="w-3.5 h-3.5" />
            监听端口 ({ports.length})
          </button>
          <button
            onClick={() => setMode("outbound")}
            className={`flex items-center gap-1.5 px-3 py-1.5 rounded-md transition cursor-pointer ${
              mode === "outbound"
                ? "bg-cyan-500/20 text-cyan-200 font-medium"
                : "text-slate-400 hover:text-slate-200"
            }`}
          >
            <Globe className="w-3.5 h-3.5" />
            外连监控 {outbound.length > 0 ? `(${externalCount})` : ""}
          </button>
        </div>

        {mode === "listening" ? (
          <div className="flex items-center gap-2 flex-1 justify-end min-w-[240px]">
            <div className="relative flex-1 max-w-xs">
              <Search className="w-3.5 h-3.5 text-slate-500 absolute left-2.5 top-1/2 -translate-y-1/2" />
              <input
                type="text"
                value={filter}
                onChange={(e) => onFilterChange(e.target.value)}
                placeholder="筛端口 (3000)、进程或项目..."
                className="w-full pl-8 pr-3 py-1.5 text-xs rounded-lg bg-white/[0.04] border border-white/[0.08] text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-emerald-500/50"
              />
            </div>

            <button
              onClick={() => setDevOnly((v) => !v)}
              className={`px-2.5 py-1.5 rounded-lg text-xs font-medium border transition cursor-pointer shrink-0 ${
                devOnly
                  ? "bg-emerald-500/20 text-emerald-200 border-emerald-500/40"
                  : "bg-white/[0.03] text-slate-400 border-white/[0.08] hover:text-slate-200"
              }`}
            >
              仅开发 ({devCount})
            </button>

            <button
              onClick={onRefresh}
              className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.08] text-slate-200 transition cursor-pointer shrink-0"
            >
              <RefreshCw className="w-3.5 h-3.5" />
              刷新
            </button>
          </div>
        ) : (
          <div className="flex items-center gap-2 flex-1 justify-end min-w-[240px]">
            <div className="relative flex-1 max-w-xs">
              <Search className="w-3.5 h-3.5 text-slate-500 absolute left-2.5 top-1/2 -translate-y-1/2" />
              <input
                type="text"
                value={outboundFilter}
                onChange={(e) => setOutboundFilter(e.target.value)}
                placeholder="筛软件名、远程 IP 或端口..."
                className="w-full pl-8 pr-3 py-1.5 text-xs rounded-lg bg-white/[0.04] border border-white/[0.08] text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-cyan-500/50"
              />
            </div>

            <button
              onClick={() => setExternalOnly((v) => !v)}
              className={`px-2.5 py-1.5 rounded-lg text-xs font-medium border transition cursor-pointer shrink-0 ${
                externalOnly
                  ? "bg-cyan-500/20 text-cyan-200 border-cyan-500/40"
                  : "bg-white/[0.03] text-slate-400 border-white/[0.08] hover:text-slate-200"
              }`}
            >
              仅外部连接 ({externalCount})
            </button>

            <button
              onClick={fetchOutbound}
              className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs bg-white/[0.05] hover:bg-white/[0.1] border border-white/[0.08] text-slate-200 transition cursor-pointer shrink-0"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${loadingOutbound ? "animate-spin" : ""}`} />
              刷新
            </button>
          </div>
        )}
      </div>

      {/* MODE 1: LISTENING PORTS */}
      {mode === "listening" && (
        <div className="flex-1 min-h-0 rounded-xl border border-white/[0.07] bg-white/[0.02] overflow-hidden flex flex-col">
          <div className="grid grid-cols-[88px_56px_150px_76px_1fr_124px] px-3.5 py-2 text-[11px] font-medium text-slate-500 border-b border-white/[0.06] bg-white/[0.02]">
            <span>PORT</span>
            <span>TAG</span>
            <span>PROCESS / PID</span>
            <span className="text-right">MEM</span>
            <span className="pl-3">PROJECT DIR / COMMAND</span>
            <span className="text-right">ACTIONS</span>
          </div>

          <div className="flex-1 overflow-y-auto divide-y divide-white/[0.04]">
            {visiblePorts.length === 0 ? (
              <div className="py-12 text-center text-xs text-slate-500">
                No listening ports match your filter.
              </div>
            ) : (
              visiblePorts.map((p) => (
                <div
                  key={`${p.pid}-${p.port}-${p.address}`}
                  className="grid grid-cols-[88px_56px_150px_76px_1fr_124px] items-center px-3.5 py-2.5 text-xs hover:bg-white/[0.035] transition"
                >
                  <div>
                    <span className="font-mono font-semibold text-cyan-300">:{p.port}</span>
                    <div className="text-[10px] font-mono text-slate-500 truncate">
                      {p.address}
                    </div>
                  </div>

                  <div>
                    <span
                      className={`text-[10px] px-1.5 py-0.5 rounded border font-mono ${
                        p.is_dev
                          ? "bg-emerald-500/15 text-emerald-300 border-emerald-500/30"
                          : "bg-slate-500/15 text-slate-400 border-slate-500/25"
                      }`}
                    >
                      {p.is_dev ? "DEV" : "SYS"}
                    </span>
                  </div>

                  <div className="min-w-0 pr-2">
                    <div className="font-medium text-slate-100 truncate">
                      {p.app_name ?? p.process_name}
                    </div>
                    <div className="text-[10px] font-mono text-slate-500">PID {p.pid}</div>
                  </div>

                  <div className="text-right font-mono tabular-nums text-slate-300">
                    {formatBytes(p.memory_bytes)}
                  </div>

                  <div className="pl-3 pr-2 min-w-0">
                    {p.cwd ? (
                      <button
                        onClick={() => onRevealPath(p.cwd!)}
                        title={`Reveal ${p.cwd} in Finder`}
                        className="text-left text-[11px] font-mono text-slate-300 hover:text-cyan-300 truncate block max-w-full cursor-pointer"
                      >
                        {p.cwd}
                      </button>
                    ) : null}
                    <div className="text-[10px] font-mono text-slate-500 truncate">{p.cmd}</div>
                  </div>

                  <div className="flex items-center justify-end gap-1">
                    {p.url && (
                      <>
                        <button
                          title={`Open ${p.url}`}
                          onClick={() => onOpenUrl(p.url!)}
                          className="p-1 rounded hover:bg-cyan-500/20 text-slate-400 hover:text-cyan-300 transition cursor-pointer"
                        >
                          <ExternalLink className="w-3.5 h-3.5" />
                        </button>
                        <button
                          title={`Copy ${p.url}`}
                          onClick={() => onCopyText(p.url!, p.url!)}
                          className="p-1 rounded hover:bg-white/[0.08] text-slate-400 hover:text-slate-200 transition cursor-pointer"
                        >
                          <Copy className="w-3.5 h-3.5" />
                        </button>
                      </>
                    )}
                    {p.cwd && (
                      <button
                        title="Reveal project folder"
                        onClick={() => onRevealPath(p.cwd!)}
                        className="p-1 rounded hover:bg-white/[0.08] text-slate-400 hover:text-slate-200 transition cursor-pointer"
                      >
                        <FolderOpen className="w-3.5 h-3.5" />
                      </button>
                    )}
                    <button
                      title={`Terminate :${p.port} (SIGTERM)`}
                      onClick={() => onKillPort(p, false)}
                      className="p-1 rounded hover:bg-amber-500/20 text-slate-400 hover:text-amber-300 transition cursor-pointer"
                    >
                      <XCircle className="w-3.5 h-3.5" />
                    </button>
                    <button
                      title={`Force Kill :${p.port} (SIGKILL)`}
                      onClick={() => onKillPort(p, true)}
                      className="p-1 rounded hover:bg-rose-500/20 text-slate-400 hover:text-rose-400 transition cursor-pointer"
                    >
                      <Skull className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
              ))
            )}
          </div>
        </div>
      )}

      {/* MODE 2: OUTBOUND CONNECTIONS (Lightweight Little Snitch view!) */}
      {mode === "outbound" && (
        <div className="flex-1 min-h-0 rounded-xl border border-white/[0.07] bg-white/[0.02] overflow-hidden flex flex-col">
          <div className="grid grid-cols-[180px_70px_1fr_76px_94px] px-3.5 py-2 text-[11px] font-medium text-slate-500 border-b border-white/[0.06] bg-white/[0.02]">
            <span>应用 / 进程</span>
            <span>PID</span>
            <span>远程目标地址 (ESTABLISHED)</span>
            <span className="text-right">内存</span>
            <span className="text-right">操作</span>
          </div>

          <div className="flex-1 overflow-y-auto divide-y divide-white/[0.04]">
            {visibleOutbound.length === 0 ? (
              <div className="py-12 text-center text-xs text-slate-500">
                当前没有活跃的 TCP 外连。
              </div>
            ) : (
              visibleOutbound.slice(0, 150).map((c) => {
                const remote = `${c.remote_addr}:${c.remote_port}`;
                const displayName = c.app_name ?? c.process_name;
                return (
                  <div
                    key={`${c.pid}-${c.local_addr}-${remote}`}
                    className="grid grid-cols-[180px_70px_1fr_76px_94px] items-center px-3.5 py-2 text-xs hover:bg-white/[0.035] transition"
                  >
                    <div className="min-w-0 pr-2">
                      <div className="font-medium text-slate-100 truncate">{displayName}</div>
                      {c.app_name && c.app_name !== c.process_name && (
                        <div className="text-[10px] font-mono text-slate-500 truncate">
                          {c.process_name}
                        </div>
                      )}
                    </div>
                    <div className="font-mono text-[11px] text-slate-500">{c.pid}</div>
                    <div className="min-w-0 pr-2 flex items-center gap-2">
                      <span
                        className={`font-mono truncate ${
                          c.is_local_loopback ? "text-slate-500" : "text-cyan-300"
                        }`}
                      >
                        {remote}
                      </span>
                      <span className="text-[10px] font-mono text-slate-600 hidden lg:inline truncate">
                        ← {c.local_addr}
                      </span>
                    </div>
                    <div className="text-right font-mono tabular-nums text-slate-400">
                      {formatBytes(c.memory_bytes)}
                    </div>
                    <div className="flex items-center justify-end gap-1">
                      <button
                        title={`复制 ${remote}`}
                        onClick={() => onCopyText(remote, remote)}
                        className="p-1 rounded hover:bg-white/[0.08] text-slate-400 hover:text-slate-200 cursor-pointer"
                      >
                        <Copy className="w-3.5 h-3.5" />
                      </button>
                      <button
                        title={`结束进程 ${displayName} (SIGTERM)`}
                        onClick={() => onKillPid(c.pid, displayName, false)}
                        className="p-1 rounded hover:bg-amber-500/20 text-slate-400 hover:text-amber-300 cursor-pointer"
                      >
                        <XCircle className="w-3.5 h-3.5" />
                      </button>
                      <button
                        title={`强杀进程 ${displayName} (SIGKILL)`}
                        onClick={() => onKillPid(c.pid, displayName, true)}
                        className="p-1 rounded hover:bg-rose-500/20 text-slate-400 hover:text-rose-400 cursor-pointer"
                      >
                        <Skull className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  </div>
                );
              })
            )}
          </div>
        </div>
      )}
    </div>
  );
};
