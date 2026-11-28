# MyPikPak

[English](README.md)

MyPikPak 是非官方 PikPak Windows 客户端。本分支正在设计 Rust 重写版本，采用 Tauri 桌面壳和 Web 界面。

目前处于接口调查与架构设计阶段。本地设计入口是 `docs/plans/rust-rewrite.md`。经过验证的上游契约、可重放样例和桌面 IPC 契约将放入受版本控制的 `specs/`。可运行的 Rust 客户端及构建命令随首个验收通过的实现阶段交付。

上一版 Electron 客户端保存在 Git 提交 `63aa6fc`。Rust 版使用独立的空数据存储，用户需要重新登录。

[DESIGN.md](DESIGN.md) 是新版客户端唯一的视觉风格规范。Figma 页面是该规范的应用实例。

参见[工程标准](ENGINEERING_STANDARDS.md)和 [GPL-2.0-or-later 许可证](LICENSE)。

## 发布构建

1. 提取并校验固定版本的 `libmpv-2.dll`（与 `crates/desktop/src/platform/mpv/lib.rs` 中的 `REGISTERED_DLL_SHA256` 核对）：

   ```powershell
   pwsh -File scripts/vendor-libmpv.ps1 -Archive <mpv-dev-lgpl-7z-路径>
   ```

2. 使用发布配置构建桌面端安装包：

   ```powershell
   pwsh -File scripts/build-release.ps1
   ```
