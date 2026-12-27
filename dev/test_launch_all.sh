# Test script for dev/hidden.sh: "Launch all", with a launcher and games that are made up.
# Run with MOCK= and APPENV=RELAPSE_IDE_ATTACH_WAIT=3.
. "$root/dev/accounts.sh"
for name in Main Never Slow; do account $name; done
sleep 2.2; drive click:1190,1030 wait:400 click:1246,992; sleep 1; shot nowhere
[ ! -s "$launched" ] || fail "launched all without a game to join"
ok "Launch all wants a game to join"

# The cursor is in the field already.
drive 'type:https://www.roblox.com/games/606849621/Jailbreak' click:1246,992 wait:1500; shot queue
until_ 25 "Launch all goes on after one that never gets ready" runs Slow
grep -q "placeId=606849621" "$launched" || fail "no link"
[ "$(tail -4 "$launched" | cut -d' ' -f3 | tr '\n' ' ')" = "Main Never Never Slow " ] || fail "order"
python3 -I - "$launched" <<'P' || fail "it didn't wait for the one before"
import sys
at = [int(line.split()[0]) / 1e9 for line in open(sys.argv[1])][-4:]
sys.exit(not (at[1] - at[0] < 3 <= min(at[2] - at[1], at[3] - at[2])))
P
ok "in order, each after the one before"
sleep 0.5; shot running
