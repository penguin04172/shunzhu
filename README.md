# 順注 Shunzhu

順手的注音輸入法（原型）。

目標：在 Linux / fcitx5 上做一個手感接近微軟注音、但不亂改字的注音輸入法。
目前是與平台無關的 Rust 核心 + 終端機試打工具；fcitx5 的 C++ 殼之後再接。

## 安裝到 Linux（fcitx5）

需要 fcitx5 開發套件、CMake、Rust（以 Ubuntu／Debian 為例）：

```bash
sudo apt install build-essential cmake pkg-config git cargo rustc fcitx5 \
  libfcitx5core-dev libfcitx5utils-dev libfcitx5config-dev fcitx5-modules-dev
```

先下載開放詞彙模型（建議；沒有也能用，但選字準確率低很多）：

```bash
curl -LO https://github.com/penguin04172/shunzhu/releases/download/model-wiki-20261101/shunzhu-model-wiki-20261101.tar.gz
tar xzf shunzhu-model-wiki-20261101.tar.gz
```

編譯安裝（CMake 會用 Corrosion 自動編 Rust 引擎，並把詞庫和模型編成二進位詞庫 `shunzhu.dict`）：

```bash
cmake -S fcitx5 -B build -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/usr \
  -DSHUNZHU_MODEL_DIR=$PWD/shunzhu-model-wiki-20261101
cmake --build build -j
sudo cmake --install build
```

重新啟動 fcitx5（`fcitx5 -r`），在 fcitx5 設定裡加入「順注」。

不安裝也能測：`fcitx5/tests/run.sh build` 會在隔離環境啟動一個 fcitx5（不動系統設定），
用 D-Bus 模擬應用程式打字，檢查整句選字、候選窗、學習、打錯音節、符號變體、Shift 切換保留組字區、換視窗送出等。

| 按鍵（fcitx5 版） | 功能 |
|---|---|
| 單獨按放 Shift | 中／英切換（組字區和候選字保留，英文模式打的字會接在組字區裡一起送出） |
| Caps Lock | 直接打英文 |
| 數字鍵盤 | 直接打數字 |
| 切換視窗、切換輸入法 | 組字區內容自動送出，不會消失 |

使用者學習檔存在 `~/.local/share/fcitx5/shunzhu/user.tsv`（最多每 30 秒存一次，切換時一定存）。

## 安裝到 Flatpak 版 fcitx5

Flatpak 版 fcitx5（`org.fcitx.Fcitx5`）在沙盒裡，看不到裝在 `/usr` 的輸入法，要裝成 Flatpak 擴充套件。

**建置單一檔案 bundle**（需要 `flatpak`、`flatpak-builder`；第一次會從 Flathub 下載 KDE SDK，數 GB）：

```bash
flatpak/build-bundle.sh public   # 公開版：自動下載開放詞彙模型 → shunzhu.flatpak
flatpak/build-bundle.sh          # 個人版：用 engine/data/ 裡自己訓練的模型 → shunzhu-personal.flatpak（請勿散布）
```

**在要用的電腦上安裝**：

```bash
flatpak install --user shunzhu.flatpak
flatpak kill org.fcitx.Fcitx5          # 之後重新登入或重新啟動 fcitx5
flatpak run --command=fcitx5-config-qt org.fcitx.Fcitx5   # 加入「順注」
```

學習檔在 `~/.var/app/org.fcitx.Fcitx5/data/fcitx5/shunzhu/user.tsv`。
測試：`fcitx5/tests/run-flatpak.sh` 會啟動已安裝的 Flatpak fcitx5 跑同樣 13 項打字測試（期間暫時移開你的設定與學習檔，結束後還原）。

## 試打

```bash
cargo run --release -p shunzhu-repl
```

預設載入完整詞庫 `engine/data/mcbopomofo.tsv`（約 17 萬筆）；加 `--sample` 改用內建小詞庫。

| 按鍵 | 功能 |
|---|---|
| 標準注音排列，空白＝一聲 | 打字 |
| Enter | 送出 |
| ↓ 或 空白（無未完成注音時） | 開候選窗（直式，出現在正在選的字旁邊），↑↓ 移動、1~9 選字，PageUp/PageDown/空白 換頁 |
| 候選窗裡按 → | 展開成 4 欄（每欄一頁），←→ 換欄、↑↓ 欄內移動；最左欄按 ← 或 Esc 收合，再按 Esc 關閉 |
| 選完字 | 游標移到那個詞後面，再按 ↓ 直接選下一個字 |
| ←→ Home End | 在組字區移動游標 |
| Backspace | 刪字；在打錯的注音上會「拆開」讓你修改 |
| 游標移到打錯的注音前面再打 | 重打的音節直接取代打錯的那個（打一半按 Esc 取消） |
| Shift+, Shift+. 等 | 全形標點（先放進組字區，游標在符號上按 ↓ 可換成其他寫法，例如 ，→ 、；：） |
| Ctrl+符號 | 全形符號（見下表） |
| F2 | 中／英切換（fcitx5 版會改成 Shift） |

顏色：綠＝你選的字、黃底＝前面的字被自動修改、紅＝打錯的注音。
選過的詞會存到 `user.tsv`，下次啟動仍然記得。

### Ctrl+符號

| 按鍵 | 輸出 | 按鍵 | 輸出 |
|---|---|---|---|
| Ctrl+, | ， | Ctrl+. | 。 |
| Ctrl+; | ； | Ctrl+Shift+; | ： |
| Ctrl+' | 、 | Ctrl+/ 或 Ctrl+Shift+/ | ？ |
| Ctrl+Shift+1 | ！ | Ctrl+[ ] | 「 」 |
| Ctrl+Shift+[ ] | 『 』 | Ctrl+Shift+9 0 | （ ） |
| Ctrl+Shift+, . | 《 》 | Ctrl+- | — |
| Ctrl+Shift+6 | … | Ctrl+` | ～ |

其他 Ctrl 組合（Ctrl+C、Ctrl+V…）照常交給應用程式。對照表在 `engine/src/composer.rs` 的 `ctrl_symbol`。
（Windows 終端機不一定會把每個 Ctrl+符號 送給程式，fcitx5 版沒有這個限制。）

腳本模式（方便測試）：

```bash
cargo run --release -p shunzhu-repl -- --keys "ji3vu;3fm4<c-,><down>"
```

## 設計對應

| 問題 | 做法 |
|---|---|
| 自動選字不合邏輯 | 整句解碼（Viterbi）＋ bigram（哪兩個詞常接在一起）＋ 語料詞頻，見下方「語言模型」 |
| 打多了不會變常用 | 使用者模型：手動選 +1、接受系統選字 +0.2，半衰期 30 天；選一次就會排第一 |
| 打錯注音整個消失 | 錯的音節保留在組字區（紅色），Backspace 拆回注音修改，或游標移到它前面重打取代它；有錯時 Enter 不送出 |
| 自動把前面改錯 | 手動選的字永不改；游標前 4 個音節外固定；標點前固定；改字要分數明顯較高，且會標示 |

跟剛打的音節組成同一個詞的變動（例如 書入 + ㄈㄚˇ → 輸入法）屬於正常組詞，不受門檻限制也不標示。

可調參數在 `Composer`：`window`（修正窗口）、`margin`（改字門檻，log10 分數）；`Model::user_weight`（學習強度）。

## 詞庫

完整詞庫由小麥注音的原始資料產生（MIT 授權），原始資料放在 `third_party/mcbopomofo/`：

```bash
# 重新產生詞庫
cargo run --release -p shunzhu-repl -- build-dict third_party/mcbopomofo engine/data/mcbopomofo.tsv
# 用小麥的測試句檢查解碼結果（目前 20/20 通過）
cargo run --release -p shunzhu-repl -- check engine/data/mcbopomofo.tsv third_party/mcbopomofo/Postprocess.txt
```

其他格式（新酷音 `tsi.src` 等）可以用 `import` 子命令轉換。

## 語言模型（bigram 與語料詞頻）

### 開放詞彙模型（直接下載）

[Releases](https://github.com/penguin04172/shunzhu/releases/tag/model-wiki-20261101) 提供只用維基百科與維基新聞訓練的模型，
以 CC BY-SA 4.0 釋出、可自由散布：`shunzhu-model-wiki-20261101.tar.gz`，內含 `bigram.tsv`、`unigram.tsv`
與編譯好的 `shunzhu.dict`。解壓縮後把檔案放進 `engine/data/`（試打工具）或用 `-DSHUNZHU_MODEL_DIR` 指給 CMake（fcitx5）。

### 自己訓練

`engine/data/bigram.tsv`（前詞<TAB>後詞<TAB>log10 P(後|前)）與 `engine/data/unigram.tsv`（詞<TAB>log10 P）
由 `shunzhu-trainer` 從語料統計，試打工具存在就自動載入（`--no-bigram` 可關閉比較）。

計分方式：
- 單詞：P = 0.7·P語料(詞)·讀音比例 + 0.3·P小麥(詞,讀音)。語料是斷詞後統計，所以「學校」裡的「校」不會灌水單字「校」；破音字依小麥各讀音的比例分配。
- 接續：前詞有統計時 P = 0.3·P(詞|前詞) + 0.7·P(詞)；常接在一起的詞加分，沒一起出現過的稍微扣分。

語料（放在 `corpus/`，不進版本控制）：

| 語料 | 來源 | 授權 | 用途 |
|---|---|---|---|
| 中文維基百科 | dumps.wikimedia.org `zhwiki-latest-pages-articles.xml.bz2` | CC BY-SA 4.0 | 大量書面語 |
| 中文維基新聞 | dumps.wikimedia.org `zhwikinews-latest-pages-articles.xml.bz2` | CC BY | 新聞 |
| OpenSubtitles zh_TW | OPUS `OpenSubtitles/v2024/mono/zh_TW.txt.gz` | 字幕版權不明，僅供個人使用 | 口語（權重 ×20） |

維基百科是繁簡混合，只統計全部字元都在 Big5 裡的片段（簡體片段幾乎都含非 Big5 字）。

```bash
# 1. 訓練（約 10 分鐘）：每 50 行字幕留 1 行、維基前 6 億字之後的 3 萬行，當測試資料不參與訓練
cargo run --release -p shunzhu-trainer -- --min-count 2 --limit-chars 600000000 \
  --holdout corpus/holdout_full.txt --holdout-wiki corpus/holdout_wiki.txt \
  --out corpus/bg_600.tsv --out-unigram corpus/uni_600.tsv \
  corpus/zhwiki.xml.bz2 corpus/zhwikinews.xml.bz2 corpus/opensubtitles_zh_TW.txt.gz:20
# 2. 修剪：依「刪掉會損失多少」保留最重要的 200 萬組（193 MB → 40 MB）
cargo run --release -p shunzhu-trainer -- prune --bigram corpus/bg_600.tsv \
  --unigram corpus/uni_600.tsv --keep 2000000 --out engine/data/bigram.tsv
cp corpus/uni_600.tsv engine/data/unigram.tsv
# 3. 評估：把測試句轉成注音，看解碼器能還原多少
cargo run --release -p shunzhu-trainer -- eval --bigram engine/data/bigram.tsv \
  --unigram engine/data/unigram.tsv --alpha 0.7 --lambda 0.3 corpus/holdout_wiki.txt
```

目前結果（各 3000 句測試句，沒參與訓練）：

| 模型 | 字幕 字／整句正確率 | 維基 字／整句正確率 | bigram 檔 |
|---|---|---|---|
| 只有小麥詞頻 | 91.7% / 63.3% | 86.4% / 53.9% | — |
| ＋ bigram ＋ 語料詞頻（全部 958 萬組） | 97.0% / 83.2% | 96.0% / 81.3% | 193 MB |
| 修剪到 200 萬組（含字幕，僅個人使用） | 96.8% / 82.2% | 95.7% / 79.5% | 40 MB |
| **開放模型：只用維基，200 萬組** | **94.2% / 70.5%** | **96.0% / 80.9%** | 40 MB |

調參紀錄：λ=0.3、α=0.7、字幕權重 ×20 都是用測試集比較出來的；維基用越多，書面語越準、口語略降，6 億字是兩者平均最好的點。
開放模型少了口語語料，口語整句正確率較低，書面語則和含字幕的版本相當。

> repo 裡不放任何模型檔：含字幕的版本版權不明，只適合個人使用；開放模型請從 Releases 下載。

### 二進位詞庫（shunzhu.dict）

文字檔載入要解析 200 萬行 bigram、建雜湊表（約 2 秒）。`shunzhu-compile` 事先把詞庫、語料詞頻與 bigram
合併編成一個二進位檔：字串與排序好的索引表，載入時整檔讀進記憶體、驗證範圍後直接用二分搜尋，
不建任何雜湊表。fcitx5 裡的載入時間從約 1.8 秒降到約 0.08 秒。

```bash
cargo run --release -p shunzhu-engine --bin shunzhu-compile -- --dict engine/data/mcbopomofo.tsv \
  --bigram engine/data/bigram.tsv --unigram engine/data/unigram.tsv --out engine/data/shunzhu.dict
```

試打工具預設優先使用 `engine/data/shunzhu.dict`；fcitx5 建置時會自動產生並安裝它。格式說明在 `engine/src/bindict.rs`。

## 結構

```
engine/src/
  keymap.rs    標準排列
  syllable.rs  音節組合、正規化
  dict.rs      基礎詞庫與 bigram（文字檔／二進位兩種來源）
  bindict.rs   二進位詞庫格式
  bin/shunzhu-compile.rs  文字詞庫 → shunzhu.dict
  user.rs      使用者學習（含衰減、存檔）
  model.rs     分數計算
  decoder.rs   詞圖 + beam Viterbi、候選字
  composer.rs  組字狀態機（重點邏輯都在這）
repl/src/
  main.rs      試打工具、詞庫匯入
  dictgen.rs   從小麥原始資料產生詞庫、回歸測試
trainer/src/main.rs  語料斷詞、bigram／詞頻統計、準確率評估
ffi/         C 介面（include/shunzhu.h），給 fcitx5 用
fcitx5/      fcitx5 addon（C++，CMake + Corrosion）
third_party/mcbopomofo/  小麥詞庫原始資料與授權
corpus/      訓練語料（不進版本控制）
```

## 下一步

1. 每個視窗各自一份組字狀態（目前共用一份，換視窗時會先送出）
2. 設定介面、符號表、自訂詞彙匯入
3. 加入授權清楚的口語語料，提升開放模型的口語準確率

## 授權

順注的程式碼以 MIT 授權釋出（見 [LICENSE](LICENSE)）。
詞庫來自小麥注音（MIT）；第三方元件與語料授權見 [THIRD_PARTY.md](THIRD_PARTY.md)。
