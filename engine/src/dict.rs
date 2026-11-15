//! 基礎詞庫：讀音 → 詞（附 log 機率），以及可選的 bigram。
//!
//! 兩種來源：
//! - 文字檔（TSV，開發與訓練用）：`load_words` / `load_bigrams` / `load_unigram`
//! - 二進位檔（`shunzhu.dict`，正式使用）：`from_binary`，啟動快、省記憶體。
//!   由 `to_binary` 或 `shunzhu-compile` 從文字檔產生。
//!
//! 詞庫檔格式（TSV）：`讀音<TAB>詞<TAB>log機率`，多音節用 `-` 分隔，例如
//! `ㄐㄧㄣ-ㄊㄧㄢ<TAB>今天<TAB>-4.2`
//! bigram 檔格式：`前詞<TAB>後詞<TAB>log P(後詞|前詞)`

use crate::bindict::{self, BinDict};
use crate::syllable::normalize_reading;
use std::collections::{HashMap, HashSet};

/// 文字檔載入的詞庫（可修改）
#[derive(Default)]
struct MemDict {
    words: HashMap<String, Vec<(String, f32)>>,
    syllables: HashSet<String>,
    /// bigram 用的詞編號（只收出現在 bigram 檔裡的詞）
    word_ids: HashMap<String, u32>,
    id_words: Vec<String>,
    /// (前詞編號 << 32 | 後詞編號) → log10 P(後|前)
    bigrams: HashMap<u64, f32>,
    /// 有 bigram 統計的前詞
    has_prev: Vec<bool>,
    max_len: usize,
}

enum Inner {
    Mem(MemDict),
    Bin(BinDict),
}

pub struct Dict {
    inner: Inner,
}

impl Default for Dict {
    fn default() -> Self {
        Self::new()
    }
}

impl Dict {
    pub fn new() -> Self {
        Self { inner: Inner::Mem(MemDict { max_len: 1, ..Default::default() }) }
    }

    /// 從二進位詞庫建立（唯讀）。
    pub fn from_binary(data: Vec<u8>) -> Result<Self, String> {
        Ok(Self { inner: Inner::Bin(BinDict::parse(data)?) })
    }

    /// 是不是二進位詞庫的內容（看開頭的 magic）。
    pub fn is_binary(data: &[u8]) -> bool {
        data.starts_with(b"SZD1")
    }

    fn mem(&mut self) -> Option<&mut MemDict> {
        match &mut self.inner {
            Inner::Mem(m) => Some(m),
            Inner::Bin(_) => None,
        }
    }

    pub fn load_words(&mut self, text: &str) -> usize {
        let Some(m) = self.mem() else { return 0 };
        let mut n = 0;
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let mut it = line.split('\t');
            let (Some(r), Some(w)) = (it.next(), it.next()) else { continue };
            let p = it.next().and_then(|s| s.trim().parse().ok()).unwrap_or(-8.0);
            if m.add(r, w, p) {
                n += 1;
            }
        }
        for v in m.words.values_mut() {
            v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        }
        n
    }

    pub fn add(&mut self, reading: &str, word: &str, logp: f32) -> bool {
        self.mem().is_some_and(|m| m.add(reading, word, logp))
    }

    pub fn load_bigrams(&mut self, text: &str) -> usize {
        let Some(m) = self.mem() else { return 0 };
        let mut n = 0;
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() < 3 {
                continue;
            }
            let Ok(p) = f[2].trim().parse::<f32>() else { continue };
            let a = m.intern(f[0]);
            let b = m.intern(f[1]);
            m.has_prev[a as usize] = true;
            m.bigrams.insert(((a as u64) << 32) | b as u64, p);
            n += 1;
        }
        n
    }

    /// 混入語料詞頻：P = α·P語料(詞)·讀音比例 + (1-α)·P詞庫(詞,讀音)。
    /// 語料不知道破音字唸哪個音，所以依詞庫裡各讀音的比例分配。
    /// 檔案格式：`詞<TAB>log10 P(詞)`
    pub fn load_unigram(&mut self, text: &str, alpha: f64) -> usize {
        let Some(m) = self.mem() else { return 0 };
        let corpus: HashMap<&str, f64> = text
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let (w, p) = l.split_once('\t')?;
                Some((w, 10f64.powf(p.trim().parse().ok()?)))
            })
            .collect();
        let mut sums: HashMap<String, f64> = HashMap::new();
        for v in m.words.values() {
            for (w, p) in v {
                if corpus.contains_key(w.as_str()) {
                    *sums.entry(w.clone()).or_default() += 10f64.powf(*p as f64);
                }
            }
        }
        let mut n = 0;
        for v in m.words.values_mut() {
            for e in v.iter_mut() {
                if let (Some(&pc), Some(&sum)) = (corpus.get(e.0.as_str()), sums.get(&e.0)) {
                    let pm = 10f64.powf(e.1 as f64);
                    let share = if sum > 0.0 { pm / sum } else { 0.0 };
                    e.1 = (alpha * pc * share + (1.0 - alpha) * pm).log10() as f32;
                    n += 1;
                }
            }
            v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        }
        n
    }

    /// 輸出成二進位詞庫（已混入的語料詞頻會一起寫進去）。二進位詞庫本身不能再輸出。
    pub fn to_binary(&self) -> Option<Vec<u8>> {
        let Inner::Mem(m) = &self.inner else { return None };
        let readings: Vec<(&str, Vec<(&str, f32)>)> = m
            .words
            .iter()
            .map(|(k, v)| (k.as_str(), v.iter().map(|(w, s)| (w.as_str(), *s)).collect()))
            .collect();
        let syllables: Vec<&str> = m.syllables.iter().map(|s| s.as_str()).collect();
        let bigrams: Vec<(&str, &str, f32)> = m
            .bigrams
            .iter()
            .map(|(&k, &p)| (m.id_words[(k >> 32) as usize].as_str(), m.id_words[(k & 0xffff_ffff) as usize].as_str(), p))
            .collect();
        Some(bindict::write(m.max_len, &readings, &syllables, &bigrams))
    }

    pub fn max_len(&self) -> usize {
        match &self.inner {
            Inner::Mem(m) => m.max_len,
            Inner::Bin(b) => b.max_len,
        }
    }

    pub fn lookup(&self, key: &str) -> Vec<(&str, f32)> {
        match &self.inner {
            Inner::Mem(m) => m.words.get(key).map(|v| v.iter().map(|(w, s)| (w.as_str(), *s)).collect()).unwrap_or_default(),
            Inner::Bin(b) => b.lookup(key),
        }
    }

    pub fn is_syllable(&self, s: &str) -> bool {
        match &self.inner {
            Inner::Mem(m) => m.syllables.contains(s),
            Inner::Bin(b) => b.is_syllable(s),
        }
    }

    pub fn bigram(&self, prev: &str, word: &str) -> Option<f32> {
        match &self.inner {
            Inner::Mem(m) => {
                let a = *m.word_ids.get(prev)? as u64;
                let b = *m.word_ids.get(word)? as u64;
                m.bigrams.get(&((a << 32) | b)).copied()
            }
            Inner::Bin(b) => b.bigram(prev, word),
        }
    }

    /// 前詞有沒有 bigram 統計
    pub fn has_bigrams(&self, prev: &str) -> bool {
        match &self.inner {
            Inner::Mem(m) => m.word_ids.get(prev).is_some_and(|&id| m.has_prev[id as usize]),
            Inner::Bin(b) => b.has_bigrams(prev),
        }
    }
}

impl MemDict {
    fn add(&mut self, reading: &str, word: &str, logp: f32) -> bool {
        let key = normalize_reading(reading.trim());
        let word = word.trim();
        if key.is_empty() || word.is_empty() {
            return false;
        }
        let syls: Vec<&str> = key.split('-').collect();
        if syls.len() != word.chars().count() {
            return false;
        }
        for s in &syls {
            self.syllables.insert(s.to_string());
        }
        self.max_len = self.max_len.max(syls.len());
        let v = self.words.entry(key).or_default();
        match v.iter_mut().find(|e| e.0 == word) {
            Some(e) => e.1 = e.1.max(logp),
            None => v.push((word.to_string(), logp)),
        }
        true
    }

    fn intern(&mut self, w: &str) -> u32 {
        if let Some(&id) = self.word_ids.get(w) {
            return id;
        }
        let id = self.has_prev.len() as u32;
        self.word_ids.insert(w.to_string(), id);
        self.id_words.push(w.to_string());
        self.has_prev.push(false);
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{SAMPLE_BIGRAM, SAMPLE_DICT};

    #[test]
    fn binary_roundtrip_matches_text() {
        let mut t = Dict::new();
        t.load_words(SAMPLE_DICT);
        t.load_bigrams(SAMPLE_BIGRAM);
        let bin = t.to_binary().unwrap();
        assert!(Dict::is_binary(&bin));
        let b = Dict::from_binary(bin).unwrap();
        assert_eq!(b.max_len(), t.max_len());
        for key in ["ㄕˋ", "ㄐㄧㄣ-ㄊㄧㄢ", "ㄕㄨ-ㄖㄨˋ-ㄈㄚˇ", "ㄅㄩˋ"] {
            assert_eq!(b.lookup(key), t.lookup(key), "{key}");
        }
        assert!(b.is_syllable("ㄕˋ") && !b.is_syllable("ㄅㄩˋ"));
        assert_eq!(b.bigram("我", "想"), Some(-1.0));
        assert_eq!(b.bigram("我", "去"), None);
        for w in ["我", "去", "飯", "不存在的詞"] {
            assert_eq!(b.has_bigrams(w), t.has_bigrams(w), "{w}");
        }
        assert!(b.has_bigrams("我") && !b.has_bigrams("飯"));
        assert!(b.to_binary().is_none());
    }

    #[test]
    fn corrupt_binary_is_rejected() {
        let mut t = Dict::new();
        t.load_words(SAMPLE_DICT);
        let bin = t.to_binary().unwrap();
        assert!(Dict::from_binary(b"nope".to_vec()).is_err());
        // 截斷
        assert!(Dict::from_binary(bin[..bin.len() / 2].to_vec()).is_err());
        // 竄改詞條的詞編號
        let mut bad = bin.clone();
        let entries_off = u32::from_le_bytes(bad[36..40].try_into().unwrap()) as usize;
        bad[entries_off..entries_off + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Dict::from_binary(bad).is_err());
    }
}
