//! 從小麥注音原始資料產生順注詞庫，以及用 Postprocess.txt 的 assert 做回歸測試。

use shunzhu_engine::decoder::{self, Slot};
use shunzhu_engine::syllable::normalize_reading;
use shunzhu_engine::{Dict, Model, UserModel};
use std::collections::HashMap;
use std::error::Error;
use std::fs;
use std::path::Path;

type R<T> = Result<T, Box<dyn Error>>;

/// 從來沒出現在語料裡的字
const UNK_LOG_FREQ: f64 = -99.0;
/// 破音字非主要讀音的預設分數
const H_DEFLT_FREQ: f64 = -6.8;
const LN2: f64 = std::f64::consts::LN_2;

fn data_lines(text: &str) -> impl Iterator<Item = Vec<&str>> {
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| l.split_whitespace().collect::<Vec<_>>())
}

fn hetero(dir: &Path, name: &str) -> R<HashMap<String, String>> {
    let text = fs::read_to_string(dir.join(name))?;
    Ok(data_lines(&text)
        .filter(|f| f.len() >= 2)
        .map(|f| (f[0].to_string(), normalize_reading(f[1])))
        .collect())
}

/// 對應 frequency_builder.py：詞頻（扣除 exclusion）→ log10 機率，長詞乘上 2.7^(字數-1)。
fn phrase_freq(dir: &Path) -> R<Vec<(String, f64)>> {
    let occ_text = fs::read_to_string(dir.join("phrase.occ"))?;
    let mut order = Vec::new();
    let mut occ: HashMap<String, i64> = HashMap::new();
    for f in data_lines(&occ_text) {
        if f.len() < 2 {
            continue;
        }
        let Ok(n) = f[1].parse::<i64>() else { continue };
        if occ.insert(f[0].to_string(), n).is_none() {
            order.push(f[0].to_string());
        }
    }
    let excl_text = fs::read_to_string(dir.join("exclusion.txt"))?;
    for f in data_lines(&excl_text) {
        if f.len() < 2 || !f[1].contains(f[0]) {
            continue;
        }
        if let Some(&v) = occ.get(f[1]) {
            if let Some(k) = occ.get_mut(f[0]) {
                *k -= v;
            }
        }
    }
    const FSCALE: f64 = 2.7;
    let weight = |w: &str| FSCALE.powi(w.chars().count() as i32 - 1);
    let norm: f64 = occ.iter().map(|(k, &v)| weight(k) * v as f64).sum();
    Ok(order
        .into_iter()
        .map(|k| {
            let v = occ[&k];
            let count = if v < 1 { 0.5 } else { v as f64 };
            let s = (weight(&k) * count / norm).log10();
            (k, s)
        })
        .collect())
}

pub fn build(src: &str, out_path: &str) -> R<()> {
    let dir = Path::new(src);
    let phon1 = hetero(dir, "heterophony1.list")?;
    let phon2 = hetero(dir, "heterophony2.list")?;
    let phon3 = hetero(dir, "heterophony3.list")?;

    // 詞 → 讀音（保持原始順序）
    let mut readings: HashMap<String, Vec<String>> = HashMap::new();
    let mut char_order: Vec<String> = Vec::new();
    let base = fs::read_to_string(dir.join("BPMFBase.txt"))?;
    for f in data_lines(&base) {
        if f.len() < 2 {
            continue;
        }
        let v = readings.entry(f[0].to_string()).or_default();
        if v.is_empty() {
            char_order.push(f[0].to_string());
        }
        v.push(normalize_reading(f[1]));
    }
    let maps = fs::read_to_string(dir.join("BPMFMappings.txt"))?;
    for f in data_lines(&maps) {
        if f.len() < 2 {
            continue;
        }
        readings.entry(f[0].to_string()).or_default().push(normalize_reading(&f[1..].join("-")));
    }

    // 詞 → 分數：先放所有單字（UNK），再用詞頻覆蓋
    let mut scores: Vec<(String, f64)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for c in &char_order {
        index.insert(c.clone(), scores.len());
        scores.push((c.clone(), UNK_LOG_FREQ));
    }
    let mut skipped = 0;
    for (k, s) in phrase_freq(dir)? {
        if !readings.contains_key(&k) {
            skipped += 1;
            continue;
        }
        match index.get(&k) {
            Some(&i) => scores[i].1 = s,
            None => {
                index.insert(k.clone(), scores.len());
                scores.push((k, s));
            }
        }
    }

    // 對應 main_compiler.py 的破音字處理
    let mut rows: Vec<(String, String, f64)> = Vec::new();
    for (word, score) in &scores {
        let Some(rs) = readings.get(word) else { continue };
        for r in rs {
            let s = match phon1.get(word) {
                None => *score,
                Some(p1) if p1 == r => *score,
                _ => match phon2.get(word) {
                    None => H_DEFLT_FREQ,
                    Some(p2) if p2 == r => (score - LN2).max(H_DEFLT_FREQ),
                    _ => match phon3.get(word) {
                        Some(p3) if p3 == r => (score - 2.0 * LN2).max(H_DEFLT_FREQ),
                        _ => H_DEFLT_FREQ,
                    },
                },
            };
            rows.push((r.clone(), word.clone(), s));
        }
    }

    postprocess(dir, &mut rows)?;

    let mut out = String::from("# 順注詞庫，由小麥注音原始資料產生（MIT 授權，見 third_party/mcbopomofo/LICENSE.txt）\n");
    out.push_str("# 讀音\t詞\tlog10機率\n");
    for (r, w, s) in &rows {
        if r.split('-').count() == w.chars().count() {
            out.push_str(&format!("{r}\t{w}\t{s:.6}\n"));
        }
    }
    fs::write(out_path, out)?;
    println!("產生 {} 筆 → {out_path}（略過 {skipped} 個沒有讀音的詞頻項目）", rows.len());
    Ok(())
}

/// 對應 postprocess.py 的兩種提升指令。
fn postprocess(dir: &Path, rows: &mut [(String, String, f64)]) -> R<()> {
    let text = fs::read_to_string(dir.join("Postprocess.txt"))?;
    let mut eps = 0.001;
    for f in data_lines(&text) {
        match (f.first().copied(), f.len()) {
            (Some("epsilon"), 2) => eps = f[1].parse().unwrap_or(eps),
            (Some("promote-over-single-syllables"), 3) => {
                let (word, reading) = (f[1], normalize_reading(f[2]));
                let target: f64 = reading
                    .split('-')
                    .map(|syl| {
                        rows.iter()
                            .filter(|r| r.0 == syl)
                            .map(|r| r.2)
                            .fold(f64::NEG_INFINITY, f64::max)
                    })
                    .sum::<f64>()
                    + eps;
                promote(rows, word, &reading, target);
            }
            (Some("promote-over-peers"), 3) => {
                let (word, reading) = (f[1], normalize_reading(f[2]));
                let target = rows
                    .iter()
                    .filter(|r| r.0 == reading && r.1 != word)
                    .map(|r| r.2)
                    .fold(f64::NEG_INFINITY, f64::max)
                    + eps;
                promote(rows, word, &reading, target);
            }
            _ => {}
        }
    }
    Ok(())
}

fn promote(rows: &mut [(String, String, f64)], word: &str, reading: &str, target: f64) {
    for r in rows.iter_mut().filter(|r| r.0 == reading && r.1 == word) {
        if target.is_finite() && r.2 < target {
            r.2 = target;
        }
    }
}

/// 用 Postprocess.txt 的 assert 句子測試解碼結果（只比較文字，不比較斷詞）。
pub fn check(dict_path: &str, asserts_path: &str, bigram_path: Option<&str>) -> R<()> {
    let mut d = Dict::new();
    d.load_words(&fs::read_to_string(dict_path)?);
    if let Some(b) = bigram_path {
        d.load_bigrams(&fs::read_to_string(b)?);
    }
    let m = Model::new(d, UserModel::new());
    let text = fs::read_to_string(asserts_path)?;
    let (mut pass, mut fail) = (0, 0);
    for f in data_lines(&text) {
        if f.first() != Some(&"assert") || f.len() != 3 {
            continue;
        }
        let slots: Vec<Slot> = normalize_reading(f[1]).split('-').map(|r| Slot::Reading(r.to_string())).collect();
        let want: String = f[2].split('-').collect();
        let got: String = decoder::decode(&slots, &[], &m)
            .map(|p| p.segs.iter().map(|s| s.word.as_str()).collect())
            .unwrap_or_default();
        if got == want {
            pass += 1;
        } else {
            fail += 1;
            println!("✗ {}：期望 {want}，得到 {got}", f[1]);
        }
    }
    println!("通過 {pass}，失敗 {fail}");
    Ok(())
}
