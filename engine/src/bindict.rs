//! 二進位詞庫格式（`shunzhu.dict`）：啟動時整檔讀進記憶體，不建任何雜湊表，查詢全用二分搜尋。
//!
//! 格式（little-endian，全部 u32 除非另註）：
//!
//! ```text
//! 0   magic "SZD1"
//! 4   version = 1
//! 8   max_len（最長詞的音節數）
//! 12  6 個區段描述，每個是 (offset, 位元組數)：
//!       blob      所有字串（UTF-8）首尾相接
//!       words     [off, len]×W，依位元組排序；詞編號 = 在這裡的位置
//!       readings  [off, len, entry_start, entry_count]×R，依位元組排序
//!       entries   [word_id, score(f32)]×E，同一讀音內分數高的在前
//!       syllables [off, len]×S，依位元組排序
//!       bigrams   [prev_id, next_id, log10 P(f32)]×B，依 (prev, next) 排序
//! ```
//!
//! 載入時會檢查所有位移與編號都在範圍內、字串都是合法 UTF-8，壞檔會被拒絕而不是越界。

use std::cmp::Ordering;

const MAGIC: &[u8; 4] = b"SZD1";
const VERSION: u32 = 1;
const HEADER: usize = 12 + 6 * 8;

pub(crate) struct BinDict {
    data: Vec<u8>,
    blob: (usize, usize),
    words: (usize, usize),
    readings: (usize, usize),
    entries: (usize, usize),
    syllables: (usize, usize),
    bigrams: (usize, usize),
    pub max_len: usize,
}

fn u32_at(d: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([d[off], d[off + 1], d[off + 2], d[off + 3]])
}

fn f32_at(d: &[u8], off: usize) -> f32 {
    f32::from_bits(u32_at(d, off))
}

/// 在 0..n 上二分搜尋，cmp(i) 回傳第 i 個元素與目標的比較結果。
fn bsearch(n: usize, cmp: impl Fn(usize) -> Ordering) -> Option<usize> {
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = (lo + hi) / 2;
        match cmp(mid) {
            Ordering::Less => lo = mid + 1,
            Ordering::Greater => hi = mid,
            Ordering::Equal => return Some(mid),
        }
    }
    None
}

impl BinDict {
    pub fn parse(data: Vec<u8>) -> Result<Self, String> {
        if data.len() < HEADER || &data[0..4] != MAGIC {
            return Err("不是順注詞庫檔（magic 不符）".into());
        }
        if u32_at(&data, 4) != VERSION {
            return Err(format!("不支援的詞庫版本 {}", u32_at(&data, 4)));
        }
        let max_len = u32_at(&data, 8) as usize;
        let mut sec = [(0usize, 0usize); 6];
        for (i, s) in sec.iter_mut().enumerate() {
            let off = u32_at(&data, 12 + i * 8) as usize;
            let len = u32_at(&data, 16 + i * 8) as usize;
            if off.checked_add(len).is_none_or(|end| end > data.len()) {
                return Err(format!("第 {i} 個區段超出檔案範圍"));
            }
            *s = (off, len);
        }
        let d = BinDict {
            data,
            blob: sec[0],
            words: sec[1],
            readings: sec[2],
            entries: sec[3],
            syllables: sec[4],
            bigrams: sec[5],
            max_len: max_len.max(1),
        };
        d.validate()?;
        Ok(d)
    }

    fn validate(&self) -> Result<(), String> {
        for (name, sec, size) in [
            ("words", self.words, 8),
            ("readings", self.readings, 16),
            ("entries", self.entries, 8),
            ("syllables", self.syllables, 8),
            ("bigrams", self.bigrams, 12),
        ] {
            if sec.1 % size != 0 {
                return Err(format!("{name} 區段大小不對"));
            }
        }
        let blob = &self.data[self.blob.0..self.blob.0 + self.blob.1];
        let check_str = |rec: usize| -> Result<(), String> {
            let (off, len) = (u32_at(&self.data, rec) as usize, u32_at(&self.data, rec + 4) as usize);
            let s = off.checked_add(len).and_then(|e| blob.get(off..e)).ok_or("字串位移超出範圍")?;
            std::str::from_utf8(s).map_err(|_| "字串不是合法 UTF-8")?;
            Ok(())
        };
        let nw = self.n_words();
        for i in 0..nw {
            check_str(self.words.0 + i * 8)?;
        }
        for i in 0..self.n_syllables() {
            check_str(self.syllables.0 + i * 8)?;
        }
        let ne = self.entries.1 / 8;
        for i in 0..self.n_readings() {
            let rec = self.readings.0 + i * 16;
            check_str(rec)?;
            let (start, count) = (u32_at(&self.data, rec + 8) as usize, u32_at(&self.data, rec + 12) as usize);
            if start.checked_add(count).is_none_or(|e| e > ne) {
                return Err("讀音的詞條範圍超出範圍".into());
            }
        }
        for i in 0..ne {
            if u32_at(&self.data, self.entries.0 + i * 8) as usize >= nw {
                return Err("詞條的詞編號超出範圍".into());
            }
        }
        for i in 0..self.n_bigrams() {
            let rec = self.bigrams.0 + i * 12;
            if u32_at(&self.data, rec) as usize >= nw || u32_at(&self.data, rec + 4) as usize >= nw {
                return Err("bigram 的詞編號超出範圍".into());
            }
        }
        Ok(())
    }

    fn n_words(&self) -> usize {
        self.words.1 / 8
    }
    fn n_readings(&self) -> usize {
        self.readings.1 / 16
    }
    fn n_syllables(&self) -> usize {
        self.syllables.1 / 8
    }
    fn n_bigrams(&self) -> usize {
        self.bigrams.1 / 12
    }

    /// 讀 (off, len) 指到的字串位元組（已在載入時驗證過）
    fn bytes_at(&self, rec: usize) -> &[u8] {
        let off = self.blob.0 + u32_at(&self.data, rec) as usize;
        let len = u32_at(&self.data, rec + 4) as usize;
        &self.data[off..off + len]
    }

    fn str_at(&self, rec: usize) -> &str {
        std::str::from_utf8(self.bytes_at(rec)).unwrap_or("")
    }

    fn word(&self, id: u32) -> &str {
        self.str_at(self.words.0 + id as usize * 8)
    }

    fn word_id(&self, w: &str) -> Option<u32> {
        bsearch(self.n_words(), |i| self.bytes_at(self.words.0 + i * 8).cmp(w.as_bytes())).map(|i| i as u32)
    }

    pub fn lookup(&self, key: &str) -> Vec<(&str, f32)> {
        let Some(i) = bsearch(self.n_readings(), |i| self.bytes_at(self.readings.0 + i * 16).cmp(key.as_bytes()))
        else {
            return vec![];
        };
        let rec = self.readings.0 + i * 16;
        let (start, count) = (u32_at(&self.data, rec + 8) as usize, u32_at(&self.data, rec + 12) as usize);
        (start..start + count)
            .map(|e| {
                let er = self.entries.0 + e * 8;
                (self.word(u32_at(&self.data, er)), f32_at(&self.data, er + 4))
            })
            .collect()
    }

    pub fn is_syllable(&self, s: &str) -> bool {
        bsearch(self.n_syllables(), |i| self.bytes_at(self.syllables.0 + i * 8).cmp(s.as_bytes())).is_some()
    }

    fn bigram_key(&self, i: usize) -> (u32, u32) {
        let rec = self.bigrams.0 + i * 12;
        (u32_at(&self.data, rec), u32_at(&self.data, rec + 4))
    }

    pub fn bigram(&self, prev: &str, word: &str) -> Option<f32> {
        let key = (self.word_id(prev)?, self.word_id(word)?);
        let i = bsearch(self.n_bigrams(), |i| self.bigram_key(i).cmp(&key))?;
        Some(f32_at(&self.data, self.bigrams.0 + i * 12 + 8))
    }

    pub fn has_bigrams(&self, prev: &str) -> bool {
        let Some(p) = self.word_id(prev) else { return false };
        let n = self.n_bigrams();
        // 找第一個 prev_id >= p 的位置
        let (mut lo, mut hi) = (0, n);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.bigram_key(mid).0 < p {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo < n && self.bigram_key(lo).0 == p
    }
}

/// 把記憶體中的詞庫寫成二進位格式。
pub(crate) fn write(
    max_len: usize,
    readings: &[(&str, Vec<(&str, f32)>)],
    syllables: &[&str],
    bigrams: &[(&str, &str, f32)],
) -> Vec<u8> {
    // 詞表：詞庫與 bigram 用到的所有詞，排序後的位置就是編號
    let mut words: Vec<&str> = readings
        .iter()
        .flat_map(|(_, es)| es.iter().map(|e| e.0))
        .chain(bigrams.iter().flat_map(|b| [b.0, b.1]))
        .collect();
    words.sort_unstable_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    words.dedup();
    let id = |w: &str| words.binary_search_by(|x| x.as_bytes().cmp(w.as_bytes())).unwrap() as u32;

    let mut blob: Vec<u8> = Vec::new();
    let mut push_str = |s: &str, out: &mut Vec<u8>| {
        out.extend((blob.len() as u32).to_le_bytes());
        out.extend((s.len() as u32).to_le_bytes());
        blob.extend(s.as_bytes());
    };

    let mut words_sec = Vec::with_capacity(words.len() * 8);
    for w in &words {
        push_str(w, &mut words_sec);
    }
    let mut sorted_readings: Vec<&(&str, Vec<(&str, f32)>)> = readings.iter().collect();
    sorted_readings.sort_unstable_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut readings_sec = Vec::new();
    let mut entries_sec = Vec::new();
    let mut n_entries = 0u32;
    for (r, es) in sorted_readings {
        push_str(r, &mut readings_sec);
        readings_sec.extend(n_entries.to_le_bytes());
        readings_sec.extend((es.len() as u32).to_le_bytes());
        let mut es = es.clone();
        es.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(Ordering::Equal));
        for (w, s) in es {
            entries_sec.extend(id(w).to_le_bytes());
            entries_sec.extend(s.to_le_bytes());
            n_entries += 1;
        }
    }
    let mut syl: Vec<&str> = syllables.to_vec();
    syl.sort_unstable_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    let mut syllables_sec = Vec::new();
    for s in syl {
        push_str(s, &mut syllables_sec);
    }
    let mut bg: Vec<(u32, u32, f32)> = bigrams.iter().map(|b| (id(b.0), id(b.1), b.2)).collect();
    bg.sort_unstable_by_key(|b| (b.0, b.1));
    let mut bigrams_sec = Vec::with_capacity(bg.len() * 12);
    for (a, b, p) in bg {
        bigrams_sec.extend(a.to_le_bytes());
        bigrams_sec.extend(b.to_le_bytes());
        bigrams_sec.extend(p.to_le_bytes());
    }

    let sections = [&blob, &words_sec, &readings_sec, &entries_sec, &syllables_sec, &bigrams_sec];
    let mut out = Vec::with_capacity(HEADER + sections.iter().map(|s| s.len()).sum::<usize>());
    out.extend(MAGIC);
    out.extend(VERSION.to_le_bytes());
    out.extend((max_len as u32).to_le_bytes());
    let mut off = HEADER as u32;
    for s in &sections {
        out.extend(off.to_le_bytes());
        out.extend((s.len() as u32).to_le_bytes());
        off += s.len() as u32;
    }
    for s in sections {
        out.extend(s);
    }
    out
}
