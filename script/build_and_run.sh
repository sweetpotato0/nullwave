#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
mode="${1:-run}"
case "$mode" in
  run|--verify|--build) ;;
  *) echo "Usage: $0 [run|--verify|--build] [project-directory] [app-options ...]" >&2; exit 2 ;;
esac

export MACOSX_DEPLOYMENT_TARGET=13.0
build_root="${CARGO_TARGET_DIR:-$PWD/target}"
bundle="$PWD/dist/Codex Workbench.app"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
contents="$stage/Codex Workbench.app/Contents"
mkdir -p "$contents/MacOS" "$PWD/dist"
cargo build --release --locked --target-dir "$build_root"
install -m 755 "$build_root/release/workbench-core" "$contents/MacOS/workbench-core"
xcrun swiftc -swift-version 5 -O -parse-as-library -target "$(uname -m)-apple-macosx13.0" \
  mac/*.swift -o "$contents/MacOS/CodexWorkbench"
install -m 644 mac/Info.plist "$contents/Info.plist"
mkdir -p "$contents/Resources"
install -m 644 mac/Resources/OneWordmark.png "$contents/Resources/OneWordmark.png"
install -m 644 mac/Resources/AppIcon.icns "$contents/Resources/AppIcon.icns"
install -m 644 mac/Resources/ToolGlyphs.png "$contents/Resources/ToolGlyphs.png"
/usr/bin/ditto mac/Resources/FileSyntax "$contents/Resources/FileSyntax"
/usr/bin/ditto mac/Resources/ExternalTerminal "$contents/Resources/ExternalTerminal"
codesign --force --sign - "$contents/MacOS/workbench-core"
codesign --force --sign - "$stage/Codex Workbench.app"
codesign --verify --strict --deep "$stage/Codex Workbench.app"

# Stop only this project's previous binary, after a successful build.
if [[ "$mode" != "--build" ]]; then
  for pid in $(/usr/bin/pgrep -x CodexWorkbench || true); do
    path=$(/bin/ps -p "$pid" -o comm= || true)
    if [[ "$path" == "$bundle/Contents/MacOS/CodexWorkbench" ]]; then
      kill -TERM "$pid"
    fi
  done
fi
# A previous build can include the retired embedded terminal. Install an exact, signed bundle.
previous="$stage/previous.app"
if [[ -d "$bundle" ]]; then mv "$bundle" "$previous"; fi
if ! mv "$stage/Codex Workbench.app" "$bundle"; then
  if [[ -d "$previous" ]]; then mv "$previous" "$bundle"; fi
  exit 1
fi
echo "$bundle"
if [[ "$mode" != "--build" ]]; then
  if [[ "${2:-}" == "--match-display" ]]; then
    /usr/bin/open -n "$bundle" --args "${@:2}"
  elif [[ -n "${2:-}" ]]; then
    /usr/bin/open -n "$bundle" --args --project "$2" "${@:3}"
  else
    /usr/bin/open -n "$bundle"
  fi
  if [[ "$mode" == "--verify" ]]; then
    sleep 1
    /usr/bin/pgrep -x CodexWorkbench >/dev/null
  fi
fi
