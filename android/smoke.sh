#!/usr/bin/env bash
# Drives the installed app on an emulator and saves a picture of each step in shots/.
set -uxo pipefail
apk=$1; mkdir -p shots; p=io.github.i3llmx.quire
shot() { sleep "${2:-2}"; adb exec-out screencap -p > "shots/$1.png"; }
# Tap a control by its label, wherever it is.
tap() { adb shell uiautomator dump /sdcard/u.xml >/dev/null 2>&1; adb pull -q /sdcard/u.xml u.xml; python3 - "$1" <<'PY' > at || { echo "NOT FOUND: $1"; return 1; }
import re,sys
s=open('u.xml',encoding='utf8').read(); w=sys.argv[1]
for n in re.findall(r'<node [^>]*>',s):
    if re.search(r'(text|content-desc)="%s"'%re.escape(w),n):
        a,b,c,d=map(int,re.search(r'bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"',n).groups()); print((a+c)//2,(b+d)//2); break
else: sys.exit(1)
PY
adb shell input tap $(cat at); }
adb install -r "$apk" || exit 1
adb logcat -c
adb push tests/fixtures/sample.pdf /sdcard/Download/sample.pdf
adb shell am start -W -n $p/.HomeActivity; shot 01-home 3
adb shell am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d file:///sdcard/Download/sample.pdf >/dev/null
adb shell content call --uri content://media/external/file --method scan_volume --arg external_primary >/dev/null; sleep 3
id=$(adb shell content query --uri content://media/external/file --projection _id --where "\"_display_name='sample.pdf'\"" | sed -n 's/.*_id=\([0-9]*\).*/\1/p' | head -1)
adb shell am start -W -a android.intent.action.VIEW -t application/pdf -d content://media/external/file/$id --grant-read-uri-permission $p/.DocActivity; shot 02-open 6
size=$(adb shell wm size | grep -oE '[0-9]+x[0-9]+' | tail -1); W=${size%x*}; H=${size#*x}
at() { echo "$((W*$1/100)) $((H*$2/100))"; }
adb shell input swipe $(at 50 19) $(at 50 19) 900; shot 03-select 2
tap Highlight; shot 04-marked 2
tap Draw; adb shell input swipe $(at 20 58) $(at 75 64) 600; shot 05-draw 3
tap "Add text"; adb shell input tap $(at 20 50); sleep 2; adb shell input text "Hello%sfrom%sAndroid"; shot 06-typing 1; tap Add; shot 07-text 3
tools() { adb shell input swipe $(at $1 94) $(at $2 94) 400; sleep 1; }
tools 90 10; tap Edit; adb shell input tap $(at 40 19); shot 08-edit 3; tap "Edit text"; shot 09-edit-text 2
adb shell input keyevent KEYCODE_MOVE_HOME; adb shell input text "Yes.%s"; tap Save; shot 10-edited 3
tools 10 90; tap Sign; shot 11-sign 2; adb shell input swipe $(at 30 45) $(at 50 52) 300; adb shell input swipe $(at 50 52) $(at 70 44) 300; tap Use; sleep 1; adb shell input tap $(at 60 56); shot 12-signed 3
adb shell input swipe $(at 60 56) $(at 40 50) 600; shot 13-moved 3
tap Search; adb shell input text budget; adb shell input keyevent ENTER; shot 14-search 4; tap "Close search"
tools 90 10; tap Redact; adb shell input swipe $(at 10 23) $(at 50 24) 500; shot 15-redact 1; tap "Remove 1 area"; sleep 1; tap Remove; shot 16-redacted 4
tools 90 10; tap Pages; sleep 3; tap "Page 2"; tap Rotate; shot 17-pages 3; tap Close
tap More; shot 18-menu 1; adb shell input keyevent BACK
adb shell cmd uimode night yes; shot 19-dark 4; adb shell cmd uimode night no; sleep 3
tap Save; shot 20-saving 4; tap Save || tap SAVE; shot 21-saved 5
adb shell ls -la /sdcard/Download /sdcard/Documents; for f in $(adb shell ls /sdcard/Download | tr -d '\r' | grep pdf | tr ' ' '?'); do adb pull "/sdcard/Download/$f" shots/ ; done
adb shell am start -W -n $p/.HomeActivity; shot 22-recent 3
# a form, filled in by touch
adb push tests/fixtures/form.pdf /sdcard/Download/form.pdf; adb shell content call --uri content://media/external/file --method scan_volume --arg external_primary >/dev/null; sleep 3
id=$(adb shell content query --uri content://media/external/file --projection _id --where "\"_display_name='form.pdf'\"" | sed -n 's/.*_id=\([0-9]*\).*/\1/p' | head -1)
adb shell am start -W -a android.intent.action.VIEW -t application/pdf -d content://media/external/file/$id --grant-read-uri-permission $p/.DocActivity; shot 23-form 4
adb shell input tap $(at 40 17); sleep 2; adb shell input text Amira; tap Done; sleep 2; adb shell input tap $(at 19 21); sleep 2; adb shell input tap $(at 40 24); shot 24-choice 2; tap Paris; shot 25-filled 3
adb logcat -d -b crash > shots/crash.txt; adb logcat -d | grep -iE "quire|AndroidRuntime|DEBUG  " | tail -200 > shots/log.txt
adb shell pidof $p || { echo "THE APP IS NOT RUNNING"; cat shots/crash.txt; exit 1; }
! grep -q "$p" shots/crash.txt
