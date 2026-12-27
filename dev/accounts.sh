# Sourced by test scripts for dev/hidden.sh: accounts and a launcher that stands in for the real one.
# It holds the account's lock like that does, and opens a fake client.
launched=$home/launched
mkdir -p "$home/.local/bin"; : >"$launched"
cat >"$home/.local/bin/relapse-launcher" <<END
#!/usr/bin/env bash
echo "\$(date +%s%N) \$*" >>'$launched'
[ "\$2" = Broken ] && { echo "Sober is not installed." >&2; exit 1; }
spec=\$2; [ "\$2" = Never ] && spec=Never:never; [ "\$2" = Slow ] && spec=Slow:wait=2
exec flock -x "$home/.local/share/relapse/profiles/\$2/.lock" \\
  bash -c 'python3 -I "$root/dev/mock_relapse.py" "$sock" "\$1" >>"$out/games.log" 2>&1 & echo \$! >>"$home/games"; wait; exit' _ "\$spec"
END
chmod +x "$home/.local/bin/relapse-launcher"; : >"$out/games.log"
# They outlive the app, on purpose.
trap 'pkill -f "$sock" || true; pkill -f "$home/.local/share/relapse" || true' EXIT
# account <name> [roblox name]
account() {
  local data=$home/.local/share/relapse/profiles/$1 config=$home/.config/relapse/profiles/$1
  mkdir -p "$data" "$config"
  echo "{\"dataDir\": \"$data\", \"override\": {}}" >"$config/config.json"
  if [ -n "${2:-}" ]; then echo "{\"username\": \"$2\", \"display_name\": \"$2\", \"cookie\": \"secret\"}" >"$data/account.json"; fi
}
runs() { ! flock -n "$home/.local/share/relapse/profiles/$1/.lock" true; }
fail() { echo "FAIL $*"; shot failed; cat "$launched"; tail -5 "$out/app.log"; exit 1; }
ok() { echo "ok   $*"; }
# until_ <seconds> <what> <command...>
until_() { local end=$((SECONDS + $1)) what=$2; shift 2; while ! "$@"; do [ $SECONDS -lt $end ] || fail "$what"; sleep 0.1; done; ok "$what"; }
gone() { ! runs "$1"; }
last_is() { [ "$(tail -1 "$launched" | cut -d' ' -f2-)" = "$1" ]; }
profiles=$home/.config/relapse/profiles
