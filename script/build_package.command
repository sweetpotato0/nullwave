#!/bin/bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
# 从 Finder 双击时，终端可能还没有加载 Rust 和 Homebrew 的路径。
export PATH="$PATH:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin"

echo "正在构建 Nullwave…"
./script/build_and_run.sh --build

stage="$(mktemp -d "$PWD/dist/.package.XXXXXX")"
trap 'rm -r "$stage"' EXIT
folder="$stage/Nullwave"
app="$folder/Nullwave.app"
mkdir "$folder"
/usr/bin/ditto dist/Nullwave.app "$app"
ln -s /Applications "$folder/Applications"

for executable in Nullwave workbench-core pty-session; do
    if [[ ! -x "$app/Contents/MacOS/$executable" ]]; then
        echo "应用包缺少可执行文件 $executable" >&2
        exit 1
    fi
done
/usr/bin/codesign --verify --strict --deep "$app"
version="$(/usr/bin/plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")"
if [[ ! "$version" =~ ^[0-9]+(\.[0-9]+)*$ ]]; then
    echo "应用版本号无效" >&2
    exit 1
fi

image="$stage/Nullwave.dmg"
output="$PWD/dist/Nullwave-$version-$(uname -m).dmg"
echo "正在生成并校验安装包…"
if /usr/sbin/diskutil image create from --help >/dev/null 2>&1; then
    /usr/sbin/diskutil image create from --format UDZO "$folder" "$image" >/dev/null
else
    /usr/bin/hdiutil create -quiet -format UDZO -volname Nullwave -srcfolder "$folder" "$image"
fi
/usr/bin/hdiutil verify -quiet "$image"
mv "$image" "$output"
echo "安装包已生成 $output"
if [[ -t 1 ]]; then
    /usr/bin/open -R "$output" || true
fi
