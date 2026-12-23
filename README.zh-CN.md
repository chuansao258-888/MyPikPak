<div align="center">

# MyPikPak

**快速、本地优先的 PikPak Windows 客户端，还能按你自己的方式整理片库**

![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4)
![Rust](https://img.shields.io/badge/Rust-Tauri%202-B7410E)
![License](https://img.shields.io/badge/license-GPL--2.0--or--later-blue)

[English](README.md) · [影库与片单](#影库与片单在云盘之上建你自己的片库) · [性能](#性能) · [下载](#下载与安装) · [更新日志](CHANGELOG.zh-CN.md)

</div>

![纪录片合集的海报墙](assets/readme/collections-wall.webp)

> MyPikPak 是第三方开源客户端，与 PikPak 官方没有关联。
>
> **仍在早期开发中。** MyPikPak 目前处于早期开发阶段，可能存在 bug。

## 影库与片单：在云盘之上建你自己的片库

云盘文件夹反映的是文件当初怎么上传的；**影库**让你按作品、演员、系列、厂商、标签和自定义片单来浏览与筛选，云端不需要存多份视频。

- **只读本地索引即刻发现作品。** 指定一个或多个云盘文件夹作为影库根目录，MyPikPak 直接从本地 SQLite 索引识别出全部作品（零网络扫描）；文件夹在根内改名或移动后元数据依然保留。
- **官方元数据刮削与 Kodi NFO 写回。** 刮削官方元数据、演员头像与无水印高清横版封面，先在页内预览「只增不删」的变更，确认后再把 `movie.nfo` 和 `fanart.jpg` 写回作品所在云盘文件夹（替换旧文件只移入回收站，绝不永久删除）；已有 `movie.nfo` 会自动后台导入。也能识别无码作品（1pondo、10musume、Pacopacomama、Caribbeancom、Tokyo-Hot 走官网，HEYZO 和 FC2 走 JavDB），刮削时还可以下载番号完全匹配的中文字幕。
- **多维度浏览与标签管理。** 在「作品 / 演员 / 系列 / 厂商 / 标签 / 片单」分段间自由切换，支持多演员、多标签 AND 组合筛选与实时计数；作品页元数据区每一项都可直接点击跳转；支持单部、批量与全局标签重命名、合并和删除。
- **两栏作品页与一键续播。** 文件夹自动呈现为作品，左栏封面、右栏元数据与操作、下方紧接带配对字幕与观看进度的剧集列表，一屏即可看全。
- **自定义片单与本地固定。** 保留原多层级手动片单（合集）树、跨目录导入与拖拽整理，以及侧栏与目录顶部的「已固定」快捷入口。

![作品页：剧集、续播位置与剧照](assets/readme/collections-work.webp)

## 性能

MyPikPak 在本地 SQLite 中保存一份云盘索引。每个页面先读本地，再在后台向 PikPak 刷新。即使有几十万个文件，打开也是即时的。

| 你做的事 | 需要多久 |
|---|---|
| 打开文件夹、最近添加、已加星标 | 约 14 ms（读本地索引），随后静默刷新 |
| 启动后任意页面出现第一批内容 | 100 万条索引下 300 ms 以内，索引重建期间也一样 |
| 输入 1–2 个字搜索 | 在约 100 万个文件中约 175 ms（SQLite FTS5 + 三元组索引） |
| 一次暂停、继续或重试 1,344 个下载 | 100 ms 以内，作为一次数据库事务写入 |
| 点击下载、暂停、删除 | 界面在同一帧更新，耗时的工作交给后台 |
| 安装 | 安装包约 40 MB，安装后约 130 MB（其中 98 MB 是 `libmpv` 播放器） |

为什么快：

- **先本地，后网络。** 每个页面先显示本地数据或上次保存的快照，再在后台安静地核对；只有本地什么都没有时才显示加载状态。
- **你的操作优先。** 索引构建以小批量进行，随时给你正在做的事让路；中断的索引构建会从中断处继续。
- **大列表依然流畅。** 列表和网格都是虚拟化的，文件夹封面只在可见时加载，后台传输不会让你正在看的页面重新渲染。
- **缩略图会留下来。** 缩略图按文件和修改时间缓存在磁盘和内存中，不会因为 PikPak 更换链接而重新下载。
- **页面不闪。** 启动后空闲时预先加载页面代码和各页上次的快照，第一次打开页面就直接有内容。

![在大型文件库中搜索](assets/readme/search.webp)

## 其他常用功能

- **文件：** 网格与列表视图，鼠标或键盘多选，右键菜单，详情（含文件夹总大小），批量重命名，重复文件查找。
- **影音：** 硬件解码的 `libmpv` 播放器（多连接串流），图片查看器，带续播的播放历史。
- **传输：** 分段下载与断点续传，拖拽上传，悬浮进度球，云下载（离线下载），压缩包预览与解压。
- **分享：** 创建和管理分享。复制 PikPak 分享链接后切回应用会自动弹出提示；复制磁力、电驴（ed2k）、迅雷（`thunder://`）、FTP 下载链接会立即弹出提示，最小化时也会弹出小窗，并可预览名称、大小和封面（可关闭）；云下载还支持 HTTP(S) 链接和 `.torrent` 种子文件；可选接管浏览器的 `magnet:` 链接，点击后弹出同样的小窗。
- **登录与网络：** 多种登录方式，凭据保存在 Windows 凭据管理器，支持系统、HTTP、SOCKS5 代理。
- **隐私：** 没有遥测，没有崩溃上报。除 PikPak 外，客户端只会访问你所用功能对应的元数据、字幕和链接预览站点（链接预览可关闭）。反馈问题时，可在 设置 › 关于与更新 › 导出诊断包，把脱敏后的日志放到桌面文件夹。

<sub>截图使用演示账号，作品名均为虚构。照片来自 [Unsplash](https://unsplash.com)（经 Picsum 获取），按 Unsplash 许可使用。</sub>

## 与官方客户端对比

对比对象为官方 Windows 客户端 2.16.1。官方的每一项行为都来自其安装包或实测。

| | 官方 2.16.1 | MyPikPak |
|---|---|---|
| 技术栈 | Electron（自带 Chromium + Node.js） | Rust + 系统 WebView2 |
| 安装后大小 | 约 427 MB | 约 130 MB |
| 自己整理 | 只有云盘文件夹 | 影库（元数据、刮削、标签、演员/系列/厂商）、片单与固定 |
| 搜索 | 扫描本地 IndexedDB | SQLite FTS5 + 三元组全文索引 |
| 本地索引中断后 | 从头再来 | 从中断处继续 |
| 缩略图 | 链接更换后重新下载 | 磁盘 + 内存缓存 |
| 遥测 | 内置 Sentry 崩溃上报 | 无 |
| 源码 | 闭源 | 开源（GPL-2.0-or-later） |

**官方仍然领先的地方**
- **下载。** 官方使用迅雷 P2SP/DCDN 下载 SDK，在服务器限速时可能更快。MyPikPak 使用支持断点续传的分段 HTTP 下载。
- **更新。** MyPikPak 暂不支持自动更新。

## 下载与安装

1. 先安装 [PikPak 官方 Windows 客户端](https://mypikpak.com)。只需安装，不必登录。
2. 从 [Releases](https://github.com/chuansao258-888/MyPikPak/releases) 下载 `MyPikPak_x.y.z_x64-setup.exe`。
3. 运行安装程序。它只为当前用户安装，不需要管理员权限。
4. 打开 MyPikPak，用你的 PikPak 账号登录。

**系统要求：** Windows 10 或 11（64 位）、Microsoft Edge WebView2 运行时、PikPak 官方 Windows 客户端。Windows 11 自带 WebView2；Windows 10 如缺少请从微软官网安装。

## 常见问题

**这是官方客户端吗？**
不是。MyPikPak 是独立的开源项目，你用自己的 PikPak 账号登录。

**我的数据在哪里？**
本地数据库、缓存、合集和设置在 `%APPDATA%\com.mypikpak.client.v2`；登录凭据在 Windows 凭据管理器中。卸载后删除该文件夹即可清除全部本地数据。

**合集会保存到 PikPak 吗？**
不会。合集和固定只存在这台电脑上。想保留的话，请备份上面的数据文件夹。

**会上传使用数据吗？**
不会。客户端只与 PikPak 的服务器通信，没有统计，也没有崩溃上报。

**为什么需要安装官方客户端？**
连接 PikPak 需要一组客户端参数。MyPikPak 不内置这些参数，而是在启动时从你电脑上的官方客户端读取，并保存在本地数据文件夹中。

**可以和官方客户端同时使用吗？**
可以，两者互不影响。

## 从源码构建

<details>
<summary>开发者说明（点击展开）</summary>

**前置条件：** stable Rust（edition 2024）、Node.js 24、Tauri CLI（`cargo install tauri-cli --version "^2"`）。

**开发运行**

```powershell
npm --prefix ui ci
$env:TAURI_APP_PATH = (Resolve-Path crates/desktop).Path
$env:TAURI_FRONTEND_PATH = (Resolve-Path ui).Path
cargo tauri dev
```

Debug 构建以 **MyPikPak Dev**（`com.mypikpak.dev`）运行，默认使用离线的模拟数据源。设置 `MYPIKPAK_REAL_PORTS=1` 可连接真实服务。只想在浏览器里用合成数据开发界面，运行 `npm --prefix ui run dev:preview`。

**检查**

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix ui run typecheck
npm --prefix ui run test
npm --prefix ui run test:e2e
```

自动化测试：1,400+ 个 Rust 测试、1,085 个界面单元测试、453 个端到端测试，另有约 100 个界面逐像素比对。

**构建安装包**

```powershell
pwsh -File scripts/vendor-libmpv.ps1 -Archive <path-to-mpv-dev-lgpl-7z>   # 解压并校验固定版本的 libmpv
pwsh -File scripts/build-release.ps1                                     # 输出到 target/release/bundle/nsis/*.exe
```

**架构**

```mermaid
flowchart LR
  UI["ui/ — React（WebView2）"] <--> IPC["crates/desktop — Tauri 宿主、类型化 IPC、libmpv"]
  IPC --> Core["crates/core — 业务服务（无 I/O）"]
  Core --> Provider["provider-pikpak — PikPak HTTP"]
  Core --> Store["storage-sqlite — 本地索引 / FTS5 / 缓存"]
  Core --> OS["系统：凭据、文件"]
```

- **核心无 I/O。** 核心只通过端口访问网络、数据库和系统，因此可以用离线的 `provider-fake` 测试；正式版在编译时就排除了模拟数据源。
- **生成的、受限的 IPC。** TypeScript 绑定由 Rust DTO 生成，每个窗口只能调用允许它调用的命令。
- **只启用已验证的操作。** 每个 PikPak 操作在对真实服务验证之前都保持关闭（[`catalog.json`](specs/providers/pikpak/catalog.json)）。

| 路径 | 内容 |
|---|---|
| `crates/domain` | 共享领域类型 |
| `crates/core` | 服务、端口与业务规则 |
| `crates/storage-sqlite` | 本地数据库、迁移与搜索索引 |
| `crates/provider-pikpak` | PikPak API 数据源 |
| `crates/provider-fake` | 测试与 Debug 构建用的离线数据源 |
| `crates/desktop` | Tauri 宿主、IPC、窗口、libmpv |
| `ui/` | React 界面、单元测试与端到端测试 |

另见：[视觉规范](DESIGN.md) · [工程规范](ENGINEERING_STANDARDS.md)

</details>

## 许可证

[GPL-2.0-or-later](LICENSE)。第三方组件的声明随安装包附带（`THIRD_PARTY_NOTICES.md`）。

PikPak 是其所有者的商标。本项目仅供个人学习与使用。
