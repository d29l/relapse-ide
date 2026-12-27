#!/usr/bin/env bash
# Runs the app in a hidden headless sway against a fake Relapse, then a test script.
#
#   dev/hidden.sh <out-dir> <test.sh> [file to open...]
#
# Own HOME and XDG folders, no session bus, fake sockets: never the real screen, settings,
# scripts or game. The test script gets: shot <name>, drive <steps...>, start [files], stop [kill], $home, $lib, $out.
# LUAU_LSP is the luau-lsp for suggestions ("" for none); without it the app would download its own.
# MOCK sets the fake clients ("Default Alt:never"; "" for none).
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
out=$(realpath -m "$1"); test=$(realpath "$2"); shift 2
bin=${BIN:-$root/target/release/relapse-ide}
mkdir -p "$out"
export out

# Short: socket paths can't be longer than 108 bytes.
base=$(mktemp -d "/run/user/$(id -u)/rih.XXXX")
export home=$base/home xdg=$base/xdg sock=$base/s lib=$base/home/.config/relapse/scripts
mkdir -p "$home/.config" "$home/.local/share" "$home/.local/state" "$home/.cache" "$xdg" "$sock" "$lib"
chmod 700 "$xdg"
pids=()
cleanup() { for p in $(cat "$base/app.pid" 2>/dev/null) "${pids[@]}"; do kill "$p" 2>/dev/null || true; done; wait 2>/dev/null || true; rm -rf "$base"; }
trap cleanup EXIT
if [ -n "${LIBRARY:-}" ]; then cp -r "$LIBRARY/." "$lib/"; fi

printf 'output HEADLESS-1 resolution 1560x1051\ndefault_border none\n' > "$base/sway.conf"
env -i HOME="$home" PATH=/usr/bin:/bin XDG_RUNTIME_DIR="$xdg" WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 \
  WLR_RENDERER=gles2 sway -c "$base/sway.conf" >"$out/sway.log" 2>&1 &
pids+=($!)
for _ in $(seq 50); do [ -S "$xdg/wayland-1" ] && break; sleep 0.1; done
[ -S "$xdg/wayland-1" ] || { echo "sway did not start"; tail "$out/sway.log"; exit 1; }

# Both ends are held open here, so the driver lives as long as this script.
mkfifo "$base/in" "$base/back"
XDG_RUNTIME_DIR=$xdg WAYLAND_DISPLAY=wayland-1 python3 -I "$root/dev/drive.py" "$base/in" "$base/back" 2>"$out/drive.log" &
pids+=($!)
exec 7>"$base/in" 8<"$base/back"

if [ -n "${MOCK-Default}" ]; then
  # shellcheck disable=SC2086
  python3 -I "$root/dev/mock_relapse.py" "$sock" ${MOCK-Default} >"$out/mock.log" 2>&1 &
  pids+=($!)
fi

if [ -n "${SETTINGS_FOR_ZED:-}" ]; then mkdir -p "$home/.config/zed"; cp "$SETTINGS_FOR_ZED" "$home/.config/zed/settings.json"; fi
files=()
for f in "$@"; do files+=("${f/#@lib/$lib}"); done
default_lsp=~/.cache/relapse-ide-dl/luau-lsp/bin/luau-lsp
[ -x "$default_lsp" ] || default_lsp=
export LUAU_LSP=${LUAU_LSP-$default_lsp}
export bin base root APPENV=${APPENV:-} WRAP=${WRAP:-} START=${START:-1.5}
# Starts the app and waits for its window (right after a build the program is still being written
# to disk). Tests can end it with `stop` and start it again.
start() {
  # shellcheck disable=SC2086
  env -i HOME="$home" PATH=/usr/bin:/bin XDG_RUNTIME_DIR="$xdg" WAYLAND_DISPLAY=wayland-1 \
    XDG_CONFIG_HOME="$home/.config" XDG_DATA_HOME="$home/.local/share" XDG_STATE_HOME="$home/.local/state" XDG_CACHE_HOME="$home/.cache" \
    RELAPSE_IDE_LUAU_LSP="$LUAU_LSP" DBUS_SESSION_BUS_ADDRESS=disabled: RELAPSE_IDE_SOCKET_DIR="$sock" RUST_BACKTRACE=1 $APPENV \
    $WRAP "$bin" "$@" >>"$out/app.log" 2>&1 7>&- 8<&- &
  app=$!; echo "$app" >"$base/app.pid"; export app
  for _ in $(seq 150); do has_window && break; sleep 0.1; done
  sleep "$START"
}
has_window() { swaymsg -t get_tree | grep -q '"app_id": "relapse-ide\|"app_id": "dev.zed'; }
# Closes the window like a click on its x does, or "kill": ends it without a goodbye.
stop() {
  app=$(cat "$base/app.pid")
  if [ "${1:-}" = kill ]; then kill -9 "$app"; else swaymsg -q kill; fi
  for _ in $(seq 50); do kill -0 "$app" 2>/dev/null || break; sleep 0.1; done
  ! kill -0 "$app" 2>/dev/null || { echo "the app did not end"; return 1; }
}
shot() { grim "$out/$1.png"; }
drive() {
  python3 -I -c 'import json, sys; print(json.dumps(sys.argv[1:]))' "$@" >&7
  local reply; read -r reply <&8 || { cat "$out/drive.log"; return 1; }
}
alive() { kill -0 "$(cat "$base/app.pid")" 2>/dev/null || { echo "the app ended $1"; tail -30 "$out/app.log"; exit 1; }; }
export -f start stop shot drive has_window
export XDG_RUNTIME_DIR=$xdg WAYLAND_DISPLAY=wayland-1
SWAYSOCK=$(ls "$xdg"/sway-ipc.*.sock); export SWAYSOCK
rm -f "$out/app.log"
start "${files[@]}"
alive early
bash -euo pipefail "$test"
alive "during the test"
