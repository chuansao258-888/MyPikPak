#[allow(
    clippy::disallowed_macros,
    reason = "build script cargo: cfg directive, not runtime logging"
)]
fn main() {
    println!("cargo:rustc-cfg=mypikpak_gates");
}
