#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_NAME="copy-tool.app"
BUILT_APP="$ROOT_DIR/src-tauri/target/debug/bundle/macos/$APP_NAME"
INSTALL_APP="/Applications/$APP_NAME"
IDENTITY="${MACOS_CODESIGN_IDENTITY:--}"
ADHOC_REQUIREMENTS='=designated => identifier "com.haixinhuang.copy-tool"'

cd "$ROOT_DIR"

npm run tauri -- build --debug --bundles app

if [[ ! -d "$BUILT_APP" ]]; then
  echo "Built app not found: $BUILT_APP" >&2
  exit 1
fi

rm -rf "$INSTALL_APP"
cp -R "$BUILT_APP" "$INSTALL_APP"

if [[ "$IDENTITY" == "-" ]]; then
  codesign --force --deep --sign "$IDENTITY" --requirements "$ADHOC_REQUIREMENTS" "$INSTALL_APP"
else
  codesign --force --deep --sign "$IDENTITY" "$INSTALL_APP"
fi

xattr -dr com.apple.quarantine "$INSTALL_APP" 2>/dev/null || true

echo "Installed: $INSTALL_APP"
echo "Code signature:"
codesign -dv --verbose=2 -r- "$INSTALL_APP" 2>&1 | sed -n '1,24p'

cat <<'NOTE'

If macOS still prompts for Accessibility permission:
1. System Settings -> Privacy & Security -> Accessibility
2. Remove old copy-tool entries.
3. Add /Applications/copy-tool.app and enable it.
4. Restart copy-tool from /Applications.

This script uses a stable ad-hoc designated requirement by default. For the
most stable TCC behavior across machines and macOS updates, set
MACOS_CODESIGN_IDENTITY to a real Apple Development or Developer ID Application
certificate before running this script. Example:

  MACOS_CODESIGN_IDENTITY="Apple Development: Your Name (TEAMID)" npm run mac:install

NOTE
