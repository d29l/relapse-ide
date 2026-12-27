#!/usr/bin/env bash
# Puts "Relapse IDE" into the app launcher, for the build in this folder. `remove` takes it out.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
entry=$data/applications/relapse-ide.desktop
icon=$data/icons/hicolor/scalable/apps/relapse-ide.svg

if [ "${1:-}" = remove ]; then
  rm -f "$entry" "$icon"
  echo "Removed."
  exit
fi

program=$root/target/release/relapse-ide
[ -x "$program" ] || { echo "Build it first: cargo build --release" >&2; exit 1; }
mkdir -p "$(dirname "$entry")" "$(dirname "$icon")"
cp "$root/dev/relapse-ide.svg" "$icon"
cat > "$entry" <<D
[Desktop Entry]
Type=Application
Name=Relapse IDE
Comment=Script editor for Relapse
Exec="$program" %F
Icon=relapse-ide
Terminal=false
Categories=Development;TextEditor;
Keywords=roblox;luau;script;
StartupWMClass=relapse-ide
D
update-desktop-database "$(dirname "$entry")" 2>/dev/null || true
echo "Added $entry"
