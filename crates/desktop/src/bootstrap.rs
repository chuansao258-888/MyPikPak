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

/// Reads `desktop.gpu_acceleration` and `desktop.compat_rendering` strictly
/// read-only before `tauri::Builder::default()` is constructed and applies
/// `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`. Any read failure falls back to
/// defaults `(true, false)`.
pub fn apply_webview2_args() {
    let db_path = crate::wiring::bootstrap_database_path();
    let (gpu_acceleration, compat_rendering) = db_path
        .as_deref()
        .map(crate::wiring::read_boot_render_flags)
        .unwrap_or((true, false));
    let existing = std::env::var(WEBVIEW2_ARGS_ENV).ok();
    if let Some(combined) =
        build_webview2_browser_arguments(existing.as_deref(), gpu_acceleration, compat_rendering)
    {
        // Executed once at process startup before Tauri/WebView2 spawns worker threads.
        unsafe {
            std::env::set_var(WEBVIEW2_ARGS_ENV, combined);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::build_webview2_browser_arguments;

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
}
