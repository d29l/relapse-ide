# Test script for dev/hidden.sh: Execute in the right-click menus. Needs a library and @lib/folk.lua.
fail() { echo "FAIL $*"; shot failed; exit 1; }
sum() { sha256sum "$1" | cut -d' ' -f1; }
last() { grep '^ran' "$out/mock.log" | tail -1; }
count() { grep -c '^ran' "$out/mock.log" || true; }
ran() { sleep 0.3; [ "$(count)" = "$1" ] || fail "$2: $(count) runs"; [[ "$(last)" == *"$3"* ]] || fail "$2: $(last)"; echo "ok   $2"; }
echo 'print("a")' > "$lib/aa.lua"; printf '\xff\xfe' > "$lib/ab.lua"; echo text > "$lib/ac.txt"
drive wait:900; shot list

# Execute is the first entry everywhere, just under the mouse: aa.lua in the list, which has no tab.
drive rclick:70,632 wait:400; shot file
drive click:90,649 wait:700
ran 1 "a script in the list, without opening it" "aa.lua"
[[ "$(last)" == *"$(sum "$lib/aa.lua")"* ]] || fail "not what is in the file: $(last)"
drive rclick:70,660 wait:300 click:90,677 wait:600; shot unreadable
ran 1 "one that can't be read isn't sent" "aa.lua"
# Not in the menu of a file that is no script, or of a folder: see the pictures.
drive rclick:70,688 wait:400; shot text; drive key:escape
drive rclick:70,573 wait:400; shot folder; drive key:escape

# The code, a tab and a recent file: all with the unsaved text.
drive click:700,400 key:ctrl+end 'type:--x' wait:200 rclick:700,300 wait:400; shot code
drive click:720,317 wait:700; ran 2 "in the code" "folk.lua"; unsaved=$(last)
[[ "$unsaved" == *"$(sum "$lib/folk.lua")"* ]] && fail "the unsaved text wasn't sent"
drive rclick:212,61 wait:400; shot tab
drive click:232,78 wait:700; ran 3 "a tab" "folk.lua"; [ "$(last)" = "$unsaved" ] || fail "the tab: $(last)"
drive rclick:70,176 wait:400; shot recent
drive click:90,193 wait:700; ran 4 "a recent file" "folk.lua"; [ "$(last)" = "$unsaved" ] || fail "recent: $(last)"
grep -q -- "--x" "$lib/folk.lua" && fail "running wrote the file"
drive click:1430,1030 wait:400; shot accounts; drive key:escape
echo "ok   nothing was written"
