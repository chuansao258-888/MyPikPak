pub mod controller;
pub mod decode;
pub mod events;
pub mod ffi;
pub mod lib;
pub mod ops;
pub mod player;
pub(crate) mod prewarm;
pub(crate) mod proxy_option;
pub(crate) mod reveal;
pub mod subtitle_fs;
pub mod swap;

pub use controller::{GrantResolver, MpvController, ResolvedGrant, SecretText};
pub use events::map_mpv_failure;
pub use lib::{DLL_FILENAME, MpvLib, REGISTERED_DLL_SHA256, resolve_exe_dir_dll_path};
pub use player::fixed_options;
