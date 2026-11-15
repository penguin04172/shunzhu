//! 整句解碼：把音節序列建成詞圖，用 beam Viterbi 配合 bigram 找最佳整句。

use crate::model::{Cand, Model, UNKNOWN_SCORE};
use std::cmp::Ordering;
use std::collections::HashSet;

/// 組字區裡的一格。
#[derive(Clone, Debug, PartialEq)]
pub enum Slot {
    /// 合法的注音音節
    Reading(String),
    /// 打錯、詞庫裡不存在的音節（保留讓使用者修改）
    Invalid(String),
    /// 標點、英文等直接文字
    Literal(String),
}

impl Slot {
    pub fn is_reading(&self) -> bool {
        matches!(self, Slot::Reading(_))
    }
    pub fn text(&self) -> &str {
        match self {
            Slot::Reading(s) | Slot::Invalid(s) | Slot::Literal(s) => s,
        }
    }
}

/// 解碼時必須遵守的限制：[start, start+len) 一定是 word。
#[derive(Clone, Debug, PartialEq)]
pub struct Fixed {
    pub start: usize,
    pub len: usize,
    pub word: String,
    /// true = 使用者手動選的；false = 系統凍結的（超出修正窗口）
    pub user: bool,
}

impl Fixed {
    pub fn end(&self) -> usize {
        self.start + self.len
    }
    pub fn overlaps(&self, s: usize, e: usize) -> bool {
        self.start < e && s < self.end()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub start: usize,
    pub len: usize,
    pub word: String,
    pub user: bool,
}

impl Segment {
    pub fn end(&self) -> usize {
        self.start + self.len
    }
}

#[derive(Clone, Debug)]
pub struct Path {
    pub segs: Vec<Segment>,
    pub score: f64,
}

pub fn reading_key(slots: &[Slot]) -> Option<String> {
    let mut parts = Vec::with_capacity(slots.len());
    for s in slots {
        match s {
            Slot::Reading(r) => parts.push(r.as_str()),
            _ => return None,
        }
    }
    Some(parts.join("-"))
}

/// 每一格目前顯示的文字。
pub fn per_slot_text(segs: &[Segment], n: usize) -> Vec<String> {
    let mut out = vec![String::new(); n];
    for s in segs {
        let chars: Vec<char> = s.word.chars().collect();
        if chars.len() == s.len {
            for (k, c) in chars.iter().enumerate() {
                if s.start + k < n {
                    out[s.start + k] = c.to_string();
                }
            }
        } else if s.start < n {
            out[s.start] = s.word.clone();
        }
    }
    out
}

struct Edge {
    len: usize,
    word: String,
    cand: Option<Cand>,
    user: bool,
}

struct State {
    score: f64,
    prev: String,
    back: Option<(usize, usize)>,
    seg: Option<Segment>,
}

const BEAM: usize = 12;

fn prune(v: &mut Vec<State>) {
    v.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(Ordering::Equal));
    let mut seen = HashSet::new();
    v.retain(|s| seen.insert(s.prev.clone()));
    v.truncate(BEAM);
}

fn edges_from(slots: &[Slot], fixed: &[Fixed], m: &Model, i: usize) -> Vec<Edge> {
    let n = slots.len();
    if let Some(f) = fixed.iter().find(|f| f.start == i) {
        let end = f.end().min(n);
        let cand = reading_key(&slots[i..end]).map(|key| {
            m.words(&key).into_iter().find(|c| c.word == f.word).unwrap_or(Cand {
                word: f.word.clone(),
                base: -4.0 * f.len as f64,
                boost: 0.0,
            })
        });
        return vec![Edge { len: end - i, word: f.word.clone(), cand, user: f.user }];
    }
    if fixed.iter().any(|f| f.start < i && i < f.end()) {
        return vec![];
    }
    if let Slot::Invalid(t) | Slot::Literal(t) = &slots[i] {
        return vec![Edge { len: 1, word: t.clone(), cand: None, user: false }];
    }
    let mut out = Vec::new();
    for len in 1..=m.max_len() {
        let j = i + len;
        if j > n || !slots[j - 1].is_reading() || fixed.iter().any(|f| f.overlaps(i, j)) {
            break;
        }
        let key = reading_key(&slots[i..j]).unwrap();
        for c in m.words(&key) {
            out.push(Edge { len, word: c.word.clone(), cand: Some(c), user: false });
        }
    }
    if !out.iter().any(|e| e.len == 1) {
        out.push(Edge { len: 1, word: slots[i].text().to_string(), cand: None, user: false });
    }
    out
}

pub fn decode(slots: &[Slot], fixed: &[Fixed], m: &Model) -> Option<Path> {
    let n = slots.len();
    if n == 0 {
        return Some(Path { segs: vec![], score: 0.0 });
    }
    let mut lat: Vec<Vec<State>> = (0..=n).map(|_| Vec::new()).collect();
    lat[0].push(State { score: 0.0, prev: String::new(), back: None, seg: None });
    for i in 0..n {
        prune(&mut lat[i]);
        if lat[i].is_empty() {
            continue;
        }
        let edges = edges_from(slots, fixed, m, i);
        let (head, tail) = lat.split_at_mut(i + 1);
        let cur = &head[i];
        for e in &edges {
            let j = i + e.len;
            for (si, s) in cur.iter().enumerate() {
                let (gain, prev) = match &e.cand {
                    Some(c) => (m.transition(&s.prev, c), e.word.clone()),
                    None => (UNKNOWN_SCORE * e.len as f64, String::new()),
                };
                tail[j - i - 1].push(State {
                    score: s.score + gain,
                    prev,
                    back: Some((i, si)),
                    seg: Some(Segment { start: i, len: e.len, word: e.word.clone(), user: e.user }),
                });
            }
        }
    }
    prune(&mut lat[n]);
    let score = lat[n].first()?.score;
    let mut segs = Vec::new();
    let mut cur = (n, 0usize);
    loop {
        let st = &lat[cur.0][cur.1];
        if let Some(s) = &st.seg {
            segs.push(s.clone());
        }
        match st.back {
            Some(b) => cur = b,
            None => break,
        }
    }
    segs.reverse();
    Some(Path { segs, score })
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub start: usize,
    pub len: usize,
    pub word: String,
    pub score: f64,
}

/// 涵蓋位置 p 的所有候選詞：長詞在前，同長度依分數排序。
pub fn candidates_at(slots: &[Slot], p: usize, m: &Model) -> Vec<Candidate> {
    let n = slots.len();
    let ml = m.max_len();
    let mut out = Vec::new();
    for s in (p + 1).saturating_sub(ml)..=p {
        for e in (p + 1)..=n.min(s + ml) {
            if let Some(key) = reading_key(&slots[s..e]) {
                for c in m.words(&key) {
                    out.push(Candidate { start: s, len: e - s, word: c.word.clone(), score: c.base + c.boost });
                }
            }
        }
    }
    out.sort_by(|a, b| b.len.cmp(&a.len).then(b.score.partial_cmp(&a.score).unwrap_or(Ordering::Equal)));
    let mut seen = HashSet::new();
    out.retain(|c| seen.insert((c.word.clone(), c.start)));
    out
}
