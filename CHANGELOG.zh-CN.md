# 更新日志

MyPikPak（Rust 客户端）的重要变更都记录在这里。格式遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)；版本号与 [GitHub releases](https://github.com/chuansao258-888/MyPikPak/releases) 一致。

English: [CHANGELOG.md](CHANGELOG.md)

## [未发布]

### 新增

- 更多登录方式：邮箱/手机 + 密码、手机验证码、扫码、Facebook 和 Apple——与现有的 Google 登录并列。未注册的手机号会明确提示；客户端绝不会自动注册账号。

### 变更

- 正式版使用独立的 Windows 凭据名，开发版与正式版登录不再共用凭据。更新后正式版需要重新登录一次。

## [0.1.0] - 2026-12-01

Rust 重写版的首个发布：轻量、本地优先的 PikPak Windows 客户端。

### 新增

- 本地优先：文件夹、最近添加、已加星标都从本地索引打开，再在后台与服务器核对。自己的修改立刻可见。
- 即时搜索：全文索引覆盖整个网盘（约 100 万个文件里搜 1–2 个字约 175 毫秒）。
- 内置播放器：libmpv 硬件解码、续播、清晰度切换、字幕和胶片条。
- 文件：网格/列表视图、多选、星标/移动/复制/重命名。
- 回收站；可续传的传输；云下载（磁力/URL）；分享；压缩包预览与解压；侧栏存储用量。
- 轻量、保护隐私：安装包 38 MB，安装后约 130 MB；无遥测、无崩溃上报。

### 修复

- 启动不再报“无法加载应用能力”（能力加载）。
- 正式版通过已安装的官方客户端参数连接 PikPak。
- 关闭主窗口即退出应用。
- 登录窗口与主窗口切换时保持大小、位置和最大化状态。
- 退出登录是真正的退出：授权窗口不再保留网页登录（InPrivate）。

[未发布]: https://github.com/chuansao258-888/MyPikPak/compare/rust-v0.1.0...HEAD
[0.1.0]: https://github.com/chuansao258-888/MyPikPak/releases/tag/rust-v0.1.0