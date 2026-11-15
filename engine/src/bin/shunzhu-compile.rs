//! 把文字詞庫（＋可選的 bigram、語料詞頻）編譯成二進位詞庫 shunzhu.dict。
//!
//! 用法：shunzhu-compile --dict mcbopomofo.tsv [--bigram bigram.tsv] [--unigram unigram.tsv] --out shunzhu.dict

use shunzhu_engine::load_dict;
use std::time::Instant;

fn main() {
    if let Err(e) = run() {
        eprintln!("錯誤：{e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let (mut dict, mut bigram, mut unigram, mut out) = (None, None, None, None);
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let v = || -> Result<String, String> { Err(format!("{a} 需要參數")) };
        match a.as_str() {
            "--dict" => dict = Some(it.next().map_or_else(v, Ok)?),
            "--bigram" => bigram = Some(it.next().map_or_else(v, Ok)?),
            "--unigram" => unigram = Some(it.next().map_or_else(v, Ok)?),
            "--out" => out = Some(it.next().map_or_else(v, Ok)?),
            _ => return Err(format!("不認得的參數 {a}")),
        }
    }
    let dict = dict.ok_or("需要 --dict")?;
    let out = out.ok_or("需要 --out")?;
    let start = Instant::now();
    let d = load_dict(&dict, bigram.as_deref(), unigram.as_deref())?;
    let bin = d.to_binary().ok_or("--dict 已經是二進位詞庫")?;
    std::fs::write(&out, &bin).map_err(|e| format!("寫不進 {out}：{e}"))?;
    eprintln!(
        "{out}：{:.1} MB（{}bigram，{:.1} 秒）",
        bin.len() as f64 / 1_048_576.0,
        if bigram.is_some() { "含 " } else { "不含 " },
        start.elapsed().as_secs_f64()
    );
    Ok(())
}
