<img src="assets/readme/hero-zh.webp" width="100%" alt="百万文件，秒开秒搜。把 PikPak 云盘变成影库的第三方 Windows 客户端 MyPikPak">

<div align="center">

<a href="https://github.com/chuansao258-888/MyPikPak/releases/latest"><img src="assets/readme/download-zh.png" width="250" alt="下载 Windows 版"></a>

Windows 10 / 11，免费，开源

[更新日志](CHANGELOG.zh-CN.md) | [English](README.md)

<img src="assets/readme/demo.webp" width="100%" alt="演示：打开文件夹，搜索，一键刮削，打开作品">

</div>

<br>

## 一帧电影的时间，够搜十次

<img src="assets/readme/speed-zh.webp" width="100%" alt="以一帧电影 42 毫秒为尺：搜索、打开文件夹、打开影库、筛选的用时">

用到的技术：SQLite WAL、FTS5 全文索引、trigram 分词、覆盖索引、增量同步、索引分代热切换、读写分离、键集分页、两级 LRU 缓存、虚拟列表、乐观更新、D3D11 硬件解码。

| 操作 | 数据规模 | p50 | p95 |
|---|---|--:|--:|
| 打开文件夹 | 100 万个文件 | 1.0 ms | 1.3 ms |
| 搜索，命中约 200 个 | 100 万个文件 | 1.2 ms | 2.6 ms |
| 搜索，命中约 50 万个 | 100 万个文件 | 3.7 ms | 5.4 ms |
| 搜索，命中约 1 万个 | 100 万个文件 | 24 ms | 26 ms |
| 搜索，1 到 2 个字 | 100 万个文件 | 1–43 ms | — |
| 打开影库 | 2 万部影片 | 0.7 ms | 2.6 ms |
| 按演员筛选 | 2 万部影片 | 14 ms | 16 ms |
| 查找重复文件 | 100 万个文件 | 1.7 s | — |

<sub>上图取常见用时。release 构建，8 核笔记本，16 GB 内存，NVMe。本地查询耗时，不含渲染。复现：`$env:MYPK_PERF_ROWS=1000000; node tools/ci/perf-lane.mjs`</sub>

<br>

## 敲下回车，结果已经在了

<img src="assets/readme/search.webp" width="100%" alt="搜索 yhy 的结果">

番号少打一横也找得到：搜 `yhy024`，出来的就是 `YHY-024`。

<br>

## 番号进去，片名和封面出来

<img src="assets/readme/scrape.webp" width="100%" alt="左边是文件名，右边是整理好的作品页">

资料、封面、演员、中文字幕自动找齐。写入云盘前，每一部都先给你看。

<br>

## 像逛片库一样找片

<img src="assets/readme/library.webp" width="100%" alt="影片封面墙">

按演员、系列、厂商、标签挑片，从上次停下的地方接着看。

<br>

## 几百个文件，一次整理好

<img src="assets/readme/tidy.webp" width="100%" alt="批量重命名，左边设规则，右边看结果">

批量改名，先看结果再动手。同一部片的视频和图片自动归到一起。从 100 万个文件里找出重复的，约 **1.7 秒**。

<br>

## 和官方版比

| | PikPak 官方版 2.16.1 | MyPikPak |
|---|---|---|
| 安装后大小 | 446 MB | **160 MB** |
| 找片 | 翻文件夹，看文件名 | **看封面，按演员、系列、标签找** |
| 资料和封面 | 自己整理 | **自动刮削** |
| 改名 | 一个一个改 | **一次改几百个** |
| 按番号归类 | 手动移动 | **自动归类，可以撤销** |
| 重复文件 | 自己找 | **自动找出** |
| 壁纸 | 固定 | **换成你自己的** |
| 崩溃上报 | 内置 Sentry | **没有** |
| 源码 | 闭源 | **开源** |

<br>

## 三步开始

1. 装好 [PikPak 官方客户端](https://mypikpak.com)，不用登录
2. 安装 [MyPikPak](https://github.com/chuansao258-888/MyPikPak/releases/latest)，登录你的 PikPak 账号
3. 点「影库 › 导入影库文件夹」，选中放影片的文件夹

影片会自动排成一面封面墙。

<br>

<details>
<summary><b>还能做什么</b></summary>

- 下载磁力、电驴、迅雷、FTP、HTTP(S) 链接和种子，复制后弹出小窗，先看内容再保存
- 一次拖入几百个文件夹上传，重启后接着传
- 硬件解码播放，支持外挂字幕，断线后从原位置重连
- 没有字幕的影片，用本机 AI 边看边翻译
- 在线预览和解压压缩包，文件夹与 `.tar` 互转
- 无码作品直接查官网：东京热、一本道、加勒比、天然素人、Pacopacomama
- 生成 Kodi 可读的 NFO

</details>

<details>
<summary><b>命令行</b></summary>

`mypikpak` 可以在终端、脚本或 AI 工具里控制 MyPikPak，不打开窗口；应用未运行时会在后台启动，空闲后自动退出。

默认关闭，在 **设置 → 基本 → 允许命令行控制** 开启。

```powershell
mypikpak status
mypikpak ls /
mypikpak search movie
mypikpak upload ./film.mkv --to /Videos --wait
mypikpak download /Videos/film.mkv
```

加 `--json` 可在 stdout 输出 JSON。
运行 `mypikpak --help` 查看全部命令和参数。
`mypikpak help --json` 列出命令、参数、上限和退出码。

交给助手时按这个顺序：
1. 先查看（`status`、`find`、`ls`、`library works`）。
2. 每次写入先加 `--dry-run`。
3. 把将要发生的改动给用户看。
4. 再写入；会询问的命令加上 `--yes`。

密码只从标准输入读入（`--password-stdin`、`--passcode-stdin`），不能写在参数值里。
`--from <file>` 或 `--from -` 按行读取条目。

</details>

<details>
<summary><b>常见问题</b></summary>

**这是官方客户端吗？** 不是，是独立的第三方开源项目。

**为什么要先装官方客户端？** 连接 PikPak 需要的参数从它那里读取。两者可以同时使用。

**会上传我的数据吗？** 没有统计，也没有崩溃上报。只有用到刮削、字幕或链接预览时，才会访问对应的网站。

**会不会误删文件？** 替换和清理的文件都进回收站，可以找回。

**数据存在哪里？** 登录信息在 Windows 凭据管理器，片单和索引在 `%APPDATA%\com.mypikpak.client.v2`。

**怎么更新？** 下载新的安装包，直接覆盖安装。

</details>

<details>
<summary><b>从源码构建</b></summary>

Rust stable（edition 2024）、Node.js 24、`cargo install tauri-cli --version "^2"`

```powershell
npm --prefix ui ci
npm --prefix ui run dev:preview          # 浏览器里的演示，不需要账号

$env:TAURI_APP_PATH = (Resolve-Path crates/desktop).Path
$env:TAURI_FRONTEND_PATH = (Resolve-Path ui).Path
cargo tauri dev                          # 桌面应用，默认离线演示；MYPIKPAK_REAL_PORTS=1 连接真实服务
```

```powershell
# 打安装包，输出在 target/release/bundle/nsis
gh release download deps-libmpv-20261224 -R chuansao258-888/MyPikPak -p "*.7z"
pwsh -File scripts/vendor-libmpv.ps1 -Archive (Get-Item mpv-dev-lgpl-*.7z).FullName
npm --prefix ui run build
pwsh -File scripts/build-release.ps1
```

</details>

<br>

<sub>[GPL-2.0-or-later](LICENSE) 开源。第三方项目，与 PikPak 官方无关，仅供个人学习与使用。PikPak 是其所有者的商标。<br>图中的影片、人名和厂商均为虚构，照片来自 [Unsplash](https://unsplash.com)（经 Picsum）。</sub>
