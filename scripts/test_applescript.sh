#!/bin/bash
# End-to-end AppleScript tests against a built app (default: the Debug build). Needs a logged-in GUI session and,
# the first time, permission for the terminal to control ImageCompress. Presets and history go to a temporary
# folder; the app's preferences are saved first and put back afterwards.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="${1:-$ROOT/build/DerivedData/Build/Products/Debug/ImageCompress.app}"
DOMAIN=com.nickvance.imagecompress
LSREGISTER=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
[ -d "$APP" ] || { echo "error: no app at $APP (run 'make build')" >&2; exit 1; }
if pgrep -f 'ImageCompress.app/Contents/MacOS/ImageCompress( |$)' >/dev/null; then
  echo "error: quit ImageCompress first; the tests drive it and change its settings" >&2; exit 1
fi

# /private/tmp, not $TMPDIR: the app reports resolved paths
T="$(mktemp -d /private/tmp/ic-applescript.XXXXXX)"
HAD_DEFAULTS=0
defaults export "$DOMAIN" "$T/defaults.plist" 2>/dev/null && HAD_DEFAULTS=1
cleanup() {
  pkill -f "$APP/Contents/MacOS/ImageCompress" 2>/dev/null || true
  sleep 1
  defaults delete "$DOMAIN" 2>/dev/null || true
  if [ "$HAD_DEFAULTS" = 1 ]; then defaults import "$DOMAIN" "$T/defaults.plist"; fi
  "$LSREGISTER" -u "$APP" 2>/dev/null || true
  rm -rf "$T"
}
trap cleanup EXIT
# start from a fresh install's settings so the results do not depend on the user's
defaults delete "$DOMAIN" 2>/dev/null || true

mkdir -p "$T/in" "$T/out" "$T/config"
cp "$ROOT/macos/App/Assets.xcassets/AppIcon.appiconset/"*512*.png "$T/in/a.png" 2>/dev/null ||
  sips -s format png "$APP/Contents/Resources/AppIcon.icns" --out "$T/in/a.png" >/dev/null
[ -f "$T/in/a.png" ]
sips -s format jpeg -s formatOptions 100 "$T/in/a.png" --out "$T/in/b.jpg" >/dev/null

sed -e "s|__APP__|$APP|g" -e "s|__DIR__|$T|g" "$ROOT/scripts/test_applescript.applescript" >"$T/tests.applescript"
open -n --env IMGCOMPRESS_CONFIG="$T/config" "$APP"
sleep 3
osascript "$T/tests.applescript"
