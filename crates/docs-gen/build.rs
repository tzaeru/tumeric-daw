//! Every plugin crate exports the CLAP entry point `clap_entry`. docs-gen links them only to draw
//! their editors and never calls it, so the linker may keep any copy.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg-bins=-Wl,--allow-multiple-definition");
    }
}
