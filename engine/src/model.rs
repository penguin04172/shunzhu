//! 語言模型：基礎詞庫 + 使用者學習。

use crate::dict::Dict;
use crate::user::UserModel;
use std::cmp::Ordering;

/// 無法組字的音節、標點等的分數。
pub const UNKNOWN_SCORE: f64 = -12.0;
/// 只存在使用者詞庫的新詞的基礎分數。
const USER_ONLY_BASE: f64 = -7.0;

pub const SAMPLE_DICT: &str = include_str!("../data/sample.tsv");
pub const SAMPLE_BIGRAM: &str = include_str!("../data/sample_bigram.tsv");

/// 語料詞頻的混合比例（用字幕測試集調出來的，見 trainer eval）
pub const DEFAULT_UNIGRAM_ALPHA: f64 = 0.7;

/// 載入詞庫：`dict` 是二進位詞庫（shunzhu.dict）就直接用，`bigram`、`unigram` 會被忽略
/// （已經編進去了）；是文字檔就再依序混入語料詞頻與 bigram。
pub fn load_dict(dict: &str, bigram: Option<&str>, unigram: Option<&str>) -> Result<Dict, String> {
    let data = std::fs::read(dict).map_err(|e| format!("讀不到詞庫 {dict}：{e}"))?;
    if Dict::is_binary(&data) {
        return Dict::from_binary(data).map_err(|e| format!("{dict}：{e}"));
    }
    let text = String::from_utf8(data).map_err(|_| format!("{dict} 不是 UTF-8 文字檔"))?;
    let mut d = Dict::new();
    d.load_words(&text);
    if let Some(p) = unigram {
        let t = std::fs::read_to_string(p).map_err(|e| format!("讀不到 {p}：{e}"))?;
        d.load_unigram(&t, DEFAULT_UNIGRAM_ALPHA);
    }
    if let Some(p) = bigram {
        let t = std::fs::read_to_string(p).map_err(|e| format!("讀不到 {p}：{e}"))?;
        d.load_bigrams(&t);
    }
    Ok(d)
}

#[derive(Clone, Debug)]
pub struct Cand {
    pub word: String,
    /// 基礎詞庫的 log 機率
    pub base: f64,
    /// 使用者學習加分
    pub boost: f64,
}

pub struct Model {
    pub dict: Dict,
    pub user: UserModel,
    /// 使用者加分的權重：選一次約 +1.7，選三次約 +3.5。
    pub user_weight: f64,
    /// bigram 內插權重 λ：P = λ·P(詞|前詞) + (1-λ)·P(詞)
    pub bigram_lambda: f64,
}

impl Model {
    pub fn new(dict: Dict, user: UserModel) -> Self {
        // λ=0.3 是用字幕測試集調出來的（見 trainer eval）
        Self { dict, user, user_weight: 2.5, bigram_lambda: 0.3 }
    }

    /// 內建的小型範例詞庫（測試與試玩用）。
    pub fn sample(user: UserModel) -> Self {
        let mut d = Dict::new();
        d.load_words(SAMPLE_DICT);
        d.load_bigrams(SAMPLE_BIGRAM);
        Self::new(d, user)
    }

    pub fn max_len(&self) -> usize {
        self.dict.max_len().max(self.user.max_len)
    }

    pub fn is_syllable(&self, s: &str) -> bool {
        self.dict.is_syllable(s)
    }

    fn boost(&self, count: f64) -> f64 {
        self.user_weight * (1.0 + count).ln()
    }

    /// 某讀音的所有候選詞，依分數排序。
    pub fn words(&self, key: &str) -> Vec<Cand> {
        let mut out: Vec<Cand> = self
            .dict
            .lookup(key)
            .into_iter()
            .map(|(w, p)| Cand {
                word: w.to_string(),
                base: p as f64,
                boost: self.boost(self.user.word_count(key, w)),
            })
            .collect();
        for (w, c) in self.user.words_for(key) {
            if !out.iter().any(|x| x.word == w) {
                out.push(Cand { word: w, base: USER_ONLY_BASE, boost: self.boost(c) });
            }
        }
        out.sort_by(|a, b| (b.base + b.boost).partial_cmp(&(a.base + a.boost)).unwrap_or(Ordering::Equal));
        out
    }

    /// 接在 prev 後面出現 c 的分數。
    pub fn transition(&self, prev: &str, c: &Cand) -> f64 {
        let mut base = c.base;
        let mut user_bigram = 0.0;
        if !prev.is_empty() {
            if self.dict.has_bigrams(prev) {
                // 內插：常接在一起的詞加分；沒一起出現過的稍微扣分
                let l = self.bigram_lambda;
                let p_cond = self.dict.bigram(prev, &c.word).map(|b| 10f64.powf(b as f64)).unwrap_or(0.0);
                base = (l * p_cond + (1.0 - l) * 10f64.powf(base)).log10();
            }
            user_bigram = self.boost(self.user.bigram_count(prev, &c.word));
        }
        base + c.boost + user_bigram
    }
}
