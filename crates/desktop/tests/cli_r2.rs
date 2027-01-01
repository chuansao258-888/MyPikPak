#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::path::Path;

use mypikpak_desktop::bootstrap::run_remove_cli_path_arg;
use mypikpak_desktop::platform::{
    cli_switch::{delete_switch_at, read_switch_at, write_switch_at},
    user_path::{
        REG_EXPAND_SZ_TYPE, REG_SZ_TYPE, RawPathValue, read_path_value_at, set_entry_at,
        with_entry, without_entry, write_path_value_at,
    },
};
use mypikpak_domain::{
    control::{CONTROL_SWITCH_VALUE, control_switch_key},
    error::DomainError,
};

#[cfg(windows)]
struct DeleteTestKey(String);

#[cfg(windows)]
impl Drop for DeleteTestKey {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteKeyW};
        let wide: Vec<u16> = self.0.encode_utf16().chain([0]).collect();
        // SAFETY: HKCU and a 0-terminated test subkey owned by this test.
        unsafe {
            RegDeleteKeyW(HKEY_CURRENT_USER, wide.as_ptr());
        }
    }
}

fn utf16_nul(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn raw(reg_type: u32, text: &str) -> RawPathValue {
    RawPathValue {
        reg_type,
        data: utf16_nul(text),
    }
}

#[cfg(windows)]
#[test]
fn cli_r2_the_switch_writes_what_the_client_reads() {
    use windows_sys::Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW},
    };

    let subkey = format!(
        "Software\\MyPikPak.Test.CliR2.{}.switch",
        std::process::id()
    );
    let _cleanup = DeleteTestKey(subkey.clone());

    assert!(!control_switch_key().is_empty());
    assert!(!read_switch_at(&subkey, CONTROL_SWITCH_VALUE));

    write_switch_at(&subkey, CONTROL_SWITCH_VALUE, true).unwrap();
    assert!(read_switch_at(&subkey, CONTROL_SWITCH_VALUE));

    let read_raw = |key: &str, name: &str| -> (u32, u32) {
        let mut value = 0_u32;
        let mut reg_type = 0_u32;
        let mut length = size_of::<u32>() as u32;
        let key_w = utf16_nul(key);
        let name_w = utf16_nul(name);
        // SAFETY: both strings end with 0; `value` holds `length` bytes.
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key_w.as_ptr(),
                name_w.as_ptr(),
                RRF_RT_REG_DWORD,
                &mut reg_type,
                (&raw mut value).cast(),
                &mut length,
            )
        };
        assert_eq!(code, ERROR_SUCCESS);
        (reg_type, value)
    };

    let (kind_on, data_on) = read_raw(&subkey, CONTROL_SWITCH_VALUE);
    assert_eq!(kind_on, REG_DWORD);
    assert_eq!(data_on, 1);

    write_switch_at(&subkey, CONTROL_SWITCH_VALUE, false).unwrap();
    assert!(!read_switch_at(&subkey, CONTROL_SWITCH_VALUE));
    let (kind_off, data_off) = read_raw(&subkey, CONTROL_SWITCH_VALUE);
    assert_eq!(kind_off, REG_DWORD);
    assert_eq!(data_off, 0);

    delete_switch_at(&subkey, CONTROL_SWITCH_VALUE).unwrap();
    assert!(!read_switch_at(&subkey, CONTROL_SWITCH_VALUE));
}

#[test]
fn cli_r2_other_path_entries_stay_byte_for_byte() {
    let mut long_prefix =
        String::from("%SystemRoot%\\system32;\"C:\\Program Files\\Tool\\\";%USERPROFILE%\\bin");
    let mut idx = 0_u32;
    while long_prefix.len() * 2 < 9 * 1024 {
        long_prefix.push_str(&format!(";C:\\Tools\\LongDirectoryName{idx:04}"));
        idx += 1;
    }
    let original = raw(REG_EXPAND_SZ_TYPE, &long_prefix);
    let original_bytes = original.to_bytes();
    let folder = "C:\\Users\\alice\\AppData\\Local\\MyPikPak";

    let added = with_entry(Some(&original), folder).unwrap().unwrap();
    assert_eq!(added.reg_type, REG_EXPAND_SZ_TYPE);
    let prefix_bytes = &original_bytes[..original_bytes.len() - 2];
    assert!(added.to_bytes().starts_with(prefix_bytes));

    let restored = without_entry(Some(&added), folder).unwrap().unwrap();
    assert_eq!(restored.reg_type, REG_EXPAND_SZ_TYPE);
    assert_eq!(restored.to_bytes(), original_bytes);

    // Trailing semicolon stays when adding and when removing.
    let trailing = raw(REG_SZ_TYPE, "%APPDATA%\\npm;C:\\Other\\;");
    let trailing_added = with_entry(Some(&trailing), folder).unwrap().unwrap();
    assert_eq!(
        trailing_added.data,
        utf16_nul("%APPDATA%\\npm;C:\\Other\\;C:\\Users\\alice\\AppData\\Local\\MyPikPak")
    );
    let with_trailing_after = raw(
        REG_SZ_TYPE,
        "%APPDATA%\\npm;C:\\Users\\alice\\AppData\\Local\\MyPikPak;C:\\Other\\;",
    );
    let removed_trailing = without_entry(Some(&with_trailing_after), folder)
        .unwrap()
        .unwrap();
    assert_eq!(
        removed_trailing.data,
        utf16_nul("%APPDATA%\\npm;C:\\Other\\;")
    );

    #[cfg(windows)]
    {
        let subkey = format!("Software\\MyPikPak.Test.CliR2.{}.path", std::process::id());
        let _cleanup = DeleteTestKey(subkey.clone());
        write_path_value_at(&subkey, "Path", &original).unwrap();
        assert!(set_entry_at(&subkey, "Path", folder, true, false).unwrap());
        assert!(!set_entry_at(&subkey, "Path", folder, true, false).unwrap());
        assert!(set_entry_at(&subkey, "Path", folder, false, false).unwrap());
        let after = read_path_value_at(&subkey, "Path").unwrap().unwrap();
        assert_eq!(after.reg_type, REG_EXPAND_SZ_TYPE);
        assert_eq!(after.to_bytes(), original_bytes);
    }
}

#[test]
fn cli_r2_the_path_entry_is_added_once() {
    let folder = "C:\\Apps\\MyPikPak";

    // Missing value creates REG_EXPAND_SZ.
    let from_missing = with_entry(None, folder).unwrap().unwrap();
    assert_eq!(from_missing.reg_type, REG_EXPAND_SZ_TYPE);
    assert_eq!(from_missing.data, utf16_nul(folder));

    // Empty value stays the same type with no leading semicolon.
    let empty_sz = raw(REG_SZ_TYPE, "");
    let from_empty = with_entry(Some(&empty_sz), folder).unwrap().unwrap();
    assert_eq!(from_empty.reg_type, REG_SZ_TYPE);
    assert_eq!(from_empty.data, utf16_nul(folder));

    // Same entry differing in case, trailing backslash, or quotes is a no-op.
    for existing in [
        "C:\\Other;C:\\Apps\\MyPikPak",
        "C:\\Other;c:\\apps\\mypikpak\\",
        "C:\\Other;\"C:\\APPS\\MYPIKPAK\"",
        "C:\\Other;\"C:\\apps\\mypikpak\\\";",
    ] {
        let value = raw(REG_EXPAND_SZ_TYPE, existing);
        assert_eq!(
            with_entry(Some(&value), folder).unwrap(),
            None,
            "{existing}"
        );
    }
}

#[test]
fn cli_r2_removing_leaves_the_registry_type() {
    let folder = "C:\\Apps\\MyPikPak";
    for reg_type in [REG_SZ_TYPE, REG_EXPAND_SZ_TYPE] {
        let both = raw(reg_type, "C:\\One;\"c:\\apps\\mypikpak\\\";C:\\Two");
        let after = without_entry(Some(&both), folder).unwrap().unwrap();
        assert_eq!(after.reg_type, reg_type);
        assert_eq!(after.data, utf16_nul("C:\\One;C:\\Two"));

        let only = raw(reg_type, folder);
        let emptied = without_entry(Some(&only), folder).unwrap().unwrap();
        assert_eq!(emptied.reg_type, reg_type);
        assert_eq!(emptied.data, utf16_nul(""));

        let absent = raw(reg_type, "C:\\One;C:\\Two");
        assert_eq!(without_entry(Some(&absent), folder).unwrap(), None);
    }
    assert_eq!(without_entry(None, folder).unwrap(), None);
}

#[test]
fn cli_r2_an_unreadable_path_is_left_alone() {
    let folder = "C:\\Apps\\MyPikPak";

    // Wrong registry types.
    for bad_type in [0_u32, 3_u32, 4_u32, 7_u32] {
        let bad = RawPathValue {
            reg_type: bad_type,
            data: utf16_nul("C:\\One"),
        };
        assert_eq!(
            with_entry(Some(&bad), folder),
            Err(DomainError::InvalidInput)
        );
        assert_eq!(
            without_entry(Some(&bad), folder),
            Err(DomainError::InvalidInput)
        );
        assert_eq!(
            RawPathValue::decode_raw_bytes(bad_type, &[0x41, 0x00, 0x00, 0x00]),
            Err(DomainError::InvalidInput)
        );
    }

    // Odd byte length cannot be decoded whole.
    assert_eq!(
        RawPathValue::decode_raw_bytes(REG_EXPAND_SZ_TYPE, &[0x41, 0x00, 0x42]),
        Err(DomainError::InvalidInput)
    );

    // Interior NUL.
    let interior_nul = RawPathValue {
        reg_type: REG_EXPAND_SZ_TYPE,
        data: vec![b'C' as u16, 0, b'D' as u16, 0],
    };
    assert_eq!(
        with_entry(Some(&interior_nul), folder),
        Err(DomainError::InvalidInput)
    );
    assert_eq!(
        without_entry(Some(&interior_nul), folder),
        Err(DomainError::InvalidInput)
    );

    // Unpaired UTF-16 surrogate.
    let bad_utf16 = RawPathValue {
        reg_type: REG_SZ_TYPE,
        data: vec![0xD800, 0],
    };
    assert_eq!(
        with_entry(Some(&bad_utf16), folder),
        Err(DomainError::InvalidInput)
    );
    assert_eq!(
        without_entry(Some(&bad_utf16), folder),
        Err(DomainError::InvalidInput)
    );
}

#[test]
fn cli_r2_the_uninstall_argument_runs_before_everything() {
    let mut called = false;
    assert_eq!(
        run_remove_cli_path_arg(["app".into()], || {
            called = true;
            Ok(())
        }),
        None
    );
    assert!(!called);

    assert_eq!(
        run_remove_cli_path_arg(["app".into(), "--remove-cli-path".into()], || {
            called = true;
            Ok(())
        }),
        Some(0)
    );
    assert!(called);

    assert_eq!(
        run_remove_cli_path_arg(["app".into(), "--remove-cli-path".into()], || Err(
            DomainError::PermissionDenied
        )),
        Some(1)
    );

    let lib_rs = include_str!("../src/lib.rs");
    let run_pos = lib_rs.find("pub fn run()").expect("pub fn run()");
    let run_body = &lib_rs[run_pos..];
    let remove_pos = run_body
        .find("run_remove_cli_path_arg")
        .expect("uninstall argument handled in run()");
    let mode_pos = run_body
        .find("LaunchMode::from_args")
        .expect("LaunchMode::from_args");
    let db_pos = run_body
        .find("bootstrap_database_path")
        .expect("bootstrap_database_path");
    let builder_pos = run_body
        .find("tauri::Builder::default")
        .expect("tauri::Builder::default");
    assert!(remove_pos < mode_pos);
    assert!(remove_pos < db_pos);
    assert!(remove_pos < builder_pos);
}

fn collect_rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn cli_r2_no_test_touches_the_real_path() {
    let tests_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut files = Vec::new();
    collect_rs_files(&tests_dir, &mut files);
    assert!(!files.is_empty());

    let forbidden = [
        concat!("HKCU\\", "Environment"),
        concat!("\"", "Environment", "\""),
        concat!("ENVIRONMENT_", "SUBKEY"),
        concat!("add_to_user_", "path("),
        concat!("remove_from_user_", "path("),
        concat!("write_", "switch("),
        concat!("delete_", "switch("),
        concat!("cli_switch::", "apply("),
        concat!("cli_switch::", "repair("),
        concat!("cli_switch::", "remove_all("),
    ];

    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let scanned = if file.file_name().is_some_and(|name| name == "cli_r2.rs") {
            let marker = text
                .find("fn cli_r2_no_test_touches_the_real_path")
                .expect("guard fn");
            &text[..marker]
        } else {
            text.as_str()
        };
        for needle in forbidden {
            assert!(
                !scanned.contains(needle),
                "{} must not use real registry target `{needle}`",
                file.display()
            );
        }
        let opens_control_key_to_write = scanned.contains("control_switch_key()")
            && (scanned.contains("RegCreateKeyExW")
                || scanned.contains("RegSetValueExW")
                || scanned.contains("RegDeleteValueW")
                || scanned.contains("KEY_SET_VALUE"));
        assert!(
            !opens_control_key_to_write,
            "{} must not open control_switch_key() to write",
            file.display()
        );
    }
}
