# Test script for dev/hidden.sh: a script reaches the fake client, saving keeps hard links.
# Needs MOCK="Default Alt:never" and a library from dev/make_library.py; opens @lib/etherion.lua
fail() { echo "FAIL $*"; shot failed; exit 1; }
ln "$lib/etherion.lua" "$home/link.lua"
want() { sha256sum "$lib/etherion.lua" | cut -d' ' -f1; }

drive click:700,300 key:f5 wait:900
grep -q "ran Default etherion.lua .* $(want)" "$out/mock.log" || fail "F5: the script did not arrive as saved"
echo "ok   F5 runs the file"; shot ran

drive key:ctrl+end 'type:print("typed")' wait:200
before=$(want)
drive key:ctrl+enter wait:900
grep -q 'print("typed")' "$lib/etherion.lua" && fail "running wrote the file"
[ "$(grep -c 'ran Default etherion.lua' "$out/mock.log")" = 2 ] || fail "Ctrl+Enter did not run"
grep "ran Default etherion.lua" "$out/mock.log" | tail -1 | grep -q "$before" && fail "unsaved text was not what ran"
echo "ok   Ctrl+Enter runs unsaved text"; shot dirty

drive key:ctrl+s wait:600
grep -q 'print("typed")' "$lib/etherion.lua" || fail "Ctrl+S did not save"
[ "$(stat -c %h "$lib/etherion.lua")" = 2 ] && cmp "$lib/etherion.lua" "$home/link.lua" || fail "saving broke the hard link"
echo "ok   saving keeps the hard link"

echo 'print("from outside")' > "$lib/etherion.lua"
drive wait:1200; shot outside
drive key:f5 wait:900
grep "ran Default etherion.lua" "$out/mock.log" | tail -1 | grep -q "$(want)" || fail "an outside change was not run"
echo "ok   outside change is run"

# Clients without an account are in the list too. Only the one that isn't in a game is on.
drive click:1430,1030 wait:400; shot picker
before=$(grep -c '^ran' "$out/mock.log")
drive click:1256,887 wait:100 click:1256,921 wait:200 key:escape wait:200 key:f5 wait:700; shot not_yet
[ "$(grep -c '^ran' "$out/mock.log")" = "$before" ] || fail "a script went out with only a client on that isn't in a game"
echo "ok   nothing is sent while the only one that is on isn't in a game"
echo "files written outside its own folders:"
find "$home" -newer "$out/sway.log" -type f | sed "s|$home|~|" | grep -v "relapse-ide\|^~/link.lua\|scripts/etherion.lua\|mesa_shader\|radv" || echo "  none"
