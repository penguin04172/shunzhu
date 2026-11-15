#!/bin/bash
# 在隔離環境跑一個 fcitx5（不影響系統設定），用 D-Bus 模擬應用程式打字。
# 用法：fcitx5/tests/run.sh [build 目錄]（預設 ~/shunzhu-build）
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
BUILD="${1:-$HOME/shunzhu-build}"
STAGE="$(mktemp -d)"
TMP="$(mktemp -d)"
trap 'rm -rf "$STAGE" "$TMP"' EXIT

DESTDIR="$STAGE" cmake --install "$BUILD" > /dev/null
ADDON_DIR="$(dirname "$(find "$STAGE" -name shunzhu.so | head -1)")"
SYS_ADDON_DIR="$(dirname "$(find /usr/lib -path '*fcitx5*' -name libdbus.so | head -1)")"

mkdir -p "$TMP/config/fcitx5" "$TMP/data"
cat > "$TMP/config/fcitx5/profile" <<EOF
[Groups/0]
Name=Default
Default Layout=us
DefaultIM=shunzhu

[Groups/0/Items/0]
Name=keyboard-us
Layout=

[Groups/0/Items/1]
Name=shunzhu
Layout=

[GroupOrder]
0=Default
EOF

export FCITX_ADDON_DIRS="$ADDON_DIR:$SYS_ADDON_DIR"
export XDG_DATA_DIRS="$(find "$STAGE" -type d -path '*/share' | head -1):/usr/share"
export XDG_CONFIG_HOME="$TMP/config"
export XDG_DATA_HOME="$TMP/data"
export SHUNZHU_TMP="$TMP"
unset DISPLAY WAYLAND_DISPLAY
dbus-run-session -- bash "$HERE/session.sh"
