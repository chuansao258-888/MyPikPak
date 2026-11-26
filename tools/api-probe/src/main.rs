mod auth;
mod cli;
mod identity;
mod manifest;
mod model;
mod redact;
mod runner;
mod signing;

#[tokio::main]
async fn main() {
    if let Err(error) = cli::run(std::env::args().skip(1).collect()).await {
        eprintln!("mypikpak-probe: {error}");
        std::process::exit(1);
    }
}
