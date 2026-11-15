# 第三方元件與資料授權

順注本身的程式碼以 MIT 授權釋出（見 `LICENSE`）。以下是用到的第三方元件與資料。

## 隨 repo 散布的資料

| 檔案 | 來源 | 授權 |
|---|---|---|
| `third_party/mcbopomofo/*` | [小麥注音 McBopomofo](https://github.com/openvanilla/McBopomofo) `Source/Data/` 原始資料 | MIT，見 `third_party/mcbopomofo/LICENSE.txt` |
| `engine/data/mcbopomofo.tsv` | 由上列資料以 `build-dict` 轉換產生 | MIT（同上，衍生資料） |
| `engine/data/sample.tsv`、`sample_bigram.tsv` | 本專案自行編寫的測試用小詞庫 | MIT |

## 不隨 repo 散布的資料

`engine/data/bigram.tsv`、`engine/data/unigram.tsv` 與 `corpus/` 不在 repo 裡，需要自行下載語料訓練（見 README「語言模型」）：

| 語料 | 授權 | 注意 |
|---|---|---|
| 中文維基百科 dump | CC BY-SA 4.0 | 散布由它訓練出的統計資料時，請標註來源並以 CC BY-SA 釋出 |
| 中文維基新聞 dump | CC BY | 散布時請標註來源 |
| OpenSubtitles zh_TW（OPUS） | 字幕版權不明 | 僅供個人使用，請勿散布由它訓練出的模型 |

## 建置與執行時使用的元件（不包含在 repo 內）

| 元件 | 用途 | 授權 |
|---|---|---|
| [fcitx5](https://github.com/fcitx/fcitx5) | 輸入法框架；addon 以動態連結使用其函式庫 | LGPL-2.1-or-later |
| [Corrosion](https://github.com/corrosion-rs/corrosion) | CMake 建置時下載，用來編 Rust 程式 | MIT |
| Rust crates（crossterm、flate2、bzip2、libbz2-rs-sys、zlib-rs 等） | 試打工具與訓練工具 | 皆為 MIT / Apache-2.0 / Zlib / bzip2 等寬鬆授權，見各 crate |

fcitx5 addon（`shunzhu.so`）只連結 Rust 引擎與 fcitx5 函式庫；引擎本身沒有第三方 crate 相依。

## 另外發布的開放詞彙模型

GitHub Releases 的 `shunzhu-model-wiki-*.tar.gz` 只用中文維基百科與中文維基新聞訓練，
以 CC BY-SA 4.0 釋出（其中 `shunzhu.dict` 另含小麥注音詞庫，保留其 MIT 聲明），詳見壓縮檔內的 `LICENSE.md`。
