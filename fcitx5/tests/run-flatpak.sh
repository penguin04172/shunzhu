#!/bin/bash
# 測試已安裝的 Flatpak 版順注：在獨立的 D-Bus session 啟動 Flatpak fcitx5，用 D-Bus 模擬打字。
# 會暫時改寫 ~/.var/app/org.fcitx.Fcitx5/config/fcitx5/profile，結束後還原。
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
CFG="$HOME/.var/app/org.fcitx.Fcitx5/config/fcitx5"
# 使用者學習檔也先移開：測試會選字、學習，不能污染真正的學習紀錄，也不能被它影響
USERDATA="$HOME/.var/app/org.fcitx.Fcitx5/data/fcitx5/shunzhu/user.tsv"
mkdir -p "$CFG"
BACKUP=""
if [ -f "$CFG/profile" ]; then
    BACKUP="$(mktemp)"
    cp "$CFG/profile" "$BACKUP"
fi
USER_BACKUP=""
if [ -f "$USERDATA" ]; then
    USER_BACKUP="$(mktemp)"
    mv "$USERDATA" "$USER_BACKUP"
fi
restore() {
    # Flatpak 裡的 fcitx5 結束時會非同步存設定，等它真的結束再還原，免得測試設定蓋掉原本的
    flatpak kill org.fcitx.Fcitx5 2> /dev/null || true
    for _ in $(seq 20); do
        flatpak ps --columns=application 2> /dev/null | grep -qx org.fcitx.Fcitx5 || break
        sleep 0.5
    done
    sleep 1
    if [ -n "$BACKUP" ]; then mv "$BACKUP" "$CFG/profile"; else rm -f "$CFG/profile"; fi
    if [ -n "$USER_BACKUP" ]; then mv "$USER_BACKUP" "$USERDATA"; else rm -f "$USERDATA"; fi
    rm -rf "$SHUNZHU_TMP"
}
export SHUNZHU_TMP="$(mktemp -d)"
trap restore EXIT
cat > "$CFG/profile" <<EOF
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
export FCITX5_CMD="flatpak run org.fcitx.Fcitx5"
unset DISPLAY WAYLAND_DISPLAY
dbus-run-session -- bash "$HERE/session.sh"
