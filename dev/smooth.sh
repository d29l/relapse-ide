# Test script for dev/hidden.sh with APPENV="ZED_MEASUREMENTS=1": time per frame while
# scrolling and typing. The app prints one "frame duration" line for each frame it draws.
part() {
  local from; from=$(wc -l < "$out/app.log")
  "${@:2}"
  tail -n +$((from + 1)) "$out/app.log" | sed -n 's/.*frame duration: //p' | python3 -I -c '
import re, sys
unit = {"ns": 1e-6, "µs": 1e-3, "ms": 1, "s": 1e3}
t = sorted(float(m[1]) * unit[m[2]] for m in (re.match(r"([\d.]+)(\D+)", line.strip()) for line in sys.stdin) if m)
print(f"{sys.argv[1]:26} {len(t):4} frames   middle {t[len(t)//2]:5.1f} ms   95% {t[int(len(t)*.95)]:5.1f} ms   worst {t[-1]:5.1f} ms" if t else sys.argv[1] + " no frames")' "$1"
}
drive click:500,400 wait:300
part "slow scroll, 3 s"        drive scroll:15x190@16
part "fast fling, 2 s"   drive scroll:500x120@16
part "back up, 2 s"      drive scroll:-500x120@16
drive click:600,400 key:end wait:200
part "typing"            drive "type:local answer = game:GetService(\"Players\").LocalPlayer.Name .. tostring(42) end end"
part "new lines, undo"   drive key:enter wait:60 key:enter wait:60 key:ctrl+z wait:60 key:ctrl+z wait:60 key:ctrl+z wait:200
part "end of file, back" drive key:ctrl+end wait:200 key:ctrl+home wait:200 key:ctrl+end wait:200 key:ctrl+home wait:200
shot smooth
