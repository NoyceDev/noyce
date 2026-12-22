//! Gives the Windows programs the 8 MB main-thread stack Linux and macOS have.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The default is 1 MB. An unoptimized `noyce` needs nearly all of it to read its arguments,
    // so one more subcommand made every command end with a stack overflow.
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
}
