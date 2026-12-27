# Test script for dev/hidden.sh: the Home page. Run without a file to open.
fail() { echo "FAIL $*"; shot failed; exit 1; }
session=$home/.local/state/relapse-ide/session.json settings=$home/.config/relapse-ide/settings.json
# Every tab's file name, or its unsaved text.
tabs() { python3 -I -c 'import json, sys; print(*[(tab["path"] or "").split("/")[-1] or repr(tab["unsaved"]) for tab in json.load(open(sys.argv[1]))["tabs"]])' "$session"; }
is() { sleep 1.3; [ "$(tabs)" = "$2" ] || fail "$1: $(tabs)"; echo "ok   $1"; }

drive type:lost key:f5 key:ctrl+s key:ctrl+f key:ctrl+g 'key:ctrl+\' 'key:ctrl+;' key:escape click:601,430 wait:300 type:one
is "nothing goes wrong without a script; New script" "'one'"
drive key:ctrl+w wait:300 key:tab key:enter wait:300
is "closing the last one" ""
shot closed
drive click:601,542 wait:300 'type:>folk' key:enter wait:500
is "All commands" "folk.lua"
drive click:48,61 wait:200 type:lost wait:100 click:139,61 wait:200 key:ctrl+end 'type:--two' key:ctrl+s wait:400
[ "$(tail -c 5 "$lib/folk.lua")" = --two ] || fail "Home and back"
grep -q lost "$lib/folk.lua" && fail "typed on Home, landed in the script"
echo "ok   Home and back to the script"
drive key:ctrl+w wait:300 click:601,514 wait:300; shot accounts
drive key:escape wait:200 click:851,430 wait:500
is "a recent script" "folk.lua"

stop; start; drive key:ctrl+home 'type:--three' key:ctrl+s wait:300
grep -q "^--three" "$lib/folk.lua" || fail "Home instead of the last tabs"
echo "ok   the last tabs come before Home"
drive key:ctrl+w wait:300 click:850,817 wait:300
grep -q '"home": *false' "$settings" || fail "the box"
stop; start; drive type:four
is "with the box off, an empty script as before" "'four'"
drive key:ctrl+a key:backspace; sleep 1.3; stop
sed -i 's/"home": *false/"home":true/' "$settings"
start; shot blank; drive type:five
is "an empty script isn't worth keeping: Home again" ""
stop; start "$lib/iy.lua"
is "a file that is passed" "iy.lua"
