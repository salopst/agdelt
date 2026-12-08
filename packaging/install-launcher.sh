#!/bin/sh
set -eu

repo_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
app_id="uk.yearl.agdelt"
data_dir="${XDG_DATA_HOME:-"$HOME/.local/share"}"
bin_dir="${XDG_BIN_HOME:-"$HOME/.local/bin"}"

# Ensure `agdelt` resolves cleanly for graphical launchers and Wayland app-id icon matching.
exec_path=""
if command -v agdelt >/dev/null 2>&1; then
    exec_path=$(command -v agdelt)
elif [ -x "$repo_root/target/release/agdelt" ]; then
    mkdir -p "$bin_dir"
    ln -sf "$repo_root/target/release/agdelt" "$bin_dir/agdelt"
    exec_path="$bin_dir/agdelt"
else
    exec_path="agdelt"
fi

for icon in "$repo_root"/assets/icons/hicolor/*/apps/"$app_id".*; do
    rel=${icon#"$repo_root/assets/icons/"}
    install -Dm644 "$icon" "$data_dir/icons/$rel"
done

mkdir -p "$data_dir/applications"
sed "s|^Exec=.*|Exec=$exec_path %f|" \
    "$repo_root/packaging/$app_id.desktop" \
    > "$data_dir/applications/$app_id.desktop"
chmod 644 "$data_dir/applications/$app_id.desktop"

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$data_dir/icons/hicolor" >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$data_dir/applications" >/dev/null 2>&1 || true
fi

echo "Installed $app_id desktop entry (Exec=$exec_path %f) and hicolor icons into $data_dir"
