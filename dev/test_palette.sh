# Test script for dev/hidden.sh: the palette, jump hints and what only it can do. Needs etherion.lua open.
fail() { echo "FAIL $*"; shot failed; exit 1; }
session=$home/.local/state/relapse-ide/session.json
file=$lib/etherion.lua
is() { [ "$(cat "$file")" = "$2" ] || fail "$1: $(cat "$file")"; echo "ok   $1"; }
state() { python3 -I -c 'import json, sys; state = json.load(open(sys.argv[1])); print(eval(sys.argv[2], {"state": state}))' "$session" "$1"; }

drive click:700,400 key:ctrl+a type:one wait:100 key:shift+home key:ctrl+shift+p wait:300; shot palette
drive type:surround key:enter wait:200 type:two key:ctrl+s wait:400
is "surround, and the text stays selected" '"two"'

drive key:ctrl+a 'type:first second third' key:ctrl+shift+p wait:200 type:vim key:enter wait:300; shot hints
# The nearest word is "third" (aa), then "second" (ab).
drive type:ab wait:200 type:X key:ctrl+s wait:400
is "jump hints" 'first Xsecond third'
drive 'key:ctrl+;' wait:200 key:escape wait:100 type:Y key:ctrl+s wait:400
is "Esc ends them" 'first XYsecond third'

drive key:f1 wait:200 key:escape wait:200 type:Z key:ctrl+s wait:400
is "Esc closes the palette and gives the cursor back" 'first XYZsecond third'

drive key:f1 wait:200 'type:>folk' wait:300; shot files
drive key:enter wait:1500
[[ $(state 'state["tabs"][state["panes"][0]]["path"]') = */folk.lua ]] || fail "quick file"
echo "ok   quick file"

drive key:f1 wait:200 'type:output console' key:enter wait:1200; shot closed
[ "$(state 'state["output"]')" = 34.0 ] || fail "output is $(state 'state["output"]')"
drive key:f1 wait:200 'type:problems' key:enter wait:1200; shot opened
[ "$(state 'state["output"]')" = 165.0 ] || fail "output is $(state 'state["output"]')"
echo "ok   the output closes and opens"
