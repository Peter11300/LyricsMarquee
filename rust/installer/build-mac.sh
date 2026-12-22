#!/bin/bash
# Builds LyricsMarquee.app and the disk image into rust/target/dist. Needs cargo, node and Xcode's command line tools.
#   installer/build-mac.sh [aarch64|x86_64]
# Without a developer certificate the program is only signed for itself: macOS asks before it opens a downloaded one.
set -euo pipefail
cd "$(dirname "$0")/.."

arch=${1:-aarch64}
case $arch in
  aarch64) label=arm64 ;;
  x86_64) label=x64 ;;
  *) echo "unknown processor: $arch" >&2; exit 1 ;;
esac
target=$arch-apple-darwin
export MACOSX_DEPLOYMENT_TARGET=13.0

cargo build --release --locked --target "$target"
version=$(cargo metadata --no-deps --format-version 1 | node -p 'JSON.parse(require("fs").readFileSync(0, "utf8")).packages[0].version')
dist=$PWD/target/dist
work=$(mktemp -d)
trap 'rm -r "$work"' EXIT
folder=$work/LyricsMarquee
app=$folder/LyricsMarquee.app
mkdir -p "$dist" "$app/Contents/MacOS" "$app/Contents/Resources"

cp "target/$target/release/lyrics-marquee" "$app/Contents/MacOS/LyricsMarquee"
cp ../LICENSE "$app/Contents/Resources/LICENSE.txt"
node installer/licenses.js "$app/Contents/Resources/THIRD-PARTY-LICENSES.txt" "$target"

icons=$work/icon.iconset
mkdir "$icons"
for size in 16 32 128 256; do
  sips -z $size $size ../assets/icon.png --out "$icons/icon_${size}x${size}.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) ../assets/icon.png --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
cp ../assets/icon.png "$icons/icon_512x512.png"
iconutil -c icns "$icons" -o "$app/Contents/Resources/icon.icns"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>com.lyricsmarquee.app</string>
  <key>CFBundleName</key><string>LyricsMarquee</string>
  <key>CFBundleExecutable</key><string>LyricsMarquee</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleDevelopmentRegion</key><string>zh-Hant</string>
  <key>CFBundleLocalizations</key><array><string>zh-Hant</string><string>zh-Hans</string><string>en</string><string>ja</string></array>
  <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
  <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSAppleEventsUsageDescription</key><string>LyricsMarquee 需要知道 Spotify、Apple Music 或瀏覽器正在播放哪首歌，才能顯示同步歌詞。</string>
</dict>
</plist>
PLIST
plutil -lint -s "$app/Contents/Info.plist"
# Why macOS asks for permission, in the language of the user
reason() {
  mkdir "$app/Contents/Resources/$1.lproj"
  printf 'NSAppleEventsUsageDescription = "%s";\n' "$2" > "$app/Contents/Resources/$1.lproj/InfoPlist.strings"
  plutil -lint -s "$app/Contents/Resources/$1.lproj/InfoPlist.strings"
}
reason zh-Hant 'LyricsMarquee 需要知道 Spotify、Apple Music 或瀏覽器正在播放哪首歌，才能顯示同步歌詞。'
reason zh-Hans 'LyricsMarquee 需要知道 Spotify、Apple Music 或浏览器正在播放哪首歌，才能显示同步歌词。'
reason en 'LyricsMarquee needs to know what Spotify, Apple Music or your browser is playing to show its lyrics.'
reason ja 'LyricsMarquee が歌詞を表示するには、Spotify、Apple Music、またはブラウザで再生中の曲を知る必要があります。'
codesign --force --sign - --identifier com.lyricsmarquee.app "$app"
codesign --verify --strict "$app"

ln -s /Applications "$folder/Applications"
image=$dist/LyricsMarquee-$version-$label.dmg
hdiutil create -quiet -ov -fs HFS+ -format ULFO -volname "LyricsMarquee $version" -srcfolder "$folder" "$image"
(cd "$dist" && shasum -a 256 "$(basename "$image")" > "$(basename "$image").sha256")
[ ! -d "$dist/LyricsMarquee.app" ] || rm -r "$dist/LyricsMarquee.app"
ditto "$app" "$dist/LyricsMarquee.app"
du -k "$image" "$dist/LyricsMarquee.app/Contents/MacOS/LyricsMarquee"
