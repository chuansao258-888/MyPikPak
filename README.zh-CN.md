<div align="center">

# MyPikPak

**轻量、本地优先的 PikPak Windows 客户端**

本地索引 · 全文搜索 · 合集与固定 · 内置播放器 · 无遥测 · 开源

![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4)
![Rust](https://img.shields.io/badge/Rust-Tauri%202-B7410E)
![License](https://img.shields.io/badge/license-GPL--2.0--or--later-blue)

[English](README.md) · [下载](#下载与安装) · [功能](#功能一览) · [对比官方](#与官方客户端对比) · [常见问题](#常见问题) · [更新日志](CHANGELOG.zh-CN.md)

![MyPikPak](assets/readme/files-grid.jpg)

</div>

> MyPikPak 是第三方开源客户端，与 PikPak 官方没有关联。

## 特点

**⚡ 本地优先与超大目录优化**
网盘目录保存在本地数据库里。打开文件夹、「最近添加」或「已加星标」时，先直接显示本地结果（约 14 ms），再在后台和服务器核对（30 秒目录冷却 + 前台优先调度 QoS，浏览时后台建索引自动让路）。超大目录采用覆盖索引、视口懒加载封面、本地分页与大列表虚拟化。

**🗂️ 本地多级合集与固定**
支持将任意文件/文件夹归入本地多级合集树，或固定到侧边栏与目录顶部——纯本地索引零云盘写入，自动同步重命名/移动/删除，并严格区分「移出合集（支持撤销）」与「删除云盘原文件」。

**🧲 剪贴板智能识别与悬浮球**
复制 PikPak 分享链接或磁力链接（含混在整段文字中）切回窗口自动弹窗预览；支持注册 Windows `magnet:` 浏览器协议一键唤起。右下角悬浮球支持完整滚动列表、实时百分比、多选删除与全部清除。

**🔍 全文搜索**
内置全文索引。约 105 万个文件里搜一两个字，约 175 ms 出结果；三个字以上用专门的三元组索引，还能按类别筛选。建索引中途中断后会接着建，不用从头再来。

**🎬 内置播放器**
基于 libmpv，支持硬件解码、续播、切换清晰度、字幕、胶片条、音视频 60 秒短缓存与看图后台预解码。

**🪶 体积小**
安装包 38.9 MB（内置 5 张 WebP 壁纸），安装后约 130 MB（其中 98 MB 是播放器库）。官方 Electron 客户端安装后约 427 MB。

**🔒 没有遥测**
不收集使用数据，也没有崩溃上报。登录凭据保存在 Windows 凭据管理器里。源代码完全公开，你可以自己检查。

## 截图

| 文件（网格） | 文件（列表） |
|---|---|
| ![文件网格](assets/readme/files-grid.jpg) | ![文件列表](assets/readme/files-list.jpg) |
| **悬浮球与多选栏** | **右键菜单** |
| ![悬浮球](assets/readme/floating-bubble.jpg) | ![右键菜单](assets/readme/context-menu.jpg) |
| **搜索** | **传输** |
| ![搜索](assets/readme/search.jpg) | ![传输](assets/readme/transfers.jpg) |
| **回收站** | **我的分享** |
| ![回收站](assets/readme/trash.jpg) | ![我的分享](assets/readme/shares.jpg) |
| **云下载** | **详细信息** |
| ![云下载](assets/readme/cloud-create.jpg) | ![详细信息](assets/readme/details.jpg) |

<sub>截图使用演示数据，不是真实账号。</sub>

## 功能一览

| | |
|---|---|
| **文件管理** | 网格/列表视图（每个文件夹分别记住）。新建文件夹、重命名、星标、固定、移动、复制。支持 Shift/Ctrl 多选和批量操作。 |
| **合集与固定** | 本地多级合集树，支持多选归类弹窗与行内新建；文件/文件夹可固定到侧栏与目录顶部，纯本地索引不修改云盘结构。 |
| **搜索** | 本地全文索引，可按类别筛选。可以直接打开搜到的文件，或跳到它所在的文件夹。 |
| **传输** | 上传和下载队列，支持暂停、继续、重试、断点续传与大列表虚拟化；入队留在当前页并用轻提示与悬浮球展示进度。 |
| **云下载** | 磁力链接与 URL 离线下载，显示实时百分比与不确定态动画；支持剪贴板自动识别预览弹窗、Windows `magnet:` 协议与悬浮球批量管理。 |
| **分享** | 创建分享（可设有效期和密码），也可以修改、撤销；支持打开或剪贴板自动识别他人分享链接并转存。 |
| **压缩包** | 在线预览压缩包内容（大列表虚拟化）并在云端直接解压，关闭后返回来源页面。 |
| **媒体** | 视频/音频播放器（libmpv），支持续播、清晰度、字幕、胶片条、音量调节与 60 秒短缓存；图片查看器支持后台预解码与不打断看图的静默下载/标星；另有文本阅读器。 |
| **回收站** | 还原、彻底删除、清空。 |
| **账号与外观** | 支持多种登录方式（Google、密码、手机验证码、扫码、Apple、Facebook），侧栏显示存储用量，内置 5 张 WebP 壁纸（支持自定义壁纸）及完整设置页。 |

## 与官方客户端对比

对比对象是官方 Windows 客户端 2.16.1。官方一栏的行为来自对其安装包的分析或实测。

| | 官方 2.16.1 | MyPikPak |
|---|---|---|
| 技术栈 | Electron（自带 Chromium + Node.js） | Rust + 系统自带的 WebView2 |
| 安装体积 | 约 427 MB | 约 130 MB（安装包 38.9 MB） |
| 搜索 | 扫描本地 IndexedDB | SQLite FTS5 全文索引；约 100 万个文件里约 175 ms |
| 建本地索引 | 中断后要从头开始 | 断点续建；一条坏数据只跳过那一条 |
| 自己的修改 | 等下一次同步才出现 | 立即写入本地索引 |
| 缩略图 | 签名地址每次都变，所以会重复下载 | 按文件和修改时间缓存在磁盘上 |
| 遥测 | 内置 Sentry 崩溃上报 | 没有 |
| 源代码 | 闭源 | 开源（GPL-2.0-or-later） |

**官方目前更好的地方**
- **下载**：官方用迅雷 P2SP/DCDN 下载 SDK，源站限速时可能更快；MyPikPak 用分段 HTTP 下载，支持断点续传。
- **更新**：MyPikPak 还没有自动更新。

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
