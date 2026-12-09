<div align="center">

# ⚡ MacPulse

**一个仅 ~3 MB、由 Rust 驱动的 macOS 系统监控、进程一键冻结、系统数据 X 光透视、AI/僵尸构建雷达、深度卸载与开发端口神器 —— 附带 1 MB CLI 与原生 MCP Server。**

*零订阅、零 Electron 臃肿、零遥测，首个自带 AI Agent MCP Server 的原生 macOS 装机工具箱。*

[![Release](https://img.shields.io/github/v/release/dongZheX/macpulse?style=flat-square&color=06b6d4)](https://github.com/dongZheX/macpulse/releases/latest)
[![体积](https://img.shields.io/badge/macOS_.app-~3.3_MiB-06b6d4?style=flat-square)](#为什么做-macpulse)
[![CLI](https://img.shields.io/badge/CLI_+_MCP-1.0_MB-10b981?style=flat-square)](#命令行工具cli与-mcp-server)
[![核心](https://img.shields.io/badge/核心引擎-100%25_Rust-f97316?style=flat-square)](#项目架构)
[![Apple Silicon](https://img.shields.io/badge/Apple_Silicon-原生优化-6366f1?style=flat-square)](#)
[![协议](https://img.shields.io/badge/License-MIT-slate?style=flat-square)](#开源协议)

[English](./README.md) | **简体中文**

<br />

<img src="./docs/screenshots/overview.png" alt="MacPulse Apple M3 实机总览界面" width="880" />

</div>

---

## 为什么做 MacPulse？

很多 Mac 开发者和重度用户为了解决日常痛点，被迫装了一堆割裂的软件——不少还按年收费或套着几百 MB 的 Electron 壳（比如 CleanMyMac、DaisyDisk、iStat Menus、Amphetamine、卸载工具、端口管理脚本）。

**MacPulse** 用一套共享的 **Rust 核心引擎（`macpulse-core`）**，同时驱动：
* 一个仅 **3.09 MiB** 的原生桌面 + 顶部菜单栏应用（Tauri v2 + macOS 原生 WKWebView）
* 一个仅 **840 KB** 的极速终端命令行工具（支持交互式 `top` 和 `--json` 输出）

| 能力 | 传统拼凑方案 | MacPulse |
| :--- | :--- | :--- |
| 系统与 Apple Silicon 监控 | 活动监视器 / iStat Menus（付费） | 内置 P/E 核实时柱图 + 菜单栏常驻读数 |
| 进程管理 & 冻结休眠 | 活动监视器 / App Tamer（$15） | `.app` 聚合进程树 + **❄️ 一键冻结 (`SIGSTOP`) 归零 CPU 且保留现场** |
| 端口管理 & 外连监控 | `lsof` + Little Snitch（$45） | 端口直看项目目录 + 活跃外连监控 + `macpulse kill -p 3000` |
| 系统数据透视 & 极速清理 | CleanMyMac（年费）+ DaisyDisk | **「系统数据」X 光透视（APFS 快照/微信容器/虚拟机）** + `getattrlistbulk` 扫盘 |
| AI 模型 & 僵尸构建雷达 | `npkill` + `cargo-sweep` | **统一扫描 Ollama/HF/LM Studio 权重 + 沉睡项目 `node_modules`/`target`/`.venv`** |
| 睡眠阻断 & 夜间偷电侦探 | 手动查 `pmset` 日志 | **实时点名阻止休眠的 App + 夜间 DarkWake 唤醒时间线** |
| 深度卸载 & 自启管理 | Pearcleaner / AppCleaner | 17 处残留深度扫描 + 孤儿猎手 + LaunchAgents 自启管理 |
| AI Agent 原生集成 | 无 | **内置标准 stdio MCP Server（`macpulse mcp`，10 个工具）** |
| **总体积与成本** | **7+ 款付费软件合计 800 MB+** | **~3.3 MiB `.app` · 1.0 MB CLI · 后台 0.1% CPU · 开源免费 MIT** |

---

## 实机性能数据（Apple M3）

| 指标 | 实测表现 |
| :--- | :--- |
| 原生 `.app` 应用包体积 | **3.09 MiB**（无 Chromium / 无 Electron） |
| CLI 单二进制体积（`opt-level="z"` + LTO） | **840 KB** |
| 全主目录冷扫描（**1,203,083 个文件**） | **7.20 秒**（`getattrlistbulk(2)` 零 `lstat` 批量调用 + 64 分片并行） |
| 再次打开应用加载扫描索引 | **< 20 毫秒**（借鉴 Everything 本地索引缓存思路） |
| 孤儿残留全盘比对（`~/Library`） | **0.41 秒** |
| 已安装应用扫描（59 款 App / 27.4 GB） | **1.50 秒**（直读 Mach-O 头识别 ARM / Universal / Intel） |

---

## 核心功能一览

### 1. 系统总览与菜单栏常驻
* 实时监控 Apple Silicon **P 核 / E 核** 负载、macOS **统一内存压力**（`Nominal / Warn / Critical`）、Swap 占用、实时网速曲线、APFS 存储空间与电池状态。
* 关闭窗口自动退居顶部菜单栏，实时显示 `CPU% · MEM%` 与 `☕`（防休眠）/ `⚡`（合盖运行中）安全提示。

### 2. 按 App 聚合的任务管理器 & ❄️ 进程一键冻结/恢复
* 自动将浏览器、IDE 等几十个分散的子进程聚合到对应 `.app` 下，一眼看清真实总 CPU / 内存占用。
* **❄️ 进程一键冻结（`SIGSTOP` / `SIGCONT`）**：开会、用电池或风扇狂转时，一键把高耗能 App 定住，**CPU 瞬间归零且完全保留打开的标签页与内存现场**；用完一键无损恢复（内置系统关键进程防误冻保护）。
* 点击展开查看每个子进程 PID 与完整启动命令，支持对单个进程或整个应用组发送冻结/恢复或 `SIGTERM` / `SIGKILL`。

### 3. 开发者端口控制台
* 自动列出本机所有监听 TCP 端口，关联 PID、进程/应用名、内存占用与**项目工作目录（`cwd`）**。
* 高亮识别常见开发服务（`node`、`python`、`cargo`、`vite`、`postgres`、`redis`、`jupyter` 等），支持一键浏览器打开、Finder 定位项目或直接释放端口。

### 4. 极速 APFS 磁盘分析与智能清理
底层直接调用 macOS 原生 **`getattrlistbulk(2)`** 批量读取文件元数据与 APFS 物理占用块（避免稀疏文件虚报与硬链接重复计算）：
* **「系统数据」X 光透视镜（`macpulse xray`）**：直接拆解 macOS 存储空间里不透明的 100 GB+「系统数据」—— APFS 本地时间机器快照（支持一键安全瘦身）、微信/QQ/飞书/Telegram/Slack 沙盒媒体膨胀、Docker/OrbStack/Xcode 模拟器镜像、iOS 本地备份与隐形沙盒大户。
* **AI 模型 & 僵尸构建雷达（`macpulse radar`）**：自动扫描开发目录里超过 N 天未动的僵尸 `node_modules` / Rust `target` / `.venv` / `Pods` / `.next`（绝不动源码和 Git 历史），并集中盘点 Ollama / HuggingFace / LM Studio / Whisper / MLX 本地大模型权重。
* **缓存与构建产物**：每项明确标注 **「放心清 / 注意影响 / 谨慎确认」** 与白话后果说明；支持点击**内联「透视内部」**，看清每个缓存文件夹里面的子目录后再决定单清哪一项。
* **按文件类型批量清理**：单次遍历归类为 9 大类（安装包 `.dmg/.pkg`、压缩包、视频音频、图片设计、文档电子书、日志数据集、模型镜像、编译库、其他），支持整类一键全选清理。
* **大文件与沉睡筛选**：0ms 即时按体积（`50 / 100 / 500 MB`）和未动天数（`30天+ / 90天+ / 1年+`）筛出陈年大文件。
* **碎文件热点探测**：揪出藏着数万个零碎小文件（`≤ 64 KB`）、拖慢 Spotlight 与备份的聚集目录。
* **交互式空间图（Explorer）**：比例 Treemap 色块 + 面包屑逐层下钻。
* **Finder 级快选体验**：全列表支持**按住复选框拖动刷选（Drag-to-Paint）**、**`Shift + 点击` 连续区选**、**反选**、实时关键词过滤、**移入废纸篓**、**二次确认彻底清除**与**一键清空废纸篓**。

### 5. 软件深度卸载（对标 Pearcleaner + Geek Uninstaller）
* 零子进程直读 Mach-O 二进制头识别 **Apple Silicon / Universal / Intel** 架构与实时 **运行中** 状态。
* 深度扫描 17 处 `~/Library/*` 与 `/Library/*` 残留目录（`Application Support`、`Caches`、`Preferences`、`ByHost`、`Containers`、`Group Containers`、`Logs`、`Saved State`、`LaunchAgents` 等）。
* 支持 **退出并卸载 / 强力卸载（SIGKILL）**、**重置软件数据（保留本体仅清残留）**，以及 **孤儿残留猎手**（找出早已删掉的 App 留下的 GB 级僵尸目录）。

### 6. Toolbox 工具箱、睡眠偷电侦探 & 5 套精选主题
* **🌙 睡眠阻断 & 夜间偷电真凶侦探（`macpulse sleep-audit`）**：实时解析 `pmset -g assertions`，直接点名此刻正在阻止 Mac 休眠的应用与持续时长（支持一键冻结或结束），并流式解析 `pmset -g log` 呈现夜间 DarkWake 次数与唤醒元凶时间线。
* **⚡ 合盖不休眠模式**：调用 macOS 官方原生管理员授权（Touch ID / 密码）开关 `pmset -a disablesleep`，合上 MacBook 盖子依然保持下载/SSH/跑任务不中断，并在菜单栏持续显示 `⚡` 提醒。
* 集成 **仅息屏**、**免密码定时防休眠**、**Finder 隐藏文件显隐**、**演示模式（隐藏桌面图标）**、**截图格式（PNG/JPG/WEBP）与去阴影**、**刷新 DNS 缓存**、**一键清空剪贴板**。
* 内置 **5 套主题**：极夜深蓝、macOS 浅色、北欧冷灰、终端翡翠、暖棕琥珀，顶部栏一键秒切。
* **Alfred 风格首次授权页**：首次启动引导一次性授权「完全磁盘访问」，彻底告别反复弹窗。

---

## 命令行工具（CLI）与 MCP Server

所有核心能力均支持 CLI、`--json` 结构化输出，并原生内置 **Model Context Protocol (MCP) Server（`macpulse mcp`）**：

```bash
macpulse                       # 系统健康总览
macpulse top                   # 交互式实时终端看板（Tab 切端口，x/X 杀进程）
macpulse ps --sort mem         # 按 App 聚合进程树（--expand 展开子进程）
macpulse freeze Chrome         # 冻结进程（SIGSTOP，CPU 归零且保留现场）
macpulse thaw Chrome           # 恢复被冻结进程（SIGCONT）
macpulse ports --dev           # 只看开发者监听端口及项目目录
macpulse kill -p 3000          # 一键释放 3000 端口（加 -f 强制 SIGKILL）
macpulse xray                  # 系统数据 X 光透视（APFS 快照 / 微信容器 / 虚拟机）
macpulse radar --stale-days 14 # AI 本地模型与僵尸构建目录雷达
macpulse sleep-audit           # 睡眠阻断与夜间 DarkWake 唤醒侦探
macpulse mcp                   # 启动内置 stdio MCP Server（10 个系统工具）
macpulse disk ~                # APFS 并行空间占比分析
macpulse types ~               # 单次遍历按文件类型汇总
macpulse clean                 # 预览可清理缓存与产物（加 --apply 移入废纸篓）
macpulse large ~ --min-mb 100  # 扫描大文件（--older-days 90 筛沉睡文件）
macpulse tiny ~                # 扫描碎文件热点目录
macpulse dupes ~ --min-mb 5    # 三级极速重复文件查找
macpulse apps                  # 列出已安装软件（体积、版本、Bundle ID）
macpulse uninstall "Zotero"    # 预览本体 + 全部残留（加 --apply 移入废纸篓）
macpulse orphans               # 扫描已删软件遗留的孤儿残留
macpulse startup --orphans     # 扫描开机自启项与失效孤儿守护进程
macpulse outbound              # 查看活跃 TCP 外连监控
macpulse awake -m 60           # 防休眠 60 分钟
macpulse lid status|on|off     # 查看或开关合盖不休眠
macpulse gui                   # 终端拉起 /Applications/MacPulse.app
```

### AI Agent 一键接入配置（Claude Desktop / Cursor / Windsurf / Antigravity）

```json
{
  "mcpServers": {
    "macpulse": {
      "command": "macpulse",
      "args": ["mcp"]
    }
  }
}
```

---

## 项目架构

```text
macpulse/
├── crates/
│   ├── macpulse-core/     # 纯 Rust 核心引擎（零 UI 依赖）
│   │   ├── fastwalk.rs    # macOS getattrlistbulk(2) 批量 APFS 读取器
│   │   ├── disk.rs        # 单次遍历分类、Treemap、缓存透视与安全回收
│   │   ├── apps.rs        # Mach-O 架构识别、17 处残留扫描、孤儿猎手
│   │   ├── process.rs     # 最外层 .app 聚合进程树与信号控制
│   │   ├── ports.rs       # 监听端口与项目目录 cwd 关联
│   │   ├── system.rs      # Apple Silicon P/E 核、内存压力、网络与电池
│   │   └── tools.rs       # 合盖不休眠、Finder/截图开关、DNS 刷新
│   └── macpulse-cli/      # 840 KB 单二进制 CLI + 实时终端 TUI
└── app/                   # 3.09 MiB Tauri v2 桌面 + 菜单栏应用（React + Tailwind v4）
```

---

## 从源码构建

**环境要求**：macOS（Apple Silicon 或 Intel）、Rust 工具链（`cargo`）、Node.js + `pnpm`。

```bash
git clone https://github.com/dongZheX/macpulse.git
cd macpulse

# 1. 编译并全局安装 889 KB CLI
cargo install --path crates/macpulse-cli

# 2. 编译 3.16 MiB 原生桌面端
cd app
pnpm install
pnpm tauri build --bundles app

# 3. 安装到 /Applications 并启动
cp -R src-tauri/target/release/bundle/macos/MacPulse.app /Applications/MacPulse.app
open -a /Applications/MacPulse.app
```

---

## 安全与隐私承诺

* **100% 纯本地运行**：无任何联网请求与统计上报。
* **默认走废纸篓 + 路径硬护栏**：清理默认调用 macOS 原生 `/usr/bin/trash`（支持放回原处）；彻底清除需二次点击确认，底层硬编码拒绝 `/`, `/System`, `$HOME` 及关键个人目录（`Desktop`, `Documents`, `Downloads`, `Library`, `.ssh`）。
* **遵循官方权限机制**：特权操作均通过 macOS 原生管理员 / Touch ID 弹窗确认。

---

## 开源协议

MIT © MacPulse Contributors
