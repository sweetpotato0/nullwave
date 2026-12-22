//! Optional experiment. The default renderer has no Swift build dependency.
use std::{env, path::PathBuf, process::Command};

fn main() {
    if env::var_os("CARGO_FEATURE_SWIFTUI_SYMBOLS").is_some() {
        swift_library("ParitySymbols", "Symbols.swift", &[]);
    }
    if env::var_os("CARGO_FEATURE_LIVE_CAPTURE").is_some() {
        swift_library("ParityCapture", "WindowCapture.swift", &["-DGPUI_CAPTURE"]);
    }
}

fn swift_library(module: &str, source: &str, flags: &[&str]) {
    println!("cargo:rerun-if-changed={source}");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let lib = out.join(format!("lib{module}.dylib"));
    let status = Command::new("xcrun")
        .args([
            "swiftc",
            "-emit-library",
            "-parse-as-library",
            "-swift-version",
            "5",
            "-module-name",
            module,
        ])
        .args(flags)
        .args([source, "-o"])
        .arg(&lib)
        .env("MACOSX_DEPLOYMENT_TARGET", "13.0")
        .status()
        .expect("xcrun swiftc is required for the selected features");
    assert!(status.success(), "failed to build {module}");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=dylib={module}");
}
