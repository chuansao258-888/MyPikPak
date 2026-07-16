# MyPikPak

[English](README.md) | [简体中文](README.zh-CN.md)

MyPikPak 是一款使用 Electron 和 Node.js 构建的非官方 PikPak Windows
桌面客户端，提供面向桌面使用场景的云端文件管理、传输、分享以及原生图片和视频查看功能。

> [!IMPORTANT]
> 本项目与 PikPak 官方没有隶属、合作或背书关系。项目使用的非官方服务 API
> 可能随时发生变化，且不保证提前通知。

## 下载

[下载适用于 Windows x64 的 PikPak Desktop v0.1.0](https://github.com/chuansao258-888/MyPikPak/releases/download/v0.1.0/PikPak.Setup.0.1.0.exe)

你也可以查看 [v0.1.0 发布说明](https://github.com/chuansao258-888/MyPikPak/releases/tag/v0.1.0)
或完整的[更新日志](CHANGELOG.md)。

- 支持系统：Windows 10/11 x64。
- 安装方式：按用户安装的 NSIS 安装包，支持选择安装目录。
- SHA-256：`036615E59E6EE8C15276A3883A9B8E9269FB4728E2ABBF5AC3FDA3D82EF68654`。
- 安装包尚未进行代码签名。Windows SmartScreen 可能显示“未知发布者”警告，运行前请核对校验值。
- 当前需要从 GitHub Releases 手动下载安装更新。

## 功能

### 账户与登录

- 支持使用手机号、电子邮箱或用户名进行密码登录。
- 提供 Google、Facebook 和 Apple OAuth 登录入口，以及二维码/设备码登录。
- 支持本地会话持久化、受限的验证码处理以及账户安全的会话替换。

### 云端文件与分享

- 浏览带分页的文件夹，并支持可折叠面包屑、排序和文件夹优先显示。
- 搜索完整账户索引，查看最近添加、已加星标、回收站、播放历史和我的分享。
- 支持新建、重命名、移动、复制、加星标、还原、永久删除、下载及分享文件或文件夹。
- 支持打开分享链接、转存分享内容、创建分享以及删除自己创建的分享。
- 支持在文件浏览器中置顶文件夹；存在 `My Pack` 和 `Pack From Shared` 时会优先显示。

### 云下载与传输

- 支持通过兼容链接、磁力链接和本地 Torrent 文件创建云下载任务，也支持有数量限制的多链接批量创建。
- 支持一次选择多个文件上传，或上传包含嵌套目录和空目录的完整文件夹树。
- 支持暂停、继续、重试、取消传输，以及清理符合条件的本地传输记录。
- 提供统一主题的传输中心，用于查看云下载、本地上传和已完成传输记录。

### 图片与视频查看器

- 支持使用居中缩略图、键盘和鼠标在媒体列表中导航，并复用受限数量的图片资源。
- 支持图片缩放、拖动、旋转和全屏查看，切换相邻图片时不会每次都重新获取资源。
- 通过内置的原生 libmpv 集成播放视频，支持清晰度、进度、音量、倍速、全屏和播放结束行为控制。
- 支持加载本地或云端字幕、选择字幕和音轨、调整字幕与音频延迟，以及控制硬件加速。

### 桌面体验

- 第一方窗口统一支持深色、浅色和跟随系统主题。
- 提供参考官方客户端的导航、星标标识、存储空间/VIP 状态、设置页面和无边框媒体体验。
- 身份验证、文件系统访问、API 调用、传输和播放器控制均由 Electron 主进程持有，
  并通过受限的 preload 桥接接口暴露给页面。

## 验证状态

`v0.1.0` 源码在发布前通过了 421 项 Node/Electron 自动化测试、原生播放器检查、
渲染器冒烟探测以及打包后运行时/SQLite 验证。

开发期间已使用真实账户验证 Google 登录。Facebook、Apple、二维码以及密码/验证码登录
具备请求、回调、取消和会话安全契约测试，也记录了用户验收结果；但本版本不声称这些路径
均已由项目方独立重复执行真实端到端验证。

自动化测试和本地验收不等同于安全审计。请勿在 Issue、日志或截图中发布账户凭据、令牌、
设备标识、签名 URL 或服务提供方响应。

## 已知限制

- PikPak 可能在不保持兼容的情况下更改非官方接口、验证码规则或第三方登录行为。
- 当前版本仅支持 Windows x64，且尚未进行代码签名。
- 暂不支持自动更新，需要手动安装新版本。
- 真实账户行为可能因账户区域、订阅状态、服务端功能开关和媒体可用性而不同。

## 仓库结构

```text
electron/                  当前使用的 Electron 应用
electron/main/             窗口生命周期、协议与 IPC 路由
electron/preload/          受限的渲染进程桥接层
electron/renderer/         HTML、CSS 和 JavaScript 用户界面
electron/services/         API、身份验证、持久化、播放器和传输服务
electron/test/             Node/Electron 回归测试套件
```

历史 Qt 客户端不是当前产品，运行或打包 Electron 应用不需要它。

## 开发

### 环境要求

- Windows 10/11 x64。
- Node.js 22.12 或更高版本，以及 npm。
- `node-gyp` 支持的 Python 版本。
- 安装带有 **Desktop development with C++** 工作负载和 Windows SDK 的
  Visual Studio 2022 Build Tools。
- Windows `tar`；首次构建时还需要能够访问 npm、Electron headers 和固定版本的
  libmpv 发布资产。

### 安装依赖并运行

```powershell
cd electron
npm ci
npm run prepare:mpv
npm start
```

`prepare:mpv` 会先验证上游压缩包和解压后 `libmpv-2.dll` 的 SHA-256，
然后再构建原生扩展。生成的第三方二进制文件不会被 Git 跟踪。

`npm start` 是源码客户端唯一支持的启动入口。它会探测 `better-sqlite3` 的
Electron ABI，仅在需要时重建，通过本检出的 Electron 运行时启动，并在客户端退出后
恢复 Node ABI。源码验证不得启动打包目录中的 `PikPak.exe`。

### 测试

```powershell
cd electron
npm test
npm run smoke -- --page=login --probe
npm run smoke -- --page=media-viewer --probe
```

真实账户验证工具与默认测试套件相互独立。`npm test` 会先确保 Node ABI；smoke 会在
Electron 下执行真实的内存 SQLite 查询，并在退出后恢复 Node ABI。切勿提交或粘贴包含
真实凭据的环境变量覆盖值。

### 打包

```powershell
cd electron
npm run pack
npm run dist
```

两个命令都会准备 libmpv、为 Electron 重新构建原生依赖、验证打包后的运行时，
并恢复本地 Node ABI。正式发布时还应从干净的检出目录构建，避免被忽略的本地二进制文件
掩盖源代码中缺少的输入。

内置 libmpv 组件使用固定哈希。其来源、哈希、许可证和已知来源限制记录在
[`electron/third_party_notices/mpv/SOURCE.txt`](electron/third_party_notices/mpv/SOURCE.txt)。

### 可选环境变量覆盖

正常使用不需要设置环境变量。以下开发覆盖值不得在提交的文件或公开报告中包含真实信息。

| 变量 | 用途 | 仅用于真实账户测试 |
| --- | --- | --- |
| `PIKPAK_CLIENT_VERSION` | API 客户端版本覆盖 | 否 |
| `PIKPAK_PACKAGE_NAME` | API 包名覆盖 | 否 |
| `PIKPAK_OAUTH_CLIENT_ID` | 桌面 OAuth 客户端 ID 覆盖 | 否 |
| `PIKPAK_OAUTH_REDIRECT_URI` | 第三方登录回调地址覆盖 | 否 |
| `PIKPAK_SHIELD_CAPTCHA_TIMESTAMP` | Shield 兼容元数据覆盖 | 否 |
| `PIKPAK_ELECTRON_DATA_DIR` | Electron 本地数据目录覆盖 | 否 |
| `PIKPAK_SMOKE_DIR` | 冒烟测试工作目录 | 否 |
| `PIKPAK_SMOKE_LOG` | 冒烟测试日志输出位置 | 否 |
| `PIKPAK_USERNAME` | 真实账户验证使用的账户 | 是 |
| `PIKPAK_PASSWORD` | 真实账户验证使用的密码 | 是 |
| `PIKPAK_DEVICE_ID` | 真实账户验证可使用的固定设备 ID | 是 |

## 许可证

MyPikPak 使用 [GNU General Public License v2.0 或更高版本](LICENSE)发布。
第三方组件保留各自的声明和许可证条款，相关内容位于
`electron/third_party_notices/` 和打包产物的 `licenses/` 目录中。

本软件不提供任何形式的担保。请仅将其用于你有权访问的账户和数据。
