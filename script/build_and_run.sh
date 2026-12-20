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
bundle="$PWD/dist/Nullwave.app"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
contents="$stage/Nullwave.app/Contents"
mkdir -p "$contents/MacOS" "$PWD/dist"
cargo build --release --locked --target-dir "$build_root"
install -m 755 "$build_root/release/workbench-core" "$contents/MacOS/workbench-core"
xcrun clang -Wall -Wextra -Werror -O2 mac/pty-session.c -o "$contents/MacOS/pty-session"
xcrun swiftc -swift-version 5 -O -parse-as-library -target "$(uname -m)-apple-macosx13.0" \
  mac/*.swift -o "$contents/MacOS/Nullwave"
install -m 644 mac/Info.plist "$contents/Info.plist"
mkdir -p "$contents/Resources"
install -m 644 mac/Resources/AppIcon.icns "$contents/Resources/AppIcon.icns"
install -m 644 mac/Resources/ToolIcons-codex.svg "$contents/Resources/ToolIcons-codex.svg"
install -m 644 mac/Resources/ToolIcons-claude.svg "$contents/Resources/ToolIcons-claude.svg"
install -m 644 mac/Resources/ToolIcons-cursor.svg "$contents/Resources/ToolIcons-cursor.svg"
/usr/bin/ditto mac/Resources/FileSyntax "$contents/Resources/FileSyntax"
/usr/bin/ditto mac/Resources/Terminal "$contents/Resources/Terminal"
codesign --force --sign - "$contents/MacOS/workbench-core"
codesign --force --sign - "$contents/MacOS/pty-session"
codesign --force --sign - "$stage/Nullwave.app"
codesign --verify --strict --deep "$stage/Nullwave.app"

# Stop only this project's previous binary, after a successful build.
if [[ "$mode" != "--build" ]]; then
  expected="$bundle/Contents/MacOS/Nullwave"
  for pid in $(/usr/bin/pgrep -x Nullwave || true); do
    executable=$(/bin/ps -p "$pid" -o command= || true)
    if [[ "$executable" == "$expected" || "$executable" == "$expected "* ]]; then
      kill -TERM "$pid"
      for attempt in {1..40}; do
        /bin/kill -0 "$pid" 2>/dev/null || break
        sleep 0.25
      done
      if /bin/kill -0 "$pid" 2>/dev/null; then
        echo "The previous Nullwave process is still running: $expected" >&2
        exit 1
      fi
    fi
  done
fi
# Install the complete signed bundle only after a successful build.
previous="$stage/previous.app"
if [[ -d "$bundle" ]]; then mv "$bundle" "$previous"; fi
if ! mv "$stage/Nullwave.app" "$bundle"; then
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
    launched=false
    for attempt in {1..40}; do
      for pid in $(/usr/bin/pgrep -x Nullwave || true); do
        executable=$(/bin/ps -p "$pid" -o command= || true)
        if [[ "$executable" == "$expected" || "$executable" == "$expected "* ]]; then
          launched=true
          break
        fi
      done
      [[ "$launched" == true ]] && break
      sleep 0.25
    done
    if [[ "$launched" != true ]]; then
      echo "Nullwave did not start from the freshly built bundle: $expected" >&2
      exit 1
    fi
  fi
fi
