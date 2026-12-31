//! The only place that starts a program (SAI): full path inside the folder of
//! the parts, no window, below normal priority, in a job object that ends it
//! with the app, a time limit, its output read by us. `clippy.toml` bans
//! `Command::new` everywhere else; the one permitted call is
//! `spawn::engine_command`. SAI-R8: what a program prints never goes to the log.
