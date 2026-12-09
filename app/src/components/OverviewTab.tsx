import React from "react";
import {
  Activity,
  Battery,
  BatteryCharging,
  Coffee,
  Cpu,
  HardDrive,
  Network,
  Terminal,
  Zap,
} from "lucide-react";
import { SleepGuardStatus, SystemSnapshot } from "../types";
import { formatBytes, formatSpeed, formatUptime } from "../format";
import { Sparkline } from "./Sparkline";

interface OverviewTabProps {
  snapshot: SystemSnapshot | null;
  cpuHistory: number[];
  memHistory: number[];
  rxHistory: number[];
  sleepGuard: SleepGuardStatus | null;
  onToggleSleepGuard: (durationSecs: number | null) => void;
  devPortsCount: number;
  totalPortsCount: number;
  onJumpToPorts: () => void;
}

export const OverviewTab: React.FC<OverviewTabProps> = ({
  snapshot,
  cpuHistory,
  memHistory,
  rxHistory,
  sleepGuard,
  onToggleSleepGuard,
  devPortsCount,
  totalPortsCount,
  onJumpToPorts,
}) => {
  if (!snapshot) {
    return (
      <div className="flex h-full items-center justify-center text-slate-400 text-sm">
        Sampling Apple Silicon telemetry...
      </div>
    );
  }

  const pressureBadge = {
    nominal: "bg-emerald-500/15 text-emerald-300 border-emerald-500/30",
    warn: "bg-amber-500/15 text-amber-300 border-amber-500/30",
    critical: "bg-rose-500/15 text-rose-300 border-rose-500/30",
  }[snapshot.memory.pressure];

  const pressureLabel = {
    nominal: "Nominal",
    warn: "Warn",
    critical: "Critical",
  }[snapshot.memory.pressure];

  return (
    <div className="space-y-4">
      {/* Top 4 Hero Metric Cards */}
      <div className="grid grid-cols-2 lg:grid-cols-4 gap-3">
        {/* CPU Card */}
        <div className="rounded-xl border border-white/[0.07] bg-white/[0.025] p-4 flex flex-col justify-between">
          <div className="flex items-center justify-between">
            <span className="text-xs font-medium text-slate-400 flex items-center gap-1.5">
              <Cpu className="w-3.5 h-3.5 text-cyan-400" />
              CPU Load
            </span>
            <span className="text-[11px] font-mono text-slate-500">
              {snapshot.host.perf_cores && snapshot.host.eff_cores
                ? `${snapshot.host.perf_cores}P+${snapshot.host.eff_cores}E`
                : `${snapshot.host.logical_cores}C`}
            </span>
          </div>
          <div className="mt-2 flex items-baseline justify-between">
            <span className="text-2xl font-semibold tracking-tight tabular-nums text-white">
              {snapshot.cpu.total_usage.toFixed(1)}%
            </span>
            <span className="text-[11px] font-mono text-slate-400">
              {snapshot.cpu.load_avg_1m.toFixed(2)} load
            </span>
          </div>
          <div className="mt-2">
            <Sparkline id="cpu" data={cpuHistory} max={100} color="#22d3ee" height={44} />
          </div>
        </div>

        {/* Memory Card */}
        <div className="rounded-xl border border-white/[0.07] bg-white/[0.025] p-4 flex flex-col justify-between">
          <div className="flex items-center justify-between">
            <span className="text-xs font-medium text-slate-400 flex items-center gap-1.5">
              <Activity className="w-3.5 h-3.5 text-indigo-400" />
              Unified Memory
            </span>
            <span
              className={`text-[10px] font-medium px-1.5 py-0.5 rounded-full border ${pressureBadge}`}
            >
              {pressureLabel}
            </span>
          </div>
          <div className="mt-2 flex items-baseline justify-between gap-2">
            <span className="text-2xl font-semibold tracking-tight tabular-nums text-white shrink-0">
              {snapshot.memory.used_percent.toFixed(1)}%
            </span>
            <span className="text-[11px] font-mono text-slate-400 text-right leading-tight">
              {formatBytes(snapshot.memory.used_bytes)}
              <span className="text-slate-500"> / {formatBytes(snapshot.memory.total_bytes)}</span>
            </span>
          </div>
          <div className="mt-2">
            <Sparkline id="mem" data={memHistory} max={100} color="#818cf8" height={44} />
          </div>
        </div>

        {/* Network Card */}
        <div className="rounded-xl border border-white/[0.07] bg-white/[0.025] p-4 flex flex-col justify-between">
          <div className="flex items-center justify-between">
            <span className="text-xs font-medium text-slate-400 flex items-center gap-1.5">
              <Network className="w-3.5 h-3.5 text-emerald-400" />
              Network
            </span>
            <span className="text-[11px] font-mono text-slate-500">
              {snapshot.network.active_interface ?? "net"}
            </span>
          </div>
          <div className="mt-2 space-y-0.5">
            <div className="flex items-center justify-between text-xs font-mono tabular-nums">
              <span className="text-emerald-400">↓ {formatSpeed(snapshot.network.rx_bytes_per_sec)}</span>
              <span className="text-fuchsia-400">↑ {formatSpeed(snapshot.network.tx_bytes_per_sec)}</span>
            </div>
            <div className="text-[10px] text-slate-500 font-mono">
              Total ↓ {formatBytes(snapshot.network.total_rx_bytes)}
            </div>
          </div>
          <div className="mt-2">
            <Sparkline id="net" data={rxHistory} max={1024 * 256} color="#34d399" height={44} />
          </div>
        </div>

        {/* Disk Card */}
        <div className="rounded-xl border border-white/[0.07] bg-white/[0.025] p-4 flex flex-col justify-between">
          <div className="flex items-center justify-between">
            <span className="text-xs font-medium text-slate-400 flex items-center gap-1.5">
              <HardDrive className="w-3.5 h-3.5 text-amber-400" />
              Storage ({snapshot.disk.fs_type.toUpperCase()})
            </span>
            <span className="text-[11px] font-mono text-slate-500">
              {snapshot.disk.mount_point}
            </span>
          </div>
          <div className="mt-2 flex items-baseline justify-between">
            <span className="text-2xl font-semibold tracking-tight tabular-nums text-white">
              {snapshot.disk.used_percent.toFixed(1)}%
            </span>
            <span className="text-[11px] font-mono text-emerald-400">
              {formatBytes(snapshot.disk.available_bytes)} free
            </span>
          </div>
          <div className="mt-3 space-y-1.5">
            <div className="h-2 w-full rounded-full bg-white/[0.06] overflow-hidden">
              <div
                className={`h-full rounded-full transition-all duration-500 ${
                  snapshot.disk.used_percent > 88
                    ? "bg-gradient-to-r from-amber-400 to-rose-500"
                    : "bg-gradient-to-r from-cyan-400 to-indigo-500"
                }`}
                style={{ width: `${Math.min(100, snapshot.disk.used_percent)}%` }}
              />
            </div>
            <div className="flex justify-between text-[11px] font-mono text-slate-500">
              <span>{formatBytes(snapshot.disk.used_bytes)} used</span>
              <span>{formatBytes(snapshot.disk.total_bytes)}</span>
            </div>
          </div>
        </div>
      </div>

      {/* Per-Core Grid & System Controls */}
      <div className="grid grid-cols-1 lg:grid-cols-3 gap-3">
        {/* Per-Core Activity */}
        <div className="lg:col-span-2 rounded-xl border border-white/[0.07] bg-white/[0.025] p-4">
          <div className="flex items-center justify-between mb-3">
            <div>
              <h3 className="text-sm font-medium text-slate-200">
                Core Activity · {snapshot.host.chip_name}
              </h3>
              <p className="text-xs text-slate-500">
                {snapshot.host.os_name} {snapshot.host.os_version} · Uptime{" "}
                {formatUptime(snapshot.uptime_secs)} · Swap{" "}
                {formatBytes(snapshot.memory.swap_used_bytes)}
              </p>
            </div>
            <div className="flex items-center gap-3 text-[11px] text-slate-400">
              <span className="flex items-center gap-1">
                <span className="w-2 h-2 rounded-full bg-cyan-400" /> P-Core
              </span>
              <span className="flex items-center gap-1">
                <span className="w-2 h-2 rounded-full bg-indigo-400" /> E-Core
              </span>
            </div>
          </div>

          <div
            className="grid gap-2"
            style={{
              gridTemplateColumns: `repeat(${Math.min(snapshot.cpu.cores.length, 12)}, minmax(0, 1fr))`,
            }}
          >
            {snapshot.cpu.cores.map((core) => {
              const isPerf = core.kind === "P";
              return (
                <div
                  key={core.index}
                  className="rounded-lg bg-white/[0.02] border border-white/[0.05] p-2 flex flex-col items-center"
                >
                  <div className="h-20 w-full flex items-end justify-center px-1">
                    <div className="w-full max-w-[18px] h-full rounded-sm bg-white/[0.05] flex items-end overflow-hidden">
                      <div
                        className={`w-full rounded-sm transition-all duration-300 ${
                          core.usage > 85
                            ? "bg-rose-400"
                            : isPerf
                              ? "bg-cyan-400"
                              : "bg-indigo-400"
                        }`}
                        style={{ height: `${Math.max(4, Math.min(100, core.usage))}%` }}
                      />
                    </div>
                  </div>
                  <span className="mt-1.5 text-[10px] font-mono tabular-nums text-slate-300">
                    {Math.round(core.usage)}%
                  </span>
                  <span className="text-[9px] font-mono text-slate-500">
                    {core.kind}
                    {core.index}
                  </span>
                </div>
              );
            })}
          </div>
        </div>

        {/* Right Utility Panel: Sleep Guard + Power + Quick Ports */}
        <div className="space-y-3">
          {/* Sleep Guard */}
          <div className="rounded-xl border border-white/[0.07] bg-white/[0.025] p-4">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2">
                <div
                  className={`p-1.5 rounded-lg ${
                    sleepGuard?.active
                      ? "bg-amber-500/20 text-amber-300"
                      : "bg-white/[0.06] text-slate-400"
                  }`}
                >
                  <Coffee className="w-4 h-4" />
                </div>
                <div>
                  <div className="text-sm font-medium text-slate-200">Sleep Guard</div>
                  <div className="text-[11px] text-slate-500">
                    {sleepGuard?.active
                      ? sleepGuard.remaining_secs != null
                        ? `Awake · ${Math.ceil(sleepGuard.remaining_secs / 60)}m left`
                        : "Keeping display & Mac awake"
                      : "Standard macOS sleep"}
                  </div>
                </div>
              </div>
              <button
                onClick={() => onToggleSleepGuard(null)}
                className={`px-2.5 py-1 rounded-lg text-xs font-medium transition cursor-pointer ${
                  sleepGuard?.active
                    ? "bg-amber-500/20 text-amber-200 border border-amber-500/40 hover:bg-amber-500/30"
                    : "bg-white/[0.08] text-slate-200 hover:bg-white/[0.14]"
                }`}
              >
                {sleepGuard?.active ? "Stop" : "Keep Awake"}
              </button>
            </div>
            <div className="mt-3 flex gap-1.5">
              {[
                { label: "30m", secs: 1800 },
                { label: "1h", secs: 3600 },
                { label: "2h", secs: 7200 },
              ].map((preset) => (
                <button
                  key={preset.label}
                  onClick={() => onToggleSleepGuard(preset.secs)}
                  className="flex-1 py-1 rounded-md text-[11px] font-mono bg-white/[0.04] hover:bg-white/[0.1] text-slate-300 border border-white/[0.06] transition cursor-pointer"
                >
                  {preset.label}
                </button>
              ))}
            </div>
          </div>

          {/* Battery + Active Ports Summary */}
          <div className="grid grid-cols-2 gap-3">
            <div className="rounded-xl border border-white/[0.07] bg-white/[0.025] p-3.5">
              <div className="flex items-center justify-between gap-1 text-xs text-slate-400">
                <span className="flex items-center gap-1.5 shrink-0">
                  {snapshot.battery.charging ? (
                    <BatteryCharging className="w-3.5 h-3.5 text-emerald-400" />
                  ) : (
                    <Battery className="w-3.5 h-3.5 text-cyan-400" />
                  )}
                  Power
                </span>
                {snapshot.battery.health_percent !== null && (
                  <span className="text-[10px] font-mono text-emerald-400 whitespace-nowrap shrink-0">
                    健康 {snapshot.battery.health_percent.toFixed(0)}%
                  </span>
                )}
              </div>
              <div className="mt-1.5 flex items-baseline gap-2">
                <span className="text-lg font-semibold tabular-nums text-white">
                  {snapshot.battery.present && snapshot.battery.percent !== null
                    ? `${snapshot.battery.percent}%`
                    : "AC"}
                </span>
                {snapshot.battery.temperature_c !== null && (
                  <span className="text-[10px] font-mono text-slate-400">
                    {snapshot.battery.temperature_c.toFixed(1)}°C
                  </span>
                )}
              </div>
              <div className="text-[10px] text-slate-500 mt-0.5 truncate font-mono">
                {snapshot.battery.cycle_count !== null
                  ? `${snapshot.battery.cycle_count} 次循环`
                  : snapshot.battery.plugged_in
                    ? "AC Power"
                    : "Battery"}
                {snapshot.battery.power_watts !== null && snapshot.battery.power_watts > 0.2
                  ? ` · ${snapshot.battery.power_watts.toFixed(1)}W`
                  : ""}
              </div>
            </div>

            <button
              onClick={onJumpToPorts}
              className="text-left rounded-xl border border-white/[0.07] bg-white/[0.025] hover:bg-white/[0.05] p-3.5 transition cursor-pointer"
            >
              <div className="flex items-center gap-1.5 text-xs text-slate-400">
                <Zap className="w-3.5 h-3.5 text-emerald-400" />
                Ports
              </div>
              <div className="mt-1.5 text-lg font-semibold tabular-nums text-white">
                {devPortsCount}{" "}
                <span className="text-xs font-normal text-emerald-400">dev</span>
              </div>
              <div className="text-[11px] text-slate-500">
                {totalPortsCount} total listening →
              </div>
            </button>
          </div>

          {/* CLI Companion Quick Reference */}
          <div className="rounded-xl border border-cyan-500/20 bg-cyan-500/[0.04] p-3">
            <div className="flex items-center gap-1.5 text-[11px] font-medium text-cyan-300">
              <Terminal className="w-3.5 h-3.5" />
              CLI Companion Included
            </div>
            <div className="mt-1.5 space-y-1 font-mono text-[11px] text-slate-400">
              <div>
                <span className="text-slate-200">macpulse top</span> · live TUI
              </div>
              <div>
                <span className="text-slate-200">macpulse kill -p 3000</span> · free port
              </div>
              <div>
                <span className="text-slate-200">macpulse ps --json</span> · scriptable
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
};
