fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    // Bind the six `libm` functions whose glibc 2.43 symbol versions would keep
    // the standalone AppImage from starting on older Linux distributions
    // (Ubuntu 24.04 has glibc 2.39, Debian 13 has 2.41, Ubuntu 25.10 has 2.42).
    // Scoped to `olo-armada` on x86_64 GNU Linux only; `src/glibc_compat.rs`
    // forwards each `__wrap_*` symbol to `NAME@GLIBC_2.2.5`.
    if target_os == "linux" && target_arch == "x86_64" && target_env == "gnu" {
        for sym in ["acosf", "acoshf", "asinf", "atan2f", "coshf", "sinhf"] {
            println!("cargo:rustc-link-arg=-Wl,--wrap={sym}");
        }
    }
}
