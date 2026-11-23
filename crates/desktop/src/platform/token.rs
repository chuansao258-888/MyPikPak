#[cfg(windows)]
pub fn confirmation_token() -> Option<String> {
    use windows_sys::Win32::Security::Cryptography::BCryptGenRandom;
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    let mut bytes = [0u8; 32];
    // With the system-preferred flag the provider handle must be null. The buffer lives through the call.
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    (status == 0).then(|| bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(not(windows))]
pub fn confirmation_token() -> Option<String> {
    None
}
