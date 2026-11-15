//! 基礎詞庫：讀音 → 詞（附 log 機率），以及可選的 bigram。
//!
//! 詞庫檔格式（TSV）：`讀音<TAB>詞<TAB>log機率`，多音節用 `-` 分隔，例如
//! `ㄐㄧㄣ-ㄊㄧㄢ<TAB>今天<TAB>-4.2`
//! bigram 檔格式：`前詞<TAB>後詞<TAB>log P(後詞|前詞)`

use crate::syllable::normalize_reading;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Dict {
    words: HashMap<String, Vec<(String, f32)>>,
    syllables: HashSet<String>,
    /// bigram 用的詞編號（只收出現在 bigram 檔裡的詞）
    word_ids: HashMap<String, u32>,
    /// (前詞編號 << 32 | 後詞編號) → log10 P(後|前)
    bigrams: HashMap<u64, f32>,
    /// 有 bigram 統計的前詞
    has_prev: Vec<bool>,
    pub max_len: usize,
}

impl Dict {
    pub fn new() -> Self {
        Self { max_len: 1, ..Default::default() }
    }

    pub fn load_words(&mut self, text: &str) -> usize {
        let mut n = 0;
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let mut it = line.split('\t');
            let (Some(r), Some(w)) = (it.next(), it.next()) else { continue };
            let p = it.next().and_then(|s| s.trim().parse().ok()).unwrap_or(-8.0);
            if self.add(r, w, p) {
                n += 1;
            }
        }
        for v in self.words.values_mut() {
            v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        }
        n
    }

    pub fn add(&mut self, reading: &str, word: &str, logp: f32) -> bool {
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

    pub fn load_bigrams(&mut self, text: &str) -> usize {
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
            let a = self.intern(f[0]);
            let b = self.intern(f[1]);
            self.has_prev[a as usize] = true;
            self.bigrams.insert(((a as u64) << 32) | b as u64, p);
            n += 1;
        }
        n
    }

    fn intern(&mut self, w: &str) -> u32 {
        if let Some(&id) = self.word_ids.get(w) {
            return id;
        }
        let id = self.has_prev.len() as u32;
        self.word_ids.insert(w.to_string(), id);
        self.has_prev.push(false);
        id
    }

    pub fn lookup(&self, key: &str) -> &[(String, f32)] {
        self.words.get(key).map(|v| v.as_slice()).unwrap_or(&[])
    }

    pub fn is_syllable(&self, s: &str) -> bool {
        self.syllables.contains(s)
    }

    pub fn bigram(&self, prev: &str, word: &str) -> Option<f32> {
        let a = *self.word_ids.get(prev)? as u64;
        let b = *self.word_ids.get(word)? as u64;
        self.bigrams.get(&((a << 32) | b)).copied()
    }

    /// 混入語料詞頻：P = α·P語料(詞)·讀音比例 + (1-α)·P詞庫(詞,讀音)。
    /// 語料不知道破音字唸哪個音，所以依詞庫裡各讀音的比例分配。
    /// 檔案格式：`詞<TAB>log10 P(詞)`
    pub fn load_unigram(&mut self, text: &str, alpha: f64) -> usize {
        let corpus: HashMap<&str, f64> = text
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let (w, p) = l.split_once('\t')?;
                Some((w, 10f64.powf(p.trim().parse().ok()?)))
            })
            .collect();
        let mut sums: HashMap<String, f64> = HashMap::new();
        for v in self.words.values() {
            for (w, p) in v {
                if corpus.contains_key(w.as_str()) {
                    *sums.entry(w.clone()).or_default() += 10f64.powf(*p as f64);
                }
            }
        }
        let mut n = 0;
        for v in self.words.values_mut() {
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

    /// 前詞有沒有 bigram 統計
    pub fn has_bigrams(&self, prev: &str) -> bool {
        self.word_ids.get(prev).is_some_and(|&id| self.has_prev[id as usize])
    }
}
