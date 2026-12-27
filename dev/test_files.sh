# Test script for dev/hidden.sh: files and tabs. Nothing typed may ever get lost or overwritten.
# Needs a library from dev/make_library.py. Positions are for a 1560x1051 window.
fail() { echo "FAIL $*"; shot failed; exit 1; }
session=$home/.local/state/relapse-ide/session.json
new_file=62,501

drive click:$new_file wait:200 type:folk.lua key:enter wait:300; shot taken
[ "$(head -c5 "$lib/folk.lua")" = local ] || fail "a new file replaced one with the same name"
drive key:escape click:$new_file wait:200 type:made key:enter wait:500 'type:print(1)' key:ctrl+s wait:400
[ "$(cat "$lib/made.luau")" = "print(1)" ] || fail "new file: $(cat "$lib/made.luau")"
echo "ok   new file, and a taken name is refused"

drive key:ctrl+t wait:300 type:loose wait:200 key:ctrl+s wait:300 type:kept key:enter wait:600
[ "$(cat "$lib/kept.luau")" = loose ] || fail "saving a new tab"
echo "ok   a new tab is saved under a name"

# Killed without a goodbye: unsaved text is on disk within a second or so.
drive key:ctrl+t wait:300 type:unsaved1 wait:1600
stop kill; start; shot killed
python3 -I - "$session" <<'P' || fail "tabs after being killed"
import json, sys
tabs = json.load(open(sys.argv[1]))["tabs"]
names = [(tab["path"] or "").rsplit("/")[-1] for tab in tabs]
assert names == ["etherion.lua", "made.luau", "kept.luau", ""] and tabs[3]["unsaved"] == "unsaved1", (names, tabs[3])
P
echo "ok   unsaved text survives being killed"

# Unsaved text in a file that another program changes while the app is closed.
drive key:ctrl+shift+tab wait:300 key:ctrl+end type:mine; stop
[ "$(cat "$lib/kept.luau")" = loose ] || fail "closing wrote the file"
echo theirs > "$lib/kept.luau"
start; drive key:ctrl+s wait:400; shot conflict
[ "$(cat "$lib/kept.luau")" = theirs ] || fail "an old tab replaced a newer file without asking"
drive key:escape wait:200 key:ctrl+s wait:300 key:enter wait:500
[ "$(cat "$lib/kept.luau")" = loosemine ] || fail "saving mine: $(cat "$lib/kept.luau")"
echo "ok   a file changed meanwhile is never replaced without asking"

# A second start hands its file over.
"$bin" "$lib/folk.lua" >/dev/null 2>&1 & second=$!
sleep 1.5; ! kill -0 $second 2>/dev/null || { kill $second; fail "a second window opened"; }
drive key:ctrl+end 'type:--x' key:ctrl+s wait:500
grep -q -- "--x" "$lib/folk.lua" || fail "the second start's file wasn't opened"
echo "ok   a second start opens its file in the first window"

# From the list's menu, by keyboard: the last two entries are Rename and Move to trash.
drive rclick:70,688 wait:300 key:up key:up key:enter wait:300 type:song key:enter wait:600; shot renamed
drive key:ctrl+end type:--y key:ctrl+s wait:500
[ ! -e "$lib/folk.lua" ] && grep -q -- "--y" "$lib/song.lua" || fail "the tab didn't follow the renamed file"
echo "ok   an open tab follows a renamed file"
drive rclick:70,772 wait:300 key:up key:enter wait:300; shot trash
[ -e "$lib/song.lua" ] || fail "trashed without asking"
drive key:enter wait:800; shot trashed
[ ! -e "$lib/song.lua" ] && [ -e "$home/.local/share/Trash/files/song.lua" ] || fail "move to trash"
echo "ok   move to trash asks, and the file is in the trash"

# The star on the first recent file.
drive click:21,168 wait:1300; shot starred
python3 -I -c 'import json, sys; assert len(json.load(open(sys.argv[1]))["favourites"]) == 1' "$session" || fail "favourite"
echo "ok   favourite"
