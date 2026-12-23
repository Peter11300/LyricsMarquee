#!/bin/bash
# Installs the last Electron version, replaces it with the disk images in target/dist and uses the program.
# It changes the installed program and the settings of the current user, so it only runs on a CI computer.
#   installer/upgrade-test-mac.sh
set -euo pipefail
[ -n "${GITHUB_ACTIONS:-}" ] || { echo 'Only for GitHub Actions: this replaces the LyricsMarquee installed on this computer' >&2; exit 1; }
cd "$(dirname "$0")/.."

old_url=https://github.com/Peter11300/LyricsMarquee/releases/download/v2.0.0/LyricsMarquee-2.0.0-arm64.dmg
old_hash=8fb1e123ab12c0647655e9065a6d945397ca5ca59154ee81cfb0a5b31dc02ed9
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
dist=$PWD/target/dist
app=/Applications/LyricsMarquee.app
data="$HOME/Library/Application Support/lyrics-marquee"
work=$(cd "$(mktemp -d)" && pwd -P) # as pgrep shows it

check() { # what, command...
  local what=$1; shift
  "$@" || { echo "FAILED: $what"; ls -la "$data" || true; cat "$data/app-error.log" 2>/dev/null || true; exit 1; }
  echo "ok - $what (at $SECONDS s)"
}
wait_until() { # what, seconds, command...
  local what=$1 end=$((SECONDS + $2)); shift 2
  until "$@"; do
    [ $SECONDS -lt $end ] || check "$what" false
    sleep 0.5
  done
  echo "ok - $what (at $SECONDS s)"
}
# The program itself, without the helpers of Electron
count() { pgrep -f "^$1/Contents/MacOS/LyricsMarquee" | wc -l | tr -d ' '; }
runs() { [ "$(count "$1")" = "$2" ]; }
is() { [ "$1" = "$2" ]; }
version_of() { /usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$1/Contents/Info.plist"; }
has_kept_settings() {
  node -e '
    const read = (name) => JSON.parse(require("fs").readFileSync(`${process.argv[1]}/${name}`, "utf8"));
    const s = read("settings.json");
    process.exit(s.fontSize === 32 && s.language === "en" && read("track-offsets.json")["some song"] === 1.5 ? 0 : 1);
  ' "$data"
}
log_is_without() { ! grep -q "$1" "$data/app-error.log" 2>/dev/null; }
# As the Finder does it: disk image, program in it, folder to put it into
put() {
  local at=$work/image
  mkdir -p "$at" "$3"
  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$at" "$1"
  rm -rf "$3/$2"
  ditto "$at/$2" "$3/$2"
  hdiutil detach -quiet "$at" || { sleep 3; hdiutil detach -quiet -force "$at"; }
}

echo '--- the disk images'
for both in arm64:arm64 x64:x86_64; do
  put "$dist/LyricsMarquee-$version-${both%%:*}.dmg" LyricsMarquee.app "$work/${both%%:*}"
  new=$work/${both%%:*}/LyricsMarquee.app
  check "${both%%:*}: built for ${both##*:}" is "$(lipo -archs "$new/Contents/MacOS/LyricsMarquee")" "${both##*:}"
  check "${both%%:*}: version $version" is "$(version_of "$new")" "$version"
  check "${both%%:*}: the signature fits" codesign --verify --strict "$new"
done

echo '--- the old version, open and with settings of its own'
curl -fsSL -o "$work/old.dmg" "$old_url"
check 'the old disk image is the released one' is "$(shasum -a 256 "$work/old.dmg" | cut -d' ' -f1)" "$old_hash"
put "$work/old.dmg" LyricsMarquee.app /Applications
check 'the Electron version is installed' test -e "$app/Contents/Resources/app.asar"
mkdir -p "$data"
# Without looking for updates: it would find one and ask, and then it cannot end by itself (see below)
echo '{"fontSize":32,"language":"en","autoCheckUpdates":false}' > "$data/settings.json"
echo '{"some song":1.5}' > "$data/track-offsets.json"
# Now and then the old version has not ended when the program stops waiting for it, and is stopped: in 2 of 12 runs, and
# both passed when they were repeated. So it gets three tries. If asking it had no effect, none of them would pass.
for try in 1 2 3; do
  echo "--- the new version, opened from another folder while the old one is still open (try $try)"
  rm -f "$data/app-error.log"
  open "$app"
  wait_until 'the Electron version is running' 60 runs "$app" 1
  sleep 20 # it is through with its start, as it is for a user
  open "$work/arm64/LyricsMarquee.app"
  wait_until 'the new version is running' 30 runs "$work/arm64/LyricsMarquee.app" 1
  wait_until 'the Electron version has ended for it' 20 runs "$app" 0
  sleep 5
  check 'the new version keeps running' runs "$work/arm64/LyricsMarquee.app" 1
  check 'the settings and the timing of songs are kept' has_kept_settings
  check 'nothing broke down' log_is_without 'did not end\|panic'
  pkill -f "^$work/arm64/LyricsMarquee.app/Contents/MacOS/LyricsMarquee"
  wait_until 'it has ended' 10 runs "$work/arm64/LyricsMarquee.app" 0
  if log_is_without 'had to be stopped'; then break; fi
  echo "it was stopped before it had ended by itself (try $try)"
done
check 'it ended when it was asked to' log_is_without 'had to be stopped'

echo '--- the same while the old one hears nothing, as when it asks whether to install the new version'
open "$app"
wait_until 'the Electron version is running' 60 runs "$app" 1
sleep 10
pkill -STOP -f "^$app/Contents/MacOS/LyricsMarquee"
open "$work/arm64/LyricsMarquee.app"
wait_until 'the new version is running' 30 runs "$work/arm64/LyricsMarquee.app" 1
wait_until 'the Electron version was stopped for it' 20 runs "$app" 0
sleep 5
check 'the new version keeps running' runs "$work/arm64/LyricsMarquee.app" 1
check 'the settings and the timing of songs are kept' has_kept_settings
check 'it is in the log' grep -q 'another version had to be stopped' "$data/app-error.log"
pkill -f "^$work/arm64/LyricsMarquee.app/Contents/MacOS/LyricsMarquee"
wait_until 'it has ended' 10 runs "$work/arm64/LyricsMarquee.app" 0

echo '--- put in the place of the old one'
put "$dist/LyricsMarquee-$version-arm64.dmg" LyricsMarquee.app /Applications
check 'nothing of the Electron version is left' test ! -e "$app/Contents/Resources/app.asar"
open "$app"
wait_until 'the new version is running' 30 runs "$app" 1
sleep 8
open -n "$app" # once more
sleep 3
check 'there is one of it, also when it is opened twice' runs "$app" 1
check 'the settings and the timing of songs are kept' has_kept_settings
check 'nothing broke down' log_is_without panic
osascript -e 'quit app id "com.lyricsmarquee.app"' || pkill -f "^$app/Contents/MacOS/LyricsMarquee"
wait_until 'it has ended' 10 runs "$app" 0

echo '--- the one for Intel'
if arch -x86_64 /usr/bin/true 2>/dev/null; then
  LYRICSMARQUEE_DATA_DIR=$work/intel "$work/x64/LyricsMarquee.app/Contents/MacOS/LyricsMarquee" &
  intel=$!
  sleep 10
  check 'it runs with Rosetta' kill -0 "$intel"
  check 'nothing broke down' bash -c '! grep -q panic "$1" 2>/dev/null' _ "$work/intel/app-error.log"
  kill "$intel"
else
  echo 'skipped: this computer has no Rosetta'
fi
echo "The update from 2.0.0 to $version works."
