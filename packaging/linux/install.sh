#!/bin/sh
# Registers .iwbz with this user's desktop (#647). Run it from the release folder, beside the
# client: sh install.sh. It installs no files outside ~/.local/share and needs no root.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exe="$here/iwbtg-client"
if [ ! -x "$exe" ]; then
    echo "install.sh: iwbtg-client is not beside this script ($here)" >&2
    exit 1
fi

data=${XDG_DATA_HOME:-$HOME/.local/share}
apps="$data/applications"
mimes="$data/mime/packages"
mkdir -p "$apps" "$mimes"

# The desktop file's Exec must be the absolute path: the client does not live on PATH.
# Escape the sed replacement's special characters, since a folder name may hold them.
escaped=$(printf '%s' "$exe" | sed 's/[&\\|]/\\&/g')
sed "s|@EXE@|$escaped|g" "$here/iwbtg-client.desktop" > "$apps/iwbtg-client.desktop"
cp "$here/iwbtg-collection.xml" "$mimes/iwbtg-collection.xml"

update-mime-database "$data/mime" 2>/dev/null || true
update-desktop-database "$apps" 2>/dev/null || true
if command -v xdg-mime >/dev/null 2>&1; then
    xdg-mime default iwbtg-client.desktop application/x-iwbz
fi

echo "Registered .iwbz: double-click a package to open it in IWBTG Collection."
