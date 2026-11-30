use std::{
    fs,
    path::{Path, PathBuf},
};

pub trait OfficialClientLocator {
    fn install_locations(&self) -> Vec<PathBuf>;
}

pub struct SystemOfficialClientLocator;

impl OfficialClientLocator for SystemOfficialClientLocator {
    fn install_locations(&self) -> Vec<PathBuf> {
        let mut locations = registry_locations();
        if let Some(path) = std::env::var_os("ProgramFiles") {
            locations.push(PathBuf::from(path).join("PikPak"));
        }
        if let Some(path) = std::env::var_os("LOCALAPPDATA") {
            locations.push(PathBuf::from(path).join("Programs").join("PikPak"));
        }
        locations
    }
}

pub struct OfficialBundleFiles {
    pub main: PathBuf,
    pub login: PathBuf,
}

pub fn locate_bundle_files(locator: &dyn OfficialClientLocator) -> Option<OfficialBundleFiles> {
    locator
        .install_locations()
        .into_iter()
        .find_map(|location| bundle_files(&location))
}

fn bundle_files(location: &Path) -> Option<OfficialBundleFiles> {
    let renderer = location
        .join("resources")
        .join("app")
        .join("out")
        .join("main-renderer");
    let main = one_matching(&renderer, "main.")?;
    let login = one_matching(&renderer.join("chunk"), "pikcloud_login_ui_component.")?;
    Some(OfficialBundleFiles { main, login })
}

fn one_matching(dir: &Path, prefix: &str) -> Option<PathBuf> {
    let matches = fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(prefix) && name.ends_with(".js"))
        })
        .collect::<Vec<_>>();
    (matches.len() == 1)
        .then(|| matches.into_iter().next())
        .flatten()
}

#[cfg(windows)]
fn registry_locations() -> Vec<PathBuf> {
    use windows_sys::Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY,
            KEY_WOW64_64KEY, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
        },
    };
    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(Some(0)).collect()
    }
    unsafe fn string_value(key: HKEY, name: &str) -> Option<String> {
        let mut length = 0;
        if unsafe {
            RegQueryValueExW(
                key,
                wide(name).as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut length,
            )
        } != ERROR_SUCCESS
        {
            return None;
        }
        let mut data = vec![0u16; (length as usize).div_ceil(2)];
        if unsafe {
            RegQueryValueExW(
                key,
                wide(name).as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                data.as_mut_ptr().cast(),
                &mut length,
            )
        } != ERROR_SUCCESS
        {
            return None;
        }
        String::from_utf16(&data)
            .ok()
            .map(|value| value.trim_end_matches('\0').to_owned())
            .filter(|value| !value.is_empty())
    }
    let mut locations = Vec::new();
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
            let mut uninstall = std::ptr::null_mut();
            if unsafe {
                RegOpenKeyExW(
                    root,
                    wide("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall").as_ptr(),
                    0,
                    KEY_READ | view,
                    &mut uninstall,
                )
            } != ERROR_SUCCESS
            {
                continue;
            }
            for index in 0..1024 {
                let mut name = [0u16; 260];
                let mut length = name.len() as u32;
                if unsafe {
                    RegEnumKeyExW(
                        uninstall,
                        index,
                        name.as_mut_ptr(),
                        &mut length,
                        std::ptr::null(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                    )
                } != ERROR_SUCCESS
                {
                    break;
                }
                let mut subkey = std::ptr::null_mut();
                if unsafe {
                    RegOpenKeyExW(uninstall, name.as_ptr(), 0, KEY_READ | view, &mut subkey)
                } != ERROR_SUCCESS
                {
                    continue;
                }
                if unsafe { string_value(subkey, "DisplayName") }.as_deref() == Some("PikPak")
                    && let Some(path) = unsafe { string_value(subkey, "InstallLocation") }
                {
                    locations.push(PathBuf::from(path));
                }
                unsafe {
                    RegCloseKey(subkey);
                }
            }
            unsafe {
                RegCloseKey(uninstall);
            }
        }
    }
    locations
}

#[cfg(not(windows))]
fn registry_locations() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    struct RecordingLocator(PathBuf);
    impl OfficialClientLocator for RecordingLocator {
        fn install_locations(&self) -> Vec<PathBuf> {
            vec![self.0.clone()]
        }
    }
    #[test]
    fn idn04_locates_bundle_files_by_glob() {
        let temp = tempfile::tempdir().unwrap();
        let renderer = temp.path().join("resources/app/out/main-renderer");
        fs::create_dir_all(renderer.join("chunk")).unwrap();
        fs::write(renderer.join("main.fixture.js"), "fixture").unwrap();
        fs::write(
            renderer.join("chunk/pikcloud_login_ui_component.fixture.js"),
            "fixture",
        )
        .unwrap();
        let files = locate_bundle_files(&RecordingLocator(temp.path().to_path_buf())).unwrap();
        assert!(files.main.ends_with("main.fixture.js"));
        assert!(
            files
                .login
                .ends_with("pikcloud_login_ui_component.fixture.js")
        );
    }
}
