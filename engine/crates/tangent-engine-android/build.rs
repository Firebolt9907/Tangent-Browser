//! Link the compiler-runtime builtins into libtangent_engine.so on Android.
//!
//! V8's arm64 backend calls `__clear_cache` (instruction-cache flush after emitting JIT code), a
//! compiler-rt builtin that Chromium's own build links automatically. Our final link (rustc driving
//! the NDK clang) does not, so the symbol stayed undefined and `System.loadLibrary` failed on a real
//! arm64 phone ("cannot locate symbol __clear_cache"). x86_64 never references it, which is why the
//! emulator did not catch this. Ask the NDK clang for its builtins archive and link it.
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android") {
        return;
    }
    let target = env::var("TARGET").unwrap();
    // cargo-ndk exports the NDK clang as CC_<target> (and CLANG_PATH).
    let cc = env::var(format!("CC_{target}"))
        .or_else(|_| env::var(format!("CC_{}", target.replace('-', "_"))))
        .or_else(|_| env::var("CLANG_PATH"))
        .expect("NDK clang not found (build with cargo-ndk)");
    let out = Command::new(&cc)
        .args([&format!("--target={target}"), "-print-libgcc-file-name", "-rtlib=compiler-rt"])
        .output()
        .expect("run NDK clang");
    let path = PathBuf::from(String::from_utf8(out.stdout).unwrap().trim());
    assert!(path.is_file(), "compiler-rt builtins not found at {}", path.display());
    println!("cargo:rustc-link-arg={}", path.display());
}
