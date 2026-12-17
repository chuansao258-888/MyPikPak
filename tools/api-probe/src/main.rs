#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    reason = "BEF F2 recorded exemption: tools/api-probe is a dev-only evidence CLI, never shipped in release builds"
)]
mod auth;
mod cli;
mod manifest;
mod model;
mod redact;
mod runner;

#[tokio::main]
async fn main() {
    if let Err(error) = cli::run(std::env::args().skip(1).collect()).await {
        eprintln!("mypikpak-probe: {error}");
        std::process::exit(1);
    }
}
