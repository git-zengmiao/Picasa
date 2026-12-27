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

# AppKit 依据 .lproj 目录与 CFBundleLocalizations 判定应用支持的语言；本应用
# 文案在 i18n.rs 里自行本地化，但系统级控件（NSOpenPanel / NSSavePanel 的按钮、
# 标题，以及 .localized 标准目录的显示名）只会看 bundle 声明。缺了这些目录，
# 中文系统下打开对话框仍会显示英文与 Documents/Pictures 等物理目录名。
# InfoPlist.strings 按 Apple 规范使用 UTF-16LE + BOM。
RES="$APP/Contents/Resources"
for loc in zh-Hans zh-Hant en; do
    mkdir -p "$RES/$loc.lproj"
done
write_infoplist_strings() {
    {
        printf '\xff\xfe'
        iconv -f UTF-8 -t UTF-16LE <<EOF
CFBundleName = "Picasa";
CFBundleDisplayName = "Picasa";
CFBundleTypeName = "$2";
NSHumanReadableCopyright = "$3";
EOF
    } > "$RES/$1.lproj/InfoPlist.strings"
}
write_infoplist_strings zh-Hans "图片" "Picasa — macOS 原生看图工具"
write_infoplist_strings zh-Hant "圖片" "Picasa — macOS 原生看圖工具"
write_infoplist_strings en "Image" "Picasa — Native image viewer for macOS"
codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || true

echo "已生成：$APP"
