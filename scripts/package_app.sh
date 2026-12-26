#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

cargo build --release

APP="$ROOT/target/release/Picasa.app"
# 清理旧的小写包名产物，避免误开旧应用
rm -rf "$APP" "$ROOT/target/release/picasa.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$ROOT/assets/Info.plist" "$APP/Contents/Info.plist"
cp "$ROOT/assets/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"
cp "$ROOT/target/release/picasa" "$APP/Contents/MacOS/picasa"
chmod +x "$APP/Contents/MacOS/picasa"
codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || true

echo "已生成：$APP"
