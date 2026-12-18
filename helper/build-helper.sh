#!/bin/sh
# Builds the nested Nunchiro Hands.app Swift helper bundle (LSUIElement, own bundle ID per channel).
# Usage:
#   helper/build-helper.sh --out <dest-dir> [--channel dev|release|rc] [--version <semver>] [--build <num>] [--team <id>]
# --team: the signing team whose certificate this build will get. The helper saves sign-ins only when its own signature
# proves exactly this team; without it, only "Use once" works.
set -eu
cd "$(dirname "$0")/.."
root=$(pwd -P)

out_dir=""
channel="dev"
version=""
build_num="1"
team=""

while [ $# -gt 0 ]; do
  case "$1" in
    --out) out_dir=$2; shift 2 ;;
    --channel) channel=$2; shift 2 ;;
    --version) version=$2; shift 2 ;;
    --build) build_num=$2; shift 2 ;;
    --team) team=$2; shift 2 ;;
    *) echo "build-helper: unknown arg: $1" >&2; exit 2 ;;
  esac
done

[ -n "$out_dir" ] || { echo "build-helper: --out <dest-dir> is required" >&2; exit 2; }

case "$channel" in
  dev|release) bundle_id="dev.nunchiro.app.hands" ;;
  rc) bundle_id="dev.nunchiro.app.rc.hands" ;;
  *) echo "build-helper: invalid --channel $channel (expected dev|release|rc)" >&2; exit 2 ;;
esac

# It becomes a Swift string, so nothing but a team id may get there.
case "$team" in
  "") ;;
  *[!A-Z0-9]*) echo "build-helper: invalid --team" >&2; exit 2 ;;
  ??????????) ;;
  *) echo "build-helper: invalid --team" >&2; exit 2 ;;
esac

if [ -z "$version" ]; then
  version=$(python3 -I -c 'import json; print(json.load(open("app/src-tauri/tauri.conf.json"))["version"])')
fi

bundle="$out_dir/Nunchiro Hands.app"
rm -rf "$bundle"
mkdir -p "$bundle/Contents/MacOS"

sed -e "s|__BUNDLE_ID__|$bundle_id|g" \
    -e "s|__VERSION__|$version|g" \
    -e "s|__BUILD__|$build_num|g" \
    "$root/helper/Info.plist.in" > "$bundle/Contents/Info.plist"

# In the program itself and not in a file beside it: whoever signs the bundle again can change such a file.
made=$(mktemp -d "${TMPDIR:-/tmp}/nunchiro-helper.XXXXXX")
trap 'rm -rf "$made"' EXIT
printf '/// Made by build-helper.sh.\nenum HelperBuild {\n    static let team = "%s"\n}\n' "$team" > "$made/HelperBuild.swift"

arch=$(uname -m)
swiftc -O \
  -target "${arch}-apple-macosx15.0" \
  -framework AppKit \
  -framework EventKit \
  -framework ApplicationServices \
  -framework Security \
  -framework CryptoKit \
  -framework LocalAuthentication \
  -framework Carbon \
  -framework ScreenCaptureKit \
  -framework CoreGraphics \
  -framework CoreMedia \
  -framework CoreVideo \
  -framework ImageIO \
  -framework UniformTypeIdentifiers \
  -lsqlite3 \
  "$root/helper/Sources/CoreClient.swift" \
  "$root/helper/Sources/HandsPolicy.swift" \
  "$root/helper/Sources/AppCatalog.swift" \
  "$root/helper/Sources/AppIdentify.swift" \
  "$root/helper/Sources/KillSwitch.swift" \
  "$root/helper/Sources/StopMarker.swift" \
  "$root/helper/Sources/ActGate.swift" \
  "$root/helper/Sources/EscapeWatch.swift" \
  "$root/helper/Sources/GuideOverlay.swift" \
  "$root/helper/Sources/BotCursorOverlay.swift" \
  "$root/helper/Sources/LiveStream.swift" \
  "$root/helper/Sources/WitnessCapture.swift" \
  "$root/helper/Sources/AXEngine.swift" \
  "$root/helper/Sources/AXRead.swift" \
  "$root/helper/Sources/AXFacts.swift" \
  "$root/helper/Sources/AXAct.swift" \
  "$root/helper/Sources/SignIn.swift" \
  "$root/helper/Sources/OneTimeCode.swift" \
  "$root/helper/Sources/Vault.swift" \
  "$root/helper/Sources/VaultSheet.swift" \
  "$root/helper/Sources/SecretFill.swift" \
  "$root/helper/Sources/CalendarBridge.swift" \
  "$root/helper/Sources/RemindersBridge.swift" \
  "$root/helper/Sources/NotesBridge.swift" \
  "$root/helper/Sources/ShortcutsBridge.swift" \
  "$made/HelperBuild.swift" \
  "$root/helper/Sources/main.swift" \
  -o "$bundle/Contents/MacOS/Nunchiro Hands"

echo "$bundle"
