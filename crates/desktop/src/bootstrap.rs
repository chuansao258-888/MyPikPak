#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchMode {
    Normal,
    Background,
}

impl LaunchMode {
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Self {
        if args.into_iter().any(|arg| arg == "--background") {
            Self::Background
        } else {
            Self::Normal
        }
    }
}

/// CLI-R2 (F7): returns true when argv asks to remove the user `Path` entry
/// and the HKCU switch value before Tauri, single-instance or the database start.
pub fn wants_remove_cli_path(args: impl IntoIterator<Item = String>) -> bool {
    args.into_iter().any(|arg| arg == "--remove-cli-path")
}

/// CLI-R2 (F7): runs `remove` if `--remove-cli-path` is present and returns the
/// process exit code (`0` ok, `1` error), or `None` for a normal launch.
pub fn run_remove_cli_path_arg(
    args: impl IntoIterator<Item = String>,
    remove: impl FnOnce() -> Result<(), mypikpak_domain::error::DomainError>,
) -> Option<i32> {
    if !wants_remove_cli_path(args) {
        return None;
    }
    Some(if remove().is_ok() { 0 } else { 1 })
}

#[cfg(test)]
mod launch_tests {
    use super::LaunchMode;

    #[test]
    fn cli_r4_the_background_flag_is_read_from_argv() {
        assert_eq!(
            LaunchMode::from_args(["app".into(), "--background".into()]),
            LaunchMode::Background
        );
        assert_eq!(LaunchMode::from_args(["app".into()]), LaunchMode::Normal);
    }
}

const WEBVIEW2_ARGS_ENV: &str = "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS";

/// Pure formatter for `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` (M7b-R5).
/// Appends `--disable-gpu` when `gpu_acceleration` is false and
/// `--disable-direct-composition` when `compat_rendering` is true,
/// preserving any existing value.
pub fn build_webview2_browser_arguments(
    existing: Option<&str>,
    gpu_acceleration: bool,
    compat_rendering: bool,
) -> Option<String> {
    let existing_trimmed = existing.map(str::trim).unwrap_or("");
    let mut parts: Vec<String> = if existing_trimmed.is_empty() {
        Vec::new()
    } else {
        vec![existing_trimmed.to_owned()]
    };

    if !gpu_acceleration
        && !existing_trimmed
            .split_whitespace()
            .any(|t| t == "--disable-gpu")
    {
        parts.push("--disable-gpu".to_owned());
    }
    if compat_rendering
        && !existing_trimmed
            .split_whitespace()
            .any(|t| t == "--disable-direct-composition")
    {
        parts.push("--disable-direct-composition".to_owned());
    }

    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" "))
    }
}

pub fn build_webview2_arguments_with_proxy(
    existing: Option<&str>,
    gpu: bool,
    compat: bool,
    proxy: &mypikpak_domain::settings::ProxyConfig,
) -> Option<String> {
    let mut parts = build_webview2_browser_arguments(existing, gpu, compat)
        .into_iter()
        .collect::<Vec<_>>();
    use mypikpak_domain::settings::{ProxyMode, ProxyProtocol};
    match proxy.mode {
        ProxyMode::None => parts.push("--no-proxy-server".into()),
        ProxyMode::System => {}
        ProxyMode::Custom => {
            if let Some(ep) = &proxy.custom
                && ep.username.is_none()
            {
                let scheme = match ep.protocol {
                    ProxyProtocol::Http => "http",
                    ProxyProtocol::Socks5 => "socks5",
                    ProxyProtocol::Https => return parts.first().cloned(),
                };
                parts.push(format!("--proxy-server={scheme}://{}:{}", ep.host, ep.port));
            }
        }
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// Reads `desktop.gpu_acceleration` and `desktop.compat_rendering` strictly
/// read-only before `tauri::Builder::default()` is constructed and applies
/// `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`. The validated proxy value is also
/// passed to the release assembly so both consumers use this boot snapshot.
pub fn apply_webview2_args(
    render_flags: (bool, bool),
    proxy: &mypikpak_domain::settings::ProxyConfig,
) {
    let (gpu_acceleration, compat_rendering) = render_flags;
    let existing = std::env::var(WEBVIEW2_ARGS_ENV).ok();
    if let Some(combined) = build_webview2_arguments_with_proxy(
        existing.as_deref(),
        gpu_acceleration,
        compat_rendering,
        proxy,
    ) {
        // Executed once at process startup before Tauri/WebView2 spawns worker threads.
        unsafe {
            std::env::set_var(WEBVIEW2_ARGS_ENV, combined);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{build_webview2_arguments_with_proxy, build_webview2_browser_arguments};

    #[test]
    fn defaults_produce_no_new_flags() {
        assert_eq!(build_webview2_browser_arguments(None, true, false), None);
        assert_eq!(
            build_webview2_browser_arguments(Some("   "), true, false),
            None
        );
        assert_eq!(
            build_webview2_browser_arguments(Some("--enable-features=Foo"), true, false),
            Some("--enable-features=Foo".to_owned())
        );
    }

    #[test]
    fn gpu_and_compat_flags_are_appended_without_clobbering_existing() {
        assert_eq!(
            build_webview2_browser_arguments(None, false, false),
            Some("--disable-gpu".to_owned())
        );
        assert_eq!(
            build_webview2_browser_arguments(None, true, true),
            Some("--disable-direct-composition".to_owned())
        );
        assert_eq!(
            build_webview2_browser_arguments(Some("--lang=zh-CN"), false, true),
            Some("--lang=zh-CN --disable-gpu --disable-direct-composition".to_owned())
        );
    }

    #[test]
    fn existing_matching_flags_are_not_duplicated() {
        assert_eq!(
            build_webview2_browser_arguments(
                Some("--disable-gpu --disable-direct-composition"),
                false,
                true
            ),
            Some("--disable-gpu --disable-direct-composition".to_owned())
        );
    }

    #[test]
    fn px_10_webview2_proxy_args_per_mode() {
        use mypikpak_domain::settings::{
            CustomProxyEndpoint, ProxyConfig, ProxyMode, ProxyProtocol,
        };
        let cfg = |mode, custom| ProxyConfig { mode, custom };
        assert_eq!(
            build_webview2_arguments_with_proxy(None, false, false, &cfg(ProxyMode::None, None))
                .as_deref(),
            Some("--disable-gpu --no-proxy-server")
        );
        assert_eq!(
            build_webview2_arguments_with_proxy(None, true, false, &ProxyConfig::system()),
            None
        );
        let ep = |username| CustomProxyEndpoint {
            protocol: ProxyProtocol::Socks5,
            host: "proxy.local".into(),
            port: 1080,
            username,
        };
        assert_eq!(
            build_webview2_arguments_with_proxy(
                Some("--disable-gpu"),
                true,
                false,
                &cfg(ProxyMode::Custom, Some(ep(None)))
            )
            .as_deref(),
            Some("--disable-gpu --proxy-server=socks5://proxy.local:1080")
        );
        assert_eq!(
            build_webview2_arguments_with_proxy(
                None,
                true,
                false,
                &cfg(ProxyMode::Custom, Some(ep(Some("u".into()))))
            ),
            None
        );
    }
}
