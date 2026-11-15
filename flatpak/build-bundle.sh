#!/bin/bash
# 建置順注的 Flatpak 擴充套件，輸出成單一檔案 bundle，拿到別台 Linux 直接安裝。
#
# 用法（在 repo 根目錄）：
#   flatpak/build-bundle.sh            個人版：用 engine/data/ 裡自己訓練的模型（請勿散布）
#   flatpak/build-bundle.sh public     公開版：下載開放詞彙模型（CC BY-SA 4.0）
#
# 需要 flatpak 與 flatpak-builder；第一次會從 Flathub 下載 KDE SDK 等（數 GB）。
set -euo pipefail

VARIANT="${1:-local}"
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="${SHUNZHU_FLATPAK_WORK:-$HOME/shunzhu-flatpak}"
APP=org.fcitx.Fcitx5.Addon.Shunzhu

case "$VARIANT" in
    local)
        MANIFEST=flatpak/$APP.local.yaml
        OUT=shunzhu-personal.flatpak
        for f in bigram.tsv unigram.tsv; do
            [ -f "$REPO_ROOT/engine/data/$f" ] || { echo "缺少 engine/data/$f（先訓練模型，或改用 public）"; exit 1; }
        done
        ;;
    public)
        MANIFEST=flatpak/$APP.yaml
        OUT=shunzhu.flatpak
        ;;
    *) echo "用法：$0 [local|public]"; exit 1 ;;
esac

# 複製到 Linux 檔案系統再建置（Windows 磁碟上很慢，也可能不支援 ostree 需要的硬連結）
mkdir -p "$WORK/src"
tar -C "$REPO_ROOT" --exclude=./target --exclude=./corpus --exclude=./build \
    --exclude=./.flatpak-build --exclude=./.flatpak-builder --exclude=./.git -cf - . |
    tar -C "$WORK/src" -xf -

flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo

cd "$WORK/src"
flatpak-builder --user --force-clean --install-deps-from=flathub --disable-rofiles-fuse \
    --state-dir="$WORK/state" --repo="$WORK/repo" "$WORK/build" "$MANIFEST"
flatpak build-bundle --runtime "$WORK/repo" "$WORK/$OUT" "$APP" stable

cp "$WORK/$OUT" "$REPO_ROOT/$OUT"
echo
echo "完成：$OUT（$(du -h "$REPO_ROOT/$OUT" | cut -f1)）"
echo "安裝：flatpak install --user $OUT"
