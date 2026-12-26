#!/usr/bin/env bash
# Runs the packaged Mac app the way a person would and keeps pictures of each step in shots/.
set -uxo pipefail
cd "$(dirname "$0")/.."; mkdir -p shots; app="$PWD/dist/mac/Quire PDF.app"; bad=0
shot() { sleep "${2:-3}"; screencapture -x "shots/$1.png"; }
running() { pgrep -f "Quire PDF.app/Contents/MacOS/quire" >/dev/null; }
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$app"
# Finder: launch with a file, then hand the running app a second one, then quit.
cp tests/fixtures/sample.pdf shots/first.pdf; cp tests/fixtures/form.pdf shots/second.pdf
open -a "$app" shots/first.pdf; shot 1-opened 8
open -a "$app" shots/second.pdf; shot 2-second 5
osascript -e 'tell application "Quire PDF" to quit'; sleep 3; running && { echo "DID NOT QUIT"; bad=1; pkill -f "Quire PDF.app"; }
# The same app with the debug build inside, which can replay input.
cargo build --locked; t=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
mkdir -p dbg; cp -R "$app" "dbg/Quire PDF.app"; dbg="$PWD/dbg/Quire PDF.app"; cp $t/debug/quire "$dbg/Contents/MacOS/quire"; codesign --force --sign - "$dbg"
export QUIRE_SCRIPT=$PWD/script.txt QUIRE_DATA=$PWD/dbg/data
"$dbg/Contents/MacOS/quire" > shots/debug.txt 2>&1 & sleep 5
open -a "$dbg" shots/first.pdf; sleep 5
# Replay input, and don't go on until the app says it has handled all of it (a busy machine can be slow).
play() {
  rm -f mark.ready; printf '%s; wait 15; shot %s/mark' "$2" "$PWD" > s.tmp; mv s.tmp script.txt
  for _ in $(seq 1 240); do [ -f mark.ready ] && break; sleep 0.5; done
  [ -f mark.ready ] || { echo "INPUT NOT HANDLED: $1"; bad=1; }
  shot "$1" "${3:-1}"
}
play 3-selected "drag 420 260 700 262"
play 4-editing "click 167 57; wait 20; dbl 400 260; wait 20; key End; type  Edited on a Mac."
# Quit in the middle of typing: the text must be kept and the app must ask.
osascript -e 'tell application id "io.github.i3llmx.quire" to quit'; shot 5-quit-asks 5
running || { echo "QUIT WITHOUT ASKING"; bad=1; }
play 6-cancelled "key Escape; wait 20"
play 7-print "key Ctrl+P" 8
pkill -f "Quire PDF.app"; sleep 1
cat ~/Library/Logs/DiagnosticReports/quire* 2>/dev/null | head -60 > shots/crash.txt; [ -s shots/crash.txt ] && bad=1
exit $bad
