#!/bin/bash
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
mode="${1:-run}"
launch_dir="$PWD"
case "$mode" in
  run|--verify|--build) ;;
  --swift) exec "$repo/script/build_swift_and_run.sh" "${@:2}" ;;
  *) echo "Usage: $0 [run|--verify|--build] [project-directory] [--isolated]" >&2; exit 2 ;;
esac

cd "$repo/gpui-parity"
echo "Building Rust/GPUI Nullwave…"
cargo build --release --locked --target-dir "$repo/gpui-parity/target"

bundle="$repo/dist/Nullwave.app"
mkdir -p "$repo/dist"
stage="$(mktemp -d "$repo/dist/.gpui-build.XXXXXX")"
trap 'rm -r "$stage"' EXIT
contents="$stage/Nullwave.app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources" "$repo/dist"
install -m 755 "$repo/gpui-parity/target/release/nullwave-gpui-parity" "$contents/MacOS/Nullwave"
install -m 644 "$repo/mac/Info.plist" "$contents/Info.plist"
install -m 644 "$repo/mac/Resources/AppIcon.icns" "$contents/Resources/AppIcon.icns"
install -m 644 "$repo/mac/Resources/FileSyntax/LICENSE-seti.txt" "$contents/Resources/LICENSE-seti.txt"
codesign --force --sign - "$contents/MacOS/Nullwave"
codesign --force --sign - "$stage/Nullwave.app"
codesign --verify --strict --deep "$stage/Nullwave.app"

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
      /bin/kill -0 "$pid" 2>/dev/null && { echo "The previous Nullwave process is still running: $expected" >&2; exit 1; }
    fi
  done
fi

previous="$stage/previous.app"
if [[ -d "$bundle" ]]; then mv "$bundle" "$previous"; fi
if ! mv "$stage/Nullwave.app" "$bundle"; then
  [[ -d "$previous" ]] && mv "$previous" "$bundle"
  exit 1
fi
echo "$bundle"
if [[ "$mode" != "--build" ]]; then
  # Resolve relative paths before handing them to Launch Services.
  if [[ -n "${2:-}" && "$2" != --* ]]; then
    project="$2"
    [[ "$project" == /* ]] || project="$launch_dir/$project"
    /usr/bin/open -n "$bundle" --args --project "$project" "${@:3}"
  elif (( $# > 1 )); then
    /usr/bin/open -n "$bundle" --args "${@:2}"
  else
    /usr/bin/open -n "$bundle"
  fi
  if [[ "$mode" == "--verify" ]]; then
    launched=false
    for attempt in {1..40}; do
      for pid in $(/usr/bin/pgrep -x Nullwave || true); do
        executable=$(/bin/ps -p "$pid" -o command= || true)
        if [[ "$executable" == "$expected" || "$executable" == "$expected "* ]]; then launched=true; break; fi
      done
      [[ "$launched" == true ]] && break
      sleep 0.25
    done
    [[ "$launched" == true ]] || { echo "Nullwave did not start from the freshly built Rust bundle: $expected" >&2; exit 1; }
  fi
fi
