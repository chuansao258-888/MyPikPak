# MyPikPak

[English](README.md)

MyPikPak 是非官方的 [PikPak](https://mypikpak.com) Windows 桌面客户端。这是用 Rust 重写的版本：Rust 核心，Tauri 2 桌面壳，React 网页界面。本项目与 PikPak 官方没有关联，也未获其认可。

## 功能

- **文件**
  - 浏览文件夹，以及「最近添加」和「已加星标」。
  - 打开文件夹时先读本地索引，再与服务器核对。
  - 网格/列表视图按文件夹分别记住。
  - 支持新建文件夹，以及重命名、星标、移动、复制。
  - 可用 Shift / Ctrl 多选。
- **搜索**：在本地建立网盘索引，搜索很快，可按类别筛选。
- **回收站**：列表、还原、彻底删除、清空。
- **传输**：上传和下载都有队列，可暂停、继续、重试。
- **云下载**：添加磁力或 URL 任务，查看进度并管理。
- **分享**：创建、修改、撤销分享链接，打开并转存别人的分享。
- **压缩包**：预览压缩包内容，在云端解压。
- **媒体**
  - 内置视频/音频播放器（libmpv），支持续播、切换清晰度、字幕和胶片条。
  - 另有图片查看器和文本阅读器。
- **账号**：侧栏显示存储用量，另有账号与安全摘要，以及设置页。

上述各项 PikPak 操作都登记在 [`specs/providers/pikpak/catalog.json`](specs/providers/pikpak/catalog.json) 中，经真实服务验证后才会启用。

## 截图

| 文件（网格） | 文件（列表） |
|---|---|
| ![文件网格](assets/readme/files-grid.jpg) | ![文件列表](assets/readme/files-list.jpg) |
| **右键菜单与选择栏** | **最近添加** |
| ![右键菜单](assets/readme/context-menu.jpg) | ![最近添加](assets/readme/recent.jpg) |
| **搜索** | **传输** |
| ![搜索](assets/readme/search.jpg) | ![传输](assets/readme/transfers.jpg) |
| **回收站** | **我的分享** |
| ![回收站](assets/readme/trash.jpg) | ![我的分享](assets/readme/shares.jpg) |
| **云下载** | **详细信息** |
| ![云下载](assets/readme/cloud-create.jpg) | ![详细信息](assets/readme/details.jpg) |

截图使用界面预览中的演示数据，不是真实账号。

## 架构

```mermaid
flowchart LR
  subgraph UI["ui/ — React（WebView2）"]
    Pages["页面：文件、搜索、回收站、传输、分享、云下载、播放器"]
  end
  subgraph Host["crates/desktop — Tauri 2 宿主"]
    IPC["类型化 IPC 命令与事件（tauri-specta）"]
    Win["窗口管理、查看器显示时机、单实例"]
    Mpv["libmpv 播放器（硬件解码）"]
  end
  subgraph Core["crates/core — 业务服务（不做 I/O）"]
    Svc["drive · search · trash · transfer · playback · share · cloud · account"]
    Ports["端口（trait）"]
  end
  Provider["crates/provider-pikpak — PikPak HTTP 接口"]
  Store["crates/storage-sqlite — 本地索引、FTS5、缓存"]
  OS["系统：凭据存储、文件系统"]
  Pages <--> IPC
  IPC --> Svc
  Win --- Mpv
  Svc --> Ports
  Ports --> Provider
  Ports --> Store
  Ports --> OS
```

- **本地优先**
  - 网盘内容镜像到 SQLite。打开文件夹、「最近添加」「已加星标」和搜索都先从本地立即给出结果，再在后台与服务器核对。
  - 自己做的修改直接写入本地索引，不用等同步。
- **核心不做 I/O**
  - 网络、数据库和系统访问都经过端口。所以业务规则可以用离线的 `provider-fake` 测试。
  - 发布构建在编译时排除模拟服务，有测试保证这一点。
- **类型化 IPC**
  - TypeScript 绑定由 Rust 的命令 DTO 生成。
  - 每个窗口只能调用其 capability 文件允许的命令。
- **PikPak 接口逐项启用**
  - 每个 PikPak 操作要先经真实服务验证（[`catalog.json`](specs/providers/pikpak/catalog.json)）才会启用。

## 数据

| 指标 | 结果 | 来源 |
|---|---|---|
| 搜索，1–2 个字 | 约 175 ms | 实测，约 105 万条索引 |
| 搜索，3 个字及以上 | FTS5 trigram 索引，按游标分页 | 代码 |
| 建索引 | 每 500 条约 1.8 s（瓶颈在服务端），约 12 分钟建 20 万条；重启后从断点继续 | 实测，28 TB 账号 |
| 打开已缓存的文件夹 | 本地约 14 ms 给出结果，随后与服务器核对 | 实测 |
| 视频从点击到首帧 | 通常 0.8–1.5 s，窗口与画面同时出现 | 实测 13 次 |
| 安装包大小 | NSIS 安装包 37 MB（含 libmpv） | 发布构建 |
| 自动化测试 | Rust 1 414 · 界面单元测试 486 · 端到端 237 | `cargo test`、Vitest、Playwright |
| 视觉回归 | 91 个画面逐像素比对 | 无头截图门禁 |

## 与官方客户端对比

对比对象是官方 Windows 客户端 2.16.1（Electron）。官方一栏的行为来自对其安装包的静态分析或实测。

| 方面 | 官方 2.16.1 | MyPikPak |
|---|---|---|
| 运行时 | Electron，自带 Chromium 和 Node.js，安装后 427 MB | Rust + 系统 WebView2，安装后约 130 MB（其中 libmpv 播放库占 98 MB） |
| 搜索 | 扫描本地 IndexedDB | SQLite FTS5 trigram 索引，外加名称覆盖索引；约 100 万条时约 175 ms |
| 建本地索引 | 全量同步中断后要从头开始 | 每页提交，重启后继续；一条坏数据只跳过这一条，不会让整页失败 |
| 自己的修改 | 等下一次同步才出现 | 直接写入本地索引 |
| 缩略图 | 用浏览器 HTTP 缓存；签名地址每次列表都会变，所以会重复下载 | 按文件 id 和修改时间做持久磁盘缓存 |
| 打开视频 | — | 窗口和首帧画面同时出现；起播慢时，被点的文件上显示加载圈；每次打开最多 15 s 超时 |
| 崩溃上报与遥测 | 内置 Sentry 崩溃上报 | 没有任何遥测或崩溃上报 |
| 源代码 | 闭源 | 开源（GPL-2.0-or-later） |

官方仍然更好的地方：

- **下载**：官方使用迅雷 P2SP/DCDN 下载 SDK，源站限速时可能更快。MyPikPak 用分段 HTTP Range 下载，支持断点续传。
- **更新**：MyPikPak 还没有自动更新。

## 运行要求

- Windows 10 或 11（x64），需要 Microsoft Edge WebView2 运行时（Windows 11 已自带）。
- 从源码构建还需要：
  - 支持 edition 2024 的稳定版 Rust；
  - Node.js 24；
  - Tauri CLI（`cargo install tauri-cli --version "^2"`）。

## 开发

```powershell
npm --prefix ui ci
$env:TAURI_APP_PATH = (Resolve-Path crates/desktop).Path
$env:TAURI_FRONTEND_PATH = (Resolve-Path ui).Path
cargo tauri dev
```

调试构建以 **MyPikPak Dev**（`com.mypikpak.dev`）运行，使用独立的数据目录。

- 默认使用离线的模拟服务。
- 要连接真实服务，先设置环境变量 `MYPIKPAK_REAL_PORTS=1`，再运行 `cargo tauri dev`。
- 发布构建不包含模拟服务。

只开发界面时，可以运行 `npm --prefix ui run dev:preview`，在浏览器里用合成数据预览界面。

### 检查

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix ui run typecheck
npm --prefix ui run test
npm --prefix ui run test:e2e
```

## 发布构建

1. 提取固定版本的 `libmpv-2.dll`。脚本会校验压缩包和 DLL 的哈希，与 `scripts/vendor-libmpv.ps1` 和 `crates/desktop/src/platform/mpv/lib.rs` 中登记的值比对：

   ```powershell
   pwsh -File scripts/vendor-libmpv.ps1 -Archive <mpv-dev-lgpl-7z-路径>
   ```

2. 构建安装包：

   ```powershell
   pwsh -File scripts/build-release.ps1
   ```

   NSIS 安装包输出到 `target/release/bundle/nsis/`。它按当前用户安装，不需要管理员权限。

发布版名为 **MyPikPak**（`com.mypikpak.client.v2`）。数据和登录信息保存在 `%APPDATA%\com.mypikpak.client.v2`，与开发构建分开。安装后需要登录一次。

## 目录结构

| 路径 | 内容 |
|---|---|
| `crates/domain` | 共享的领域类型 |
| `crates/core` | 服务、端口和业务规则 |
| `crates/storage-sqlite` | 本地数据库和索引 |
| `crates/provider-pikpak` | PikPak 接口实现 |
| `crates/provider-fake` | 供测试和调试构建使用的离线模拟服务 |
| `crates/desktop` | Tauri 宿主、IPC 命令、窗口、libmpv 集成 |
| `ui/` | React 界面，以及单元测试和 Playwright 测试 |
| `specs/` | 上游接口和 IPC 契约、可重放样例 |

## 历史与许可证

上一版 Electron 客户端保存在 Git 提交 `63aa6fc`。Rust 版使用独立的空数据存储，需要重新登录。

[DESIGN.md](DESIGN.md) 是视觉风格规范。另参见[工程标准](ENGINEERING_STANDARDS.md)和 [GPL-2.0-or-later 许可证](LICENSE)。第三方声明随安装包附带（`THIRD_PARTY_NOTICES.md`）。
