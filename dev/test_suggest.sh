# Test script for dev/hidden.sh: suggestions, warnings and the list of functions. Needs luau-lsp and an empty suggest.lua open.
fail() { echo "FAIL $*"; shot failed; exit 1; }
session=$home/.local/state/relapse-ide/session.json
file=$lib/suggest.lua
is() { drive key:ctrl+s wait:300; [ "$(cat "$file")" = "$2" ] || fail "$1: $(cat "$file")"; echo "ok   $1"; }
cursor() { python3 -I -c 'import json, sys; state = json.load(open(sys.argv[1])); print(state["tabs"][state["panes"][0]]["cursor"][0] + 1)' "$session"; }
says() { grep -q "$1" "$out/mock.log" || fail "the game was never asked: $1"; }

drive click:700,400 wait:1200 'type:game:GetServ' wait:400 key:enter wait:200 'type:"Playe' wait:400; shot service
drive key:enter wait:200
is "a method and a service" 'game:GetService("Players")'

drive key:ctrl+a 'type:workspace.' wait:700; shot game
drive type:car wait:300; shot spaces
drive key:enter wait:200
is "an object in the game, with a space in its name" 'workspace["My Car"]'
drive key:ctrl+a 'type:local z = workspace.Zombies' key:escape key:enter 'type:z.Wal' wait:700 key:enter wait:200
is "through a local" $'local z = workspace.Zombies\nz.Walker'
says "looked Default workspace.Zombies"
drive key:ctrl+a 'type:workspace.Baseplate.Anch' wait:700 key:enter wait:200
is "what the game says it is" 'workspace.Baseplate.Anchored'
drive key:ctrl+a 'type:workspace.Clo' wait:500 key:enter wait:200
is "a dot becomes a colon for a method" 'workspace:Clone()'
drive key:ctrl+a 'type:hookfunct' wait:400 key:enter wait:600; shot arguments
is "the cursor goes between the parentheses" 'hookfunction()'
drive type:print wait:300 key:escape
drive key:ctrl+a 'type:if a then' key:enter type:end key:enter type:x key:escape
is "Enter after a keyword is a new line" $'if a then\nend\nx'
drive key:ctrl+a key:backspace 'type:local abc = 1' key:enter 'type:print(abc' wait:400 key:right key:enter type:1 key:escape
is "nothing is suggested in place of a whole name" $'local abc = 1\nprint(abc)\n1'

drive key:ctrl+a key:backspace 'type:local unused = 1' key:enter 'type:prnt("a") ' key:enter 'type:game:GetService("Playrs")' key:escape key:enter 'type:print(syn and syn.request) ' key:enter 'type:wait(1) ' wait:1500
drive click:290,861 wait:300; shot warnings
drive click:400,861 wait:200

drive key:ctrl+a key:backspace key:ctrl+s wait:400
python3 -I - > "$file" <<'P'
print("local function first()\n\tprint(1)\nend\n\nlocal M = {\n\topen = function(self)\n\t\treturn 1\n\tend,\n}\nfunction M:second(a)\n\tlocal inner = function()\n\t\treturn a\n\tend\n\treturn inner\nend\nM.third = function() end\ngame.Loaded:Connect(function() end)")
P
drive wait:1200 click:700,170 wait:500; shot function
drive key:ctrl+shift+o wait:400; shot outline
drive type:inn wait:200 key:enter wait:1300
[ "$(cursor)" = 11 ] || fail "inner is in line 11, not $(cursor)"
drive key:ctrl+shift+o wait:300 key:up key:up key:enter wait:1300
[ "$(cursor)" = 6 ] || fail "open is in line 6, not $(cursor)"
drive key:ctrl+shift+o wait:300 key:escape wait:200 key:down wait:1300
[ "$(cursor)" = 7 ] || fail "Esc gives the cursor back, but it is in line $(cursor)"
echo "ok   the list of functions"
