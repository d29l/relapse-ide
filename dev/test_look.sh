# Test script for dev/hidden.sh: light, dark and following the desktop, with a made-up desktop portal.
is() { # name, look: compares the title bar
  shot "$1"
  python3 -I -c 'import sys
from PIL import Image
found = "light" if Image.open(sys.argv[1]).convert("L").getpixel((800, 20)) > 128 else "dark"
print("ok  " if found == sys.argv[3] else "FAIL", sys.argv[2])' "$out/$1.png" "$1" "$2"
}
bus=unix:path=$xdg/bus
DBUS_SESSION_BUS_ADDRESS=$bus dbus-daemon --session --nofork --address="$bus" >"$out/bus.log" 2>&1 & daemon=$!
trap 'kill $portal $daemon' EXIT
for _ in $(seq 30); do [ -S "$xdg/bus" ] && break; sleep 0.1; done
mkfifo "$base/look"
DBUS_SESSION_BUS_ADDRESS=$bus python3 -I "$root/dev/mock_portal.py" "$base/look" dark >"$out/portal.log" 2>&1 & portal=$!
sleep 0.7
stop; export APPENV="DBUS_SESSION_BUS_ADDRESS=$bus"; start
is "starts like the desktop" dark
echo light > "$base/look"; sleep 0.7; is "follows the desktop" light
drive click:1424,20 wait:400; shot settings
drive click:1164,206 wait:400; is "dark picked" dark
echo dark > "$base/look"; sleep 0.3; echo light > "$base/look"; sleep 0.7; is "a picked look stays" dark
stop; start; is "and survives a restart" dark
