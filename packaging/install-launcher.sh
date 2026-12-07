#!/bin/sh
set -eu

repo_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
app_id="uk.yearl.agdelt"
data_dir="${XDG_DATA_HOME:-"$HOME/.local/share"}"

for icon in "$repo_root"/assets/icons/hicolor/*/apps/"$app_id".*; do
    rel=${icon#"$repo_root/assets/icons/"}
    install -Dm644 "$icon" "$data_dir/icons/$rel"
done

install -Dm644 \
    "$repo_root/packaging/$app_id.desktop" \
    "$data_dir/applications/$app_id.desktop"

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$data_dir/icons/hicolor" >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$data_dir/applications" >/dev/null 2>&1 || true
fi

echo "Installed $app_id desktop entry and hicolor icons into $data_dir"
