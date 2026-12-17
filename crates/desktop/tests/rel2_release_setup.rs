#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::{fs, path::PathBuf};

#[test]
fn rel01_release_setup_passes_real_ports() {
    let setup =
        fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/wiring/setup.rs"))
            .unwrap();
    assert!(
        setup.contains("let state = production_state(instance, &data_dir, app.handle(), ports)?;")
    );
    assert!(setup.contains("#[cfg(not(any(debug_assertions, feature = \"dev-fake\")))]"));
}

#[test]
fn px_06_release_assembly_exposes_proxy() {
    let setup =
        fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/wiring/setup.rs"))
            .unwrap();
    let proxy =
        fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/wiring/proxy.rs"))
            .unwrap();
    let compact_setup: String = setup.chars().filter(|ch| !ch.is_whitespace()).collect();
    assert!(compact_setup.contains(
        "super::proxy::install(&muthost.settings,release.planes,scrape.clone(),release.drive_host,release.mpv_proxy_option,)"
    ));
    assert!(proxy.contains("settings.proxy_tester = Some(tester)"));
    assert!(proxy.contains("settings.proxy_consumer = Some(consumer)"));
    assert!(setup.contains("#[cfg(not(any(debug_assertions, feature = \"dev-fake\")))]"));
}
