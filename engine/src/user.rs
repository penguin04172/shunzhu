//! 使用者模型：記錄你實際選過、送出過的詞與詞的搭配，次數會隨時間衰減。
//!
//! 存檔格式（TSV）：
//! `W<TAB>讀音<TAB>詞<TAB>次數<TAB>最後使用(unix 秒)`
//! `B<TAB>前詞<TAB>後詞<TAB>次數<TAB>最後使用`

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// 半衰期：30 天沒用，次數打對折。
const HALF_LIFE_DAYS: f64 = 30.0;

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stat {
    pub count: f64,
    pub last: u64,
}

impl Stat {
    pub fn effective(&self, now: u64) -> f64 {
        let age_days = now.saturating_sub(self.last) as f64 / 86400.0;
        self.count * 0.5f64.powf(age_days / HALF_LIFE_DAYS)
    }

    fn bump(&mut self, amt: f64, now: u64) {
        self.count = self.effective(now) + amt;
        self.last = now;
    }
}

#[derive(Default)]
pub struct UserModel {
    words: HashMap<String, Vec<(String, Stat)>>,
    bigrams: HashMap<(String, String), Stat>,
    pub max_len: usize,
}

impl UserModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn learn_word(&mut self, reading: &str, word: &str, amt: f64) {
        let now = now_secs();
        self.max_len = self.max_len.max(reading.split('-').count());
        let v = self.words.entry(reading.to_string()).or_default();
        match v.iter_mut().find(|e| e.0 == word) {
            Some(e) => e.1.bump(amt, now),
            None => {
                let mut s = Stat::default();
                s.bump(amt, now);
                v.push((word.to_string(), s));
            }
        }
    }

    pub fn learn_bigram(&mut self, prev: &str, word: &str, amt: f64) {
        let now = now_secs();
        self.bigrams
            .entry((prev.to_string(), word.to_string()))
            .or_default()
            .bump(amt, now);
    }

    pub fn word_count(&self, reading: &str, word: &str) -> f64 {
        self.words
            .get(reading)
            .and_then(|v| v.iter().find(|e| e.0 == word))
            .map(|e| e.1.effective(now_secs()))
            .unwrap_or(0.0)
    }

    pub fn bigram_count(&self, prev: &str, word: &str) -> f64 {
        self.bigrams
            .get(&(prev.to_string(), word.to_string()))
            .map(|s| s.effective(now_secs()))
            .unwrap_or(0.0)
    }

    pub fn words_for(&self, reading: &str) -> Vec<(String, f64)> {
        let now = now_secs();
        self.words
            .get(reading)
            .map(|v| v.iter().map(|(w, s)| (w.clone(), s.effective(now))).collect())
            .unwrap_or_default()
    }

    pub fn parse(text: &str) -> Self {
        let mut m = Self::new();
        for line in text.lines() {
            let f: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
            if f.len() < 5 {
                continue;
            }
            let (Ok(count), Ok(last)) = (f[3].parse::<f64>(), f[4].parse::<u64>()) else { continue };
            let stat = Stat { count, last };
            match f[0] {
                "W" => {
                    m.max_len = m.max_len.max(f[1].split('-').count());
                    m.words.entry(f[1].to_string()).or_default().push((f[2].to_string(), stat));
                }
                "B" => {
                    m.bigrams.insert((f[1].to_string(), f[2].to_string()), stat);
                }
                _ => {}
            }
        }
        m
    }

    pub fn serialize(&self) -> String {
        let mut out = String::new();
        let mut keys: Vec<_> = self.words.keys().collect();
        keys.sort();
        for k in keys {
            for (w, s) in &self.words[k] {
                out.push_str(&format!("W\t{k}\t{w}\t{:.4}\t{}\n", s.count, s.last));
            }
        }
        let mut bg: Vec<_> = self.bigrams.iter().collect();
        bg.sort_by(|a, b| a.0.cmp(b.0));
        for ((p, w), s) in bg {
            out.push_str(&format!("B\t{p}\t{w}\t{:.4}\t{}\n", s.count, s.last));
        }
        out
    }
}
