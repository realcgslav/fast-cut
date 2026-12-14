#!/usr/bin/env bash
# Installs Fast Cut for the current user: ~/.local/bin plus an application menu entry.
# Uninstall: ./install.sh --uninstall
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
bin="$HOME/.local/bin"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$bin/fast-cut" "$apps/fast-cut.desktop"
  echo "Fast Cut removed. Projects and settings are kept in ~/.local/share/fastcut."
  exit 0
fi
install -Dm755 "$here/fast-cut" "$bin/fast-cut"
install -Dm644 "$here/fast-cut.desktop" "$apps/fast-cut.desktop"
sed -i "s|^Exec=fast-cut|Exec=$bin/fast-cut|" "$apps/fast-cut.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$apps" 2>/dev/null || true
echo "Installed $bin/fast-cut (\"Fast Cut\" in the application menu)."
