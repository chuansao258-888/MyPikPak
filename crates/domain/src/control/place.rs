//! Where the client and the app find each other (CLI-R2, CLI-R3). Both are
//! built with the same profile: a debug client talks to a debug app.

/// The identifier of the app; the same as in `tauri.conf.json` (debug) and
/// `tauri.release.conf.json` (release).
pub const CONTROL_APP_IDENTIFIER: &str = if cfg!(debug_assertions) {
    "com.mypikpak.dev"
} else {
    "com.mypikpak.client.v2"
};

/// CLI-R2: the value in [`control_switch_key`], a `REG_DWORD`; 1 is on,
/// anything else and a missing value are off.
pub const CONTROL_SWITCH_VALUE: &str = "CliEnabled";

/// The key under `HKEY_CURRENT_USER` that mirrors the switch.
pub fn control_switch_key() -> String {
    format!(r"Software\{CONTROL_APP_IDENTIFIER}")
}

/// CLI-R3: the pipe of one user.
pub fn control_pipe_name(user_sid: &str) -> String {
    format!(r"\\.\pipe\{CONTROL_APP_IDENTIFIER}.cli.{user_sid}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_r3_the_pipe_and_the_switch_carry_the_identifier_and_the_user() {
        let id = CONTROL_APP_IDENTIFIER;
        assert_eq!(
            control_pipe_name("S-1-5-21-7"),
            format!(r"\\.\pipe\{id}.cli.S-1-5-21-7")
        );
        assert_eq!(control_switch_key(), format!(r"Software\{id}"));
    }
}
