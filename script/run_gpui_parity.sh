#!/bin/bash
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
experiment="$repo/gpui-parity"
mode="${1:-run}"

cd "$experiment"

case "$mode" in
run)
    # Build the SwiftUI reference and run the complete off-screen GPUI suite.
    ./reference.sh
    exec cargo run --locked
    ;;
live)
    # Capture one real-window reference set and compare the Rust layer path.
    ./reference.sh --live
    exec env PARITY_RECHECK=0 cargo run --locked --features live-capture -- --live-layers
    ;;
test)
    cargo fmt --check
    cargo test --locked --all-features
    cargo check --locked --all-features
    ;;
fixtures)
    exec cargo run --locked -- --fixtures
    ;;
help|-h|--help)
    cat <<'USAGE'
用法：
  ./script/run_gpui_parity.sh             编译并运行完整离屏像素核验
  ./script/run_gpui_parity.sh live        编译并运行真实窗口分层核验
  ./script/run_gpui_parity.sh test        运行格式、测试和编译检查
  ./script/run_gpui_parity.sh fixtures    只打印测试样本
USAGE
    ;;
*)
    echo "未知模式：$mode" >&2
    echo "运行 ./script/run_gpui_parity.sh --help 查看用法" >&2
    exit 2
    ;;
esac
