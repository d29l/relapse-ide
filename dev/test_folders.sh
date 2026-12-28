# Test script for dev/hidden.sh: another folder in the sidebar. Needs a library and @lib/folk.lua.
fail() { echo "FAIL $*"; shot failed; exit 1; }
session=$home/.local/state/relapse-ide/session.json
# The folder that is shown, as remembered.
shown() { python3 -I -c 'import json, sys; print(json.load(open(sys.argv[1]))["folder"])' "$session"; }
is_shown() { sleep 1.3; [ "$(shown)" = "$1" ] || fail "$2: $(shown)"; echo "ok   $2"; }
new_file=62,501
other=$home/Projects/hub
mkdir -p "$other/src/deep" "$home/Projects/empty"
echo 'print("main")' > "$other/main.luau"; echo 'print("tool")' > "$other/src/tool.lua"
echo '# Hub' > "$other/README.md"

# A second start hands a folder over; the tab stays.
"$bin" "$other" >/dev/null 2>&1 || true
is_shown "$other" "a folder is opened"; shot opened
drive click:$new_file wait:200 type:made key:enter wait:500 'type:print(1)' key:ctrl+s wait:500
[ "$(cat "$other/made.luau")" = "print(1)" ] || fail "a new file in it"
echo "ok   a new file lands in it"
drive key:ctrl+p wait:200 type:tool wait:300; shot search
drive key:enter wait:500 key:ctrl+end 'type:--x' key:ctrl+s wait:500
grep -q -- "--x" "$other/src/tool.lua" || fail "search and edit"
echo "ok   search finds and opens its files"
drive key:ctrl+p wait:200 type:etherion wait:400; shot not_here; drive key:escape

# Back to the scripts through the list. It starts at the folder that is shown.
drive click:30,542 wait:400; shot menu
drive click:30,542 wait:300; shot menu_closed
drive click:30,542 wait:300 key:up key:enter
is_shown None "back to the scripts"; shot scripts
drive key:ctrl+w wait:200 key:ctrl+w wait:200 key:ctrl+end type:--s key:ctrl+s wait:500
grep -q -- "--s" "$lib/folk.lua" || fail "the scripts' tab"

# A tab that was opened from elsewhere, before its folder was.
"$bin" "$other/main.luau" >/dev/null 2>&1 || true
sleep 0.5; drive click:30,542 wait:300 key:down key:enter
is_shown "$other" "the list remembers it"
drive rclick:60,630 wait:300 key:up key:up key:enter wait:300 key:ctrl+a type:start.luau key:enter wait:900; shot renamed
drive key:ctrl+end type:--y key:ctrl+s wait:500
[ ! -e "$other/main.luau" ] && grep -q -- "--y" "$other/start.luau" || fail "the tab didn't follow"
echo "ok   its tab follows a renamed file"

# A folder inside the one that is shown, an empty one, and one that is gone at the next start.
"$bin" "$other/src" >/dev/null 2>&1 || true
is_shown "$other/src" "a folder inside it"; shot inside
"$bin" "$home/Projects/empty" >/dev/null 2>&1 || true
is_shown "$home/Projects/empty" "an empty folder"; shot empty
stop; start; [ "$(shown)" = "$home/Projects/empty" ] || fail "after a restart"
shot restarted; stop; rmdir "$home/Projects/empty"; start
is_shown None "a folder that is gone: the scripts again"; shot gone
python3 -I -c 'import json, sys; assert "empty" not in str(json.load(open(sys.argv[1]))["last_folders"])' "$session" || fail "it is still in the list"
