#!/bin/bash
# 由 run.sh 在獨立的 D-Bus session 裡執行。
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
LOG="$SHUNZHU_TMP/fcitx5.log"

# FCITX5_CMD 可以換成 "flatpak run org.fcitx.Fcitx5" 測 Flatpak 版
${FCITX5_CMD:-fcitx5} --disable=all --enable=keyboard,dbus,dbusfrontend,shunzhu --verbose=shunzhu=5 > "$LOG" 2>&1 &
FCITX_PID=$!
if ! gdbus wait --session --timeout 15 org.fcitx.Fcitx5; then
    echo "fcitx5 沒有啟動"; cat "$LOG"; exit 1
fi
sleep 1
python3 "$HERE/client.py"
STATUS=$?
echo "== fcitx5 log（shunzhu）"
grep -iE "shunzhu|error" "$LOG" | tail -5
kill "$FCITX_PID" 2> /dev/null
wait 2> /dev/null
exit $STATUS
