#!/bin/bash
# Sourced by the app and native test builds. Tests only need the static library.
build_workbench_core() {
    local repo="$1"
    shift
    export MACOSX_DEPLOYMENT_TARGET=13.0
    build_root="${CARGO_TARGET_DIR:-$repo/target}"
    cargo build --manifest-path "$repo/Cargo.toml" --release --locked --target-dir "$build_root" "$@"
    swift_core_args=(-import-objc-header "$repo/mac/WorkbenchCore.h" "$build_root/release/libworkbench_core.a")
}
