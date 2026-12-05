<div align="center">

# MyPikPak

**轻量、本地优先的 PikPak Windows 客户端**

本地索引 · 全文搜索 · 合集与固定 · 内置播放器 · 无遥测 · 开源

![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4)
![Rust](https://img.shields.io/badge/Rust-Tauri%202-B7410E)
![License](https://img.shields.io/badge/license-GPL--2.0--or--later-blue)

[English](README.md) · [为什么选 MyPikPak](#为什么选择-mypikpak) · [截图](#截图) · [对比官方](#与官方客户端对比) · [下载](#下载与安装) · [项目结构](#项目目录结构) · [更新日志](CHANGELOG.zh-CN.md)

![MyPikPak](assets/readme/files-grid.webp)

</div>

> MyPikPak 是第三方开源客户端，与 PikPak 官方没有关联。

## 为什么选择 MyPikPak

日常云盘基础能力（文件浏览、传输、离线下载、分享、压缩包、回收站、多方式登录、影音播放、批量重命名、重复文件查找，以及系统 / HTTP / SOCKS5 代理）均已覆盖；MyPikPak 更聚焦解决官方 Electron 客户端做不好或缺失的体验：

- **⚡ 本地优先，专为超大目录优化**
  全盘目录镜像到本地 SQLite：打开文件夹、「最近添加」和「已加星标」约 14 ms 直接出本地结果，后台 30 秒冷却增量核对。面向几十万级文件库，采用覆盖索引、视口懒加载封面、本地分页、大列表虚拟化、后台下载零重渲染隔离，以及前台优先调度（QoS）让后台建索引自动给前台浏览让路。
- **🔍 真正的本地全文搜索（SQLite FTS5）**
  约 100 万个文件里搜 1–2 个字约 175 ms 出结果，3 字以上走三元组索引，支持按类别筛选；建索引中断后断点续建，单条异常记录跳过不阻断整页。
- **🗂️ 本地多级合集与固定（官方客户端没有）**
  支持将任意文件/文件夹归入本地多级合集树（拖动调整顺序与层级、键盘可操作的合集树、面包屑、可选「包含子合集内容」），或固定到侧边栏与目录顶部——纯本地索引零云盘写入，自动同步重命名/移动/删除；删除合集可撤销，「移出合集」与「删除云盘原文件」始终严格区分。
- **🖼️ 持久化缩略图缓存与顺滑看图/看片**
  缩略图按 `(文件, 修改时间)` 缓存在磁盘与 64 MiB 内存 LRU 中，不会因为 PikPak 签名链接刷新而反复重下。内置 `libmpv` 硬解播放器（带 60 秒流媒体短缓存）与支持后台 `Image.decode()` 预解码的图片查看器。
- **🧲 不打断当前浏览的桌面工作流**
  复制 PikPak 分享链接或磁力链接（含混在整段文字中）切回窗口自动弹窗预览；支持注册 Windows `magnet:` 浏览器协议。点下载/上传停留在当前页并用轻提示反馈，右下角悬浮球支持完整滚动列表、实时百分比、多选删除与全部清除。
- **🪶 轻量、无遥测、完全开源**
  Rust + 系统自带 WebView2：安装包仅 38.9 MB（安装后约 130 MB，其中 98 MB 是 `libmpv`），远小于官方 Electron 客户端的约 427 MB。无任何使用统计或 Sentry 崩溃上报，凭据存放在 Windows 凭据管理器，源代码以 GPL-2.0-or-later 公开。

## 截图

| 文件（网格） | 文件（列表） |
|---|---|
| ![文件网格](assets/readme/files-grid.webp) | ![文件列表](assets/readme/files-list.webp) |
| **悬浮球与多选栏** | **右键菜单** |
| ![悬浮球](assets/readme/floating-bubble.webp) | ![右键菜单](assets/readme/context-menu.webp) |
| **搜索** | **传输** |
| ![搜索](assets/readme/search.webp) | ![传输](assets/readme/transfers.webp) |
| **回收站** | **我的分享** |
| ![回收站](assets/readme/trash.webp) | ![我的分享](assets/readme/shares.webp) |
| **云下载** | **详细信息** |
| ![云下载](assets/readme/cloud-create.webp) | ![详细信息](assets/readme/details.webp) |

<sub>截图使用演示数据，不是真实账号。</sub>

## 与官方客户端对比

对比对象是官方 Windows 客户端 2.16.1。官方一栏的行为来自对其安装包的分析或实测。

| | 官方 2.16.1 | MyPikPak |
|---|---|---|
| 技术栈 | Electron（自带 Chromium + Node.js） | Rust + 系统自带 WebView2 |
| 安装体积 | 约 427 MB | 约 130 MB（安装包 38.9 MB） |
| 搜索 | 扫描本地 IndexedDB | SQLite FTS5 + 三元组全文索引（约 100 万文件约 175 ms） |
| 建本地索引 | 中断后从头开始 | 断点续建；前台浏览时自动让路（QoS）；坏记录单条跳过 |
| 本地整理 | 仅云端目录 | 本地多级合集树 + 侧栏/目录顶固定（零云盘写入） |
| 自己的修改 | 等下一次同步才出现 | 立即写入本地索引 |
| 缩略图 | 签名地址每次都变，反复重下 | 按文件和修改时间缓存在磁盘 + 64 MiB 内存 LRU |
| 剪贴板与磁力 | 基础支持 | 自动识别分享/磁力预览弹窗、`magnet:` 协议、完整滚动悬浮球 |
| 遥测 | 内置 Sentry 崩溃上报 | 没有 |
| 源代码 | 闭源 | 开源（GPL-2.0-or-later） |

**官方目前更好的地方**
- **下载**：官方用迅雷 P2SP/DCDN 下载 SDK，源站限速时可能更快；MyPikPak 用分段 HTTP 下载，支持断点续传。
- **更新**：MyPikPak 还没有自动更新。

## 项目目录结构

```text
MyPikPak/
├── crates/
│   ├── domain/             # 共享领域模型、错误类型与设置键定义
│   ├── core/               # 业务服务与端口抽象（无直接 I/O：网盘、搜索、传输、云下载、播放、合集、固定、缩略图、前台 QoS）
│   ├── storage-sqlite/     # SQLite 迁移（0001–0020）、FTS5 全文索引、覆盖预览索引、本地固定与多级合集存储
│   ├── provider-pikpak/    # PikPak HTTP / OSS 协议实现
│   ├── provider-fake/      # 离线模拟服务，仅用于测试与调试构建（正式版编译期排除）
│   └── desktop/            # Tauri 2 宿主、类型化 IPC 命令、窗口生命周期、Windows 凭据管理与 libmpv 集成
├── ui/
│   ├── src/
│   │   ├── app/            # 工作区外壳、路由、渲染隔离的 WorkspacePages、全局 Hooks 与弹窗
│   │   ├── assets/         # 应用图标与 5 张内置 WebP 壁纸
│   │   ├── components/     # 可复用毛玻璃基础组件与虚拟化 Hooks
│   │   ├── domain/         # 前端领域类型与格式化工具
│   │   ├── features/       # 相互隔离的功能模块（files、collections、batch-rename、search、transfers、cloud-downloads、floating-bubble、clipboard、shares、archive、trash、viewer、player、history、settings、account、login、uploads）
│   │   ├── ipc/            # 由 Rust DTO 自动生成的 TypeScript 绑定与适配器
│   │   └── locales/        # 中文文案资源（zh-CN）
│   └── tests/              # Vitest 单元测试（605 用例）与 Playwright 端到端测试
├── specs/                  # Provider 操作白名单（catalog.json）与能力开关
├── scripts/                # 正式版打包（build-release.ps1）与 libmpv 校验脚本
├── tools/                  # 真实接口探测与发布包校验脚本
└── assets/readme/          # README 使用的演示截图
```

## 下载与安装

1. 先安装[官方 PikPak Windows 客户端](https://mypikpak.com)。安装即可，不需要登录。
2. 在 [Releases](https://github.com/chuansao258-888/MyPikPak/releases) 页面下载 `MyPikPak_x.y.z_x64-setup.exe`。
3. 运行安装包。它只为当前用户安装，不需要管理员权限。
4. 打开 MyPikPak，登录你的 PikPak 账号。

**系统要求**：Windows 10 或 11（64 位），需要 Microsoft Edge WebView2 运行时，并且已安装官方 PikPak Windows 客户端。Windows 11 自带 WebView2；Windows 10 如果没有，可以从微软官网安装。

## 常见问题

**这是官方客户端吗？**
不是。MyPikPak 是第三方开源项目，使用你自己的 PikPak 账号登录。

**我的数据存在哪里？**
本地数据库、缓存和设置都在 `%APPDATA%\com.mypikpak.client.v2`，登录凭据在 Windows 凭据管理器里。卸载后删掉这个文件夹，就能清除全部本地数据。

**会上传我的使用数据吗？**
不会。客户端只和 PikPak 服务器通信，没有任何统计或崩溃上报。

**为什么需要安装官方客户端？**
连接 PikPak 需要一组客户端参数。MyPikPak 不在自己的程序里附带这些参数，而是在启动时从你电脑上的官方客户端读取，并保存到本地数据目录。没有安装官方客户端时，登录页会提示先安装；装好后重新打开 MyPikPak 即可。

**可以和官方客户端同时用吗？**
可以，两者互不影响。

**之前的 Electron 版 MyPikPak 怎么办？**
新版使用独立的数据目录，需要重新登录一次。旧版代码保存在 Git 提交 `63aa6fc`。

## 从源码构建

<details>
<summary>开发者说明（展开）</summary>

**环境**：支持 edition 2024 的稳定版 Rust、Node.js 24、Tauri CLI（`cargo install tauri-cli --version "^2"`）。

**开发运行**

```powershell
npm --prefix ui ci
$env:TAURI_APP_PATH = (Resolve-Path crates/desktop).Path
$env:TAURI_FRONTEND_PATH = (Resolve-Path ui).Path
cargo tauri dev
```

- 调试构建以 **MyPikPak Dev**（`com.mypikpak.dev`）运行，默认使用离线的模拟服务。
- 要连接真实服务，先设置环境变量 `MYPIKPAK_REAL_PORTS=1`。
- 只调整界面时，运行 `npm --prefix ui run dev:preview`，在浏览器里用合成数据预览。

**检查**

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix ui run typecheck
npm --prefix ui run test
npm --prefix ui run test:e2e
```

自动化测试：Rust 1 400+ 个，界面单元测试 605 个，端到端测试 237+ 个，另有 98 个画面的逐像素比对。

**打包安装程序**

```powershell
pwsh -File scripts/vendor-libmpv.ps1 -Archive <mpv-dev-lgpl-7z-路径>   # 提取并校验固定版本的 libmpv
pwsh -File scripts/build-release.ps1                                  # 生成 target/release/bundle/nsis/*.exe
```

**架构**

```mermaid
flowchart LR
  UI["ui/ — React（WebView2）"] <--> IPC["crates/desktop — Tauri 宿主，类型化 IPC，libmpv"]
  IPC --> Core["crates/core — 业务服务（不做 I/O）"]
  Core --> Provider["provider-pikpak — PikPak HTTP"]
  Core --> Store["storage-sqlite — 本地索引 / FTS5 / 缓存"]
  Core --> OS["系统：凭据、文件"]
```

- **核心不直接访问外部**：网络、数据库和系统访问都经过端口，所以可以用离线的 `provider-fake` 测试。发布构建在编译时会排除模拟服务。
- **TypeScript 绑定自动生成**：由 Rust 的 DTO 生成。每个窗口只能调用允许它调用的命令。
- **PikPak 操作逐项启用**：每个操作先经过真实服务验证才会启用，清单见 [`catalog.json`](specs/providers/pikpak/catalog.json)。

| 目录 | 内容 |
|---|---|
| `crates/domain` | 共享领域类型 |
| `crates/core` | 服务、端口、业务规则 |
| `crates/storage-sqlite` | 本地数据库与索引 |
| `crates/provider-pikpak` | PikPak 接口实现 |
| `crates/provider-fake` | 测试和调试用的离线模拟服务 |
| `crates/desktop` | Tauri 宿主、IPC、窗口、libmpv |
| `ui/` | React 界面与测试 |

另见：[视觉规范](DESIGN.md) · [工程标准](ENGINEERING_STANDARDS.md)

</details>

## 许可证

[GPL-2.0-or-later](LICENSE)。第三方组件的声明随安装包附带（`THIRD_PARTY_NOTICES.md`）。

PikPak 是其所有者的商标。本项目仅供个人学习与使用。
