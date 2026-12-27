# Test script for dev/hidden.sh: the accounts panel, with a launcher and games that are made up.
# Run with MOCK= and etherion.lua open.
. "$root/dev/accounts.sh"
target=$home/.local/state/relapsegtk/join-target.ini
for name in Alt Broken Main Other; do account $name; done
# The rows, from the bottom up.
other=893 main=859 broken=825 alt=791 act=1506 name=1256
# menu <row> <entry's place below the mouse>
menu() { drive rclick:$name,$1 wait:300 click:$((name + 20)),$(($1 + $2)) wait:200; }

sleep 2.2; drive click:1190,1030 wait:400 click:$act,$alt
until_ 5 "launch" last_is "--profile Alt --no-launch-ui"
until_ 5 "it runs" runs Alt
drive click:$act,$broken; until_ 5 "a launcher that fails" last_is "--profile Broken --no-launch-ui"
gone Broken || fail "Broken runs"
drive click:$act,$main wait:300 click:$act,$other
until_ 5 "two more" eval 'runs Main && runs Other'
sleep 1.5; shot running

menu $alt 28
until_ 9 "the server of a running account" grep -qx "job=0da8e4ed-0000-4000-8000-000000000001" "$target"
sleep 0.5; shot captured
menu $main 53
until_ 12 "relaunch into it" last_is "--profile Main --no-launch-ui -- roblox://placeId=42&gameInstanceId=0da8e4ed-0000-4000-8000-000000000001"
until_ 5 "it runs" runs Main

drive click:$act,$alt; until_ 9 "stop" gone Alt
grep -q "ran Alt relapse-ide-leave.luau" "$out/games.log" || fail "it didn't leave first"
runs Main && runs Other || fail "another one ended"
pgrep -f "mock_relapse.py $sock Alt" && fail "its game is still there"
ok "it left first, and only that one ended"

sleep 0.5; menu $alt 12
drive type:Main key:enter wait:300; shot taken
[ -d "$profiles/Alt" ] || fail "renamed to a taken name"
drive key:ctrl+a type:Alto key:enter wait:500
[ -d "$profiles/Alto" ] && [ ! -d "$profiles/Alt" ] || fail "rename"
ok "rename, but not to a taken name"
sleep 0.5; menu $alt 28; shot trash
drive key:enter; until_ 5 "move to trash" test ! -d "$profiles/Alto"
[ ! -d "$home/.local/share/relapse/profiles/Alto" ] && [ -d "$home/.local/share/Trash/files/Alto" ] || fail "not in the trash"
sleep 0.5; add=789; drive click:1529,$add wait:200 type:Fresh key:enter
until_ 3 "a new one" test -f "$profiles/Fresh/config.json"

drive key:escape wait:300 key:ctrl+a type:back key:ctrl+s wait:400
[ "$(cat "$lib/etherion.lua")" = back ] || fail "Esc doesn't give the cursor back"
ok "Esc closes it and gives the cursor back"
stop; sleep 0.5; runs Main && runs Other || fail "the games ended with the editor"
ok "games stay when the editor closes"
start; sleep 2; drive key:ctrl+shift+p wait:200 'type:stop all' key:enter wait:400; shot stop_all
drive key:enter; until_ 15 "Stop all" eval 'gone Main && gone Other'
sleep 0.5; shot end
grep -o "secret" "$out/app.log" && fail "a cookie was read"
true
