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
