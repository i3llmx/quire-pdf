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
adb shell input swipe $((W/2)) $((H*30/100)) $((W/2)) $((H*30/100)) 900; shot 03-select 2
tap Highlight; shot 04-marked 2
tap Draw; adb shell input swipe $((W*20/100)) $((H*62/100)) $((W*75/100)) $((H*68/100)) 600; shot 05-draw 3
tap "Add text"; adb shell input tap $((W*20/100)) $((H*72/100)); sleep 2; adb shell input text "Hello%sfrom%sAndroid"; shot 06-typing 1; tap Add; shot 07-text 3
tap Edit; adb shell input tap $((W*30/100)) $((H*31/100)); shot 08-edit 3; tap "Edit text"; shot 09-edit-text 2; adb shell input keyevent BACK; adb shell input keyevent BACK; sleep 1
tap Sign; sleep 1; shot 10-sign 1; adb shell input swipe $((W*30/100)) $((H*48/100)) $((W*70/100)) $((H*52/100)) 500; tap Use; sleep 1; adb shell input tap $((W*50/100)) $((H*60/100)); shot 11-signed 3
tap Search; adb shell input text budget; adb shell input keyevent ENTER; shot 12-search 4; tap "Close search"
adb shell input swipe $((W/2)) $((H*88/100)) $((W/10)) $((H*88/100)) 300; tap Pages; shot 13-pages 4; tap Close
tap More; shot 14-menu 1; adb shell input keyevent BACK
adb shell input swipe $((W/2)) $((H*70/100)) $((W/2)) $((H*20/100)) 150; shot 15-scrolled 3
adb shell cmd uimode night yes; shot 16-dark 3
tap Back; shot 17-leave 2
adb logcat -d -b crash > shots/crash.txt; adb logcat -d | grep -iE "quire|AndroidRuntime|DEBUG  " | tail -200 > shots/log.txt
adb shell pidof $p || { echo "THE APP IS NOT RUNNING"; cat shots/crash.txt; exit 1; }
! grep -q "$p" shots/crash.txt
