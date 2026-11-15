# 小麥注音詞庫原始資料

來源：https://github.com/openvanilla/McBopomofo （`Source/Data/`，MIT 授權，見 LICENSE.txt）

只保留產生詞庫需要的原始資料。轉換成順注詞庫：

```bash
cargo run -p shunzhu-repl --release -- build-dict third_party/mcbopomofo engine/data/mcbopomofo.tsv
```

轉換邏輯對應小麥的 `main_compiler.py`、`frequency_builder.py` 與 `postprocess.py`
（只實作 promote-over-single-syllables / promote-over-peers；assert 拿來當回歸測試）。
