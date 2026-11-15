//! 順注 bigram 訓練工具：從語料統計「哪兩個詞常接在一起」。
//!
//! 用法：
//!   cargo run --release -p shunzhu-trainer -- \
//!     --dict engine/data/mcbopomofo.tsv --base third_party/mcbopomofo/BPMFBase.txt \
//!     --out engine/data/bigram.tsv \
//!     corpus/zhwiki.xml.bz2 corpus/zhwikinews.xml.bz2 corpus/opensubtitles_zh_TW.txt.gz:20
//!
//! 語料檔後面可以加 `:權重`，讓小語料（例如字幕）不會被維基百科淹沒。
//! 支援 .xml.bz2（維基百科 dump）、.txt.gz、.txt。
//!
//! 流程：抽出連續漢字 → 含非 Big5 字（多半是簡體）的片段整段捨棄 →
//! 用詞庫的詞頻做最大機率斷詞 → 統計相鄰詞 → 只保留「比隨機更常一起出現」的組合。

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::time::Instant;

type R<T> = Result<T, Box<dyn Error>>;

/// 字典樹節點：(子節點清單, 這個節點結束的詞: (詞 id, log10 分數))
type Node = (Vec<(char, u32)>, Option<(u32, f32)>);
/// 詞 → (最常見的讀音, 分數)
type ReadingMap = HashMap<String, (String, f32)>;

/// 斷詞用的字典樹
struct Trie {
    root: HashMap<char, u32>,
    /// (子節點清單, 這個節點結束的詞: (詞 id, log10 分數))
    nodes: Vec<Node>,
    words: Vec<String>,
    max_len: usize,
}

impl Trie {
    fn new() -> Self {
        Self { root: HashMap::new(), nodes: vec![(vec![], None)], words: vec![], max_len: 1 }
    }

    fn child(&self, node: u32, c: char) -> Option<u32> {
        if node == 0 {
            self.root.get(&c).copied()
        } else {
            self.nodes[node as usize].0.iter().find(|x| x.0 == c).map(|x| x.1)
        }
    }

    fn insert(&mut self, word: &str, score: f32) {
        let mut node = 0u32;
        for c in word.chars() {
            node = match self.child(node, c) {
                Some(n) => n,
                None => {
                    let n = self.nodes.len() as u32;
                    self.nodes.push((vec![], None));
                    if node == 0 {
                        self.root.insert(c, n);
                    } else {
                        self.nodes[node as usize].0.push((c, n));
                    }
                    n
                }
            };
        }
        let slot = &mut self.nodes[node as usize].1;
        match slot {
            Some((_, s)) => *s = s.max(score),
            None => {
                *slot = Some((self.words.len() as u32, score));
                self.words.push(word.to_string());
                self.max_len = self.max_len.max(word.chars().count());
            }
        }
    }

    /// 最大機率斷詞；回傳詞 id 序列，找不到的字回傳 None（當作斷點）。
    fn segment(&self, chars: &[char], out: &mut Vec<Option<u32>>) {
        const UNK: f32 = -20.0;
        let n = chars.len();
        let mut best = vec![f32::NEG_INFINITY; n + 1];
        let mut back: Vec<(usize, Option<u32>)> = vec![(0, None); n + 1];
        best[0] = 0.0;
        for i in 0..n {
            if best[i] == f32::NEG_INFINITY {
                continue;
            }
            let mut node = 0u32;
            let mut matched_single = false;
            for (k, &c) in chars[i..n.min(i + self.max_len)].iter().enumerate() {
                let Some(next) = self.child(node, c) else { break };
                node = next;
                if let Some((id, s)) = self.nodes[node as usize].1 {
                    let j = i + k + 1;
                    if k == 0 {
                        matched_single = true;
                    }
                    if best[i] + s > best[j] {
                        best[j] = best[i] + s;
                        back[j] = (i, Some(id));
                    }
                }
            }
            if !matched_single && best[i] + UNK > best[i + 1] {
                best[i + 1] = best[i] + UNK;
                back[i + 1] = (i, None);
            }
        }
        out.clear();
        let mut j = n;
        while j > 0 {
            let (i, id) = back[j];
            out.push(id);
            j = i;
        }
        out.reverse();
    }
}

fn is_han(c: char) -> bool {
    matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '\u{20000}'..='\u{2FFFF}')
}

struct Counter {
    trie: Trie,
    big5: HashSet<char>,
    bigrams: HashMap<u64, u32>,
    /// 當作「前詞」出現的次數（後面還接著詞）
    prev_count: Vec<u64>,
    /// 總出現次數
    uni_count: Vec<u64>,
    weight: u32,
    chars_seen: u64,
    runs_rejected: u64,
    prune_floor: u32,
    max_pairs: usize,
    seg: Vec<Option<u32>>,
    buf: Vec<char>,
}

impl Counter {
    fn line(&mut self, line: &str) {
        self.buf.clear();
        for c in line.chars().chain(std::iter::once(' ')) {
            if is_han(c) {
                self.buf.push(c);
                continue;
            }
            if self.buf.len() >= 2 {
                self.run();
            }
            self.buf.clear();
        }
    }

    fn run(&mut self) {
        if self.buf.iter().any(|c| !self.big5.contains(c)) {
            self.runs_rejected += 1;
            return;
        }
        self.chars_seen += self.buf.len() as u64;
        let buf = std::mem::take(&mut self.buf);
        let mut seg = std::mem::take(&mut self.seg);
        self.trie.segment(&buf, &mut seg);
        let w = self.weight;
        for pair in seg.windows(2) {
            if let (Some(a), Some(b)) = (pair[0], pair[1]) {
                *self.bigrams.entry(((a as u64) << 32) | b as u64).or_insert(0) += w;
                self.prev_count[a as usize] += w as u64;
            }
        }
        for id in seg.iter().flatten() {
            self.uni_count[*id as usize] += w as u64;
        }
        self.seg = seg;
        self.buf = buf;
        if self.bigrams.len() > self.max_pairs {
            // 記憶體保護：丟掉出現次數很少的組合
            self.prune_floor += self.weight.max(1);
            let floor = self.prune_floor;
            self.bigrams.retain(|_, c| *c > floor);
            eprintln!("  （組合太多，已移除出現 ≤{floor} 次的組合，剩 {}）", self.bigrams.len());
        }
    }
}

fn open(path: &str) -> R<Box<dyn BufRead>> {
    let f = File::open(path)?;
    let r: Box<dyn Read> = if path.ends_with(".bz2") {
        Box::new(bzip2::read::MultiBzDecoder::new(BufReader::with_capacity(1 << 20, f)))
    } else if path.ends_with(".gz") {
        Box::new(flate2::read::MultiGzDecoder::new(BufReader::with_capacity(1 << 20, f)))
    } else {
        Box::new(f)
    };
    Ok(Box::new(BufReader::with_capacity(1 << 20, r)))
}

/// 維基百科 dump：只取主名字空間（ns=0）條目的 <text> 內容，略過重新導向。
/// 有指定 `wiki_holdout` 時，達到字數上限後改把接下來的條目寫成測試資料（不參與訓練）。
fn feed_wiki(c: &mut Counter, input: Box<dyn BufRead>, limit: u64, wiki_holdout: &mut Option<std::io::BufWriter<File>>) -> R<()> {
    const HOLDOUT_LINES: u64 = 30_000;
    let mut ns0 = false;
    let mut in_text = false;
    let mut pages = 0u64;
    let mut holding = false;
    let written = std::cell::Cell::new(0u64);
    let has_holdout = wiki_holdout.is_some();
    let start = Instant::now();
    let mut emit = |c: &mut Counter, text: &str, holding: bool| -> R<()> {
        if !holding {
            c.line(text);
        } else if let Some(out) = wiki_holdout.as_mut() {
            if text.chars().filter(|&ch| is_han(ch)).count() >= 8 {
                writeln!(out, "{text}")?;
                written.set(written.get() + 1);
            }
        }
        Ok(())
    };
    for line in input.lines() {
        let line = line?;
        let t = line.trim_start();
        if t.starts_with("<ns>") {
            ns0 = t.starts_with("<ns>0</ns>");
            continue;
        }
        if !in_text {
            if let Some(pos) = t.find("<text") {
                if !ns0 {
                    continue;
                }
                let body = &t[pos..];
                let Some(gt) = body.find('>') else { continue };
                let content = &body[gt + 1..];
                if content.starts_with("#REDIRECT") || content.starts_with("#重定向") {
                    continue;
                }
                pages += 1;
                if pages.is_multiple_of(100_000) {
                    eprintln!("  {pages} 頁，{} 萬字，{:.0} 秒", c.chars_seen / 10_000, start.elapsed().as_secs_f64());
                }
                if let Some(end) = content.find("</text>") {
                    emit(c, &content[..end], holding)?;
                } else {
                    in_text = true;
                    emit(c, content, holding)?;
                }
            }
        } else if let Some(end) = line.find("</text>") {
            emit(c, &line[..end], holding)?;
            in_text = false;
        } else {
            emit(c, &line, holding)?;
        }
        if !holding && limit > 0 && c.chars_seen >= limit {
            if !has_holdout {
                eprintln!("  達到字數上限，停止");
                break;
            }
            eprintln!("  達到字數上限，接下來的條目寫成測試資料");
            holding = true;
        }
        if holding && written.get() >= HOLDOUT_LINES {
            break;
        }
    }
    eprintln!("  共 {pages} 頁");
    Ok(())
}

fn feed_text(c: &mut Counter, input: Box<dyn BufRead>, limit: u64, holdout: &mut Holdout) -> R<()> {
    for line in input.lines() {
        let line = line?;
        if holdout.take(&line)? {
            continue;
        }
        c.line(&line);
        if limit > 0 && c.chars_seen >= limit {
            break;
        }
    }
    Ok(())
}

/// 每 N 行留一行當測試資料（不拿來訓練）。
struct Holdout {
    every: u64,
    n: u64,
    out: Option<std::io::BufWriter<File>>,
}

impl Holdout {
    fn take(&mut self, line: &str) -> R<bool> {
        let Some(out) = self.out.as_mut() else { return Ok(false) };
        self.n += 1;
        if !self.n.is_multiple_of(self.every) {
            return Ok(false);
        }
        writeln!(out, "{line}")?;
        Ok(true)
    }
}

fn load_trie(dict: &str) -> R<(Trie, ReadingMap)> {
    let mut trie = Trie::new();
    let mut reading: HashMap<String, (String, f32)> = HashMap::new();
    let text = std::fs::read_to_string(dict)?;
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() >= 3 {
            if let Ok(s) = f[2].parse::<f32>() {
                trie.insert(f[1], s);
                let e = reading.entry(f[1].to_string()).or_insert((f[0].to_string(), s));
                if s > e.1 {
                    *e = (f[0].to_string(), s);
                }
            }
        }
    }
    Ok((trie, reading))
}

/// 評估：把測試句轉成注音，交給解碼器，看能還原多少字。
fn eval(args: &[String]) -> R<()> {
    use shunzhu_engine::decoder::{decode, Slot};
    use shunzhu_engine::{Dict, Model, UserModel};
    let mut dict = String::from("engine/data/mcbopomofo.tsv");
    let mut base = String::from("third_party/mcbopomofo/BPMFBase.txt");
    let mut bigram: Option<String> = None;
    let mut lambdas: Vec<f64> = vec![0.3];
    let mut unigram: Option<String> = None;
    let mut alphas: Vec<f64> = vec![0.5];
    let mut max_sent = 3000usize;
    let mut file = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dict" => dict = it.next().ok_or("--dict")?.clone(),
            "--base" => base = it.next().ok_or("--base")?.clone(),
            "--bigram" => bigram = Some(it.next().ok_or("--bigram")?.clone()),
            "--lambda" => lambdas = it.next().ok_or("--lambda")?.split(',').map(|x| x.parse()).collect::<Result<_, _>>()?,
            "--max" => max_sent = it.next().ok_or("--max")?.parse()?,
            "--unigram" => unigram = Some(it.next().ok_or("--unigram")?.clone()),
            "--alpha" => alphas = it.next().ok_or("--alpha")?.split(',').map(|x| x.parse()).collect::<Result<_, _>>()?,
            _ => file = Some(a.clone()),
        }
    }
    let file = file.ok_or("請指定測試句檔案")?;
    let (trie, reading) = load_trie(&dict)?;
    let big5 = load_big5(&base)?;
    // 測試句：連續漢字、全是 Big5、每個詞都查得到讀音
    let mut sents: Vec<(Vec<String>, String)> = Vec::new();
    let mut seg = Vec::new();
    'lines: for line in std::fs::read_to_string(&file)?.lines() {
        let mut cur: Vec<char> = Vec::new();
        for ch in line.chars().chain(std::iter::once(' ')) {
            if is_han(ch) {
                cur.push(ch);
                continue;
            }
            if cur.len() >= 3 && cur.iter().all(|c| big5.contains(c)) {
                trie.segment(&cur, &mut seg);
                let mut rs = Vec::new();
                let mut ok = true;
                for id in &seg {
                    match id.and_then(|i| reading.get(&trie.words[i as usize])) {
                        Some((r, _)) => rs.extend(r.split('-').map(|s| s.to_string())),
                        None => ok = false,
                    }
                }
                if ok && rs.len() == cur.len() {
                    sents.push((rs, cur.iter().collect()));
                    if sents.len() >= max_sent {
                        break 'lines;
                    }
                }
            }
            cur.clear();
        }
    }
    let dict_text = std::fs::read_to_string(&dict)?;
    let bigram_text = bigram.as_ref().map(std::fs::read_to_string).transpose()?;
    let uni_text = unigram.as_ref().map(std::fs::read_to_string).transpose()?;
    for &alpha in &alphas {
    let mut d = Dict::new();
    d.load_words(&dict_text);
    if let Some(t) = &bigram_text {
        d.load_bigrams(t);
    }
    if let Some(t) = &uni_text {
        d.load_unigram(t, alpha);
    }
    let mut m = Model::new(d, UserModel::new());
    for &l in &lambdas {
        m.bigram_lambda = l;
        if uni_text.is_some() {
            print!("α={alpha:.2} ");
        }
        let (mut ok_chars, mut total_chars, mut ok_sents) = (0usize, 0usize, 0usize);
        for (rs, want) in &sents {
            let slots: Vec<Slot> = rs.iter().map(|r| Slot::Reading(r.clone())).collect();
            let got: String = decode(&slots, &[], &m).map(|p| p.segs.iter().map(|s| s.word.as_str()).collect()).unwrap_or_default();
            let same = got.chars().zip(want.chars()).filter(|(a, b)| a == b).count();
            ok_chars += same;
            total_chars += want.chars().count();
            if &got == want {
                ok_sents += 1;
            }
        }
        println!(
            "λ={l:.2}  字正確率 {:.2}%  整句正確率 {:.2}%  （{} 句，{} 字）",
            100.0 * ok_chars as f64 / total_chars as f64,
            100.0 * ok_sents as f64 / sents.len() as f64,
            sents.len(),
            total_chars
        );
    }
    }
    Ok(())
}

fn load_big5(base: &str) -> R<HashSet<char>> {
    Ok(std::fs::read_to_string(base)?
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() >= 5 && f[4].starts_with("big5")).then(|| f[0].chars().next()).flatten()
        })
        .collect())
}

/// 依「刪掉會損失多少」修剪 bigram，保留最重要的 N 組。
/// 重要度 ≈ P(前詞)·P(後|前)·log10(有這組時的機率 / 刪掉後的機率)，
/// 刪掉後該組會退回 (1-λ)·P(後)。
fn prune(args: &[String]) -> R<()> {
    let mut bigram = None;
    let mut unigram = None;
    let mut out = None;
    let mut keep: usize = 2_000_000;
    let lambda = 0.3f64;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--bigram" => bigram = it.next().cloned(),
            "--unigram" => unigram = it.next().cloned(),
            "--out" => out = it.next().cloned(),
            "--keep" => keep = it.next().ok_or("--keep 需要數字")?.parse()?,
            _ => return Err(format!("不認得的參數 {a}").into()),
        }
    }
    let (bigram, unigram, out) = (
        bigram.ok_or("需要 --bigram")?,
        unigram.ok_or("需要 --unigram")?,
        out.ok_or("需要 --out")?,
    );
    let uni_text = std::fs::read_to_string(&unigram)?;
    let uni: HashMap<&str, f64> = uni_text
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let (w, p) = l.split_once('\t')?;
            Some((w, 10f64.powf(p.parse().ok()?)))
        })
        .collect();
    let floor = uni.values().cloned().fold(f64::INFINITY, f64::min);
    let text = std::fs::read_to_string(&bigram)?;
    let mut header = Vec::new();
    let mut rows: Vec<(f64, &str)> = Vec::new();
    for line in text.lines() {
        if line.starts_with('#') {
            header.push(line);
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 3 {
            continue;
        }
        let Ok(lp) = f[2].parse::<f64>() else { continue };
        let pc = 10f64.powf(lp);
        let pp = uni.get(f[0]).copied().unwrap_or(floor);
        let pu = uni.get(f[1]).copied().unwrap_or(floor);
        let with = lambda * pc + (1.0 - lambda) * pu;
        let without = (1.0 - lambda) * pu;
        rows.push((pp * pc * (with / without).log10(), line));
    }
    let total = rows.len();
    if rows.len() > keep {
        rows.select_nth_unstable_by(keep, |a, b| b.0.partial_cmp(&a.0).unwrap());
        rows.truncate(keep);
    }
    let kept: HashSet<&str> = rows.iter().map(|r| r.1).collect();
    let mut f = std::io::BufWriter::new(File::create(&out)?);
    for h in header {
        writeln!(f, "{h}")?;
    }
    // 保持原本的順序（依前詞分組）
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        if kept.contains(line) {
            writeln!(f, "{line}")?;
        }
    }
    eprintln!("保留 {} / {total} 組 → {out}", kept.len());
    Ok(())
}

fn main() -> R<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("eval") => return eval(&args[1..]),
        Some("prune") => return prune(&args[1..]),
        _ => {}
    }
    let mut dict = String::from("engine/data/mcbopomofo.tsv");
    let mut base = String::from("third_party/mcbopomofo/BPMFBase.txt");
    let mut out = String::from("engine/data/bigram.tsv");
    let mut min_count: u64 = 5;
    let mut limit: u64 = 0;
    let mut max_pairs: usize = 60_000_000;
    let mut inputs: Vec<(String, u32)> = vec![];
    let mut holdout = Holdout { every: 50, n: 0, out: None };
    let mut uni_out: Option<String> = None;
    let mut wiki_holdout: Option<std::io::BufWriter<File>> = None;
    let mut top_k: usize = 0;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out-unigram" => uni_out = Some(it.next().ok_or("--out-unigram 需要檔名")?),
            "--top-k" => top_k = it.next().ok_or("--top-k 需要數字")?.parse()?,
            "--holdout" => holdout.out = Some(std::io::BufWriter::new(File::create(it.next().ok_or("--holdout 需要檔名")?)?)),
            "--holdout-wiki" => wiki_holdout = Some(std::io::BufWriter::new(File::create(it.next().ok_or("--holdout-wiki 需要檔名")?)?)),
            "--holdout-every" => holdout.every = it.next().ok_or("--holdout-every 需要數字")?.parse()?,
            "--dict" => dict = it.next().ok_or("--dict 需要檔名")?,
            "--base" => base = it.next().ok_or("--base 需要檔名")?,
            "--out" => out = it.next().ok_or("--out 需要檔名")?,
            "--min-count" => min_count = it.next().ok_or("--min-count 需要數字")?.parse()?,
            "--limit-chars" => limit = it.next().ok_or("--limit-chars 需要數字")?.parse()?,
            "--max-pairs" => max_pairs = it.next().ok_or("--max-pairs 需要數字")?.parse()?,
            _ => match a.rsplit_once(':') {
                Some((p, w)) if w.chars().all(|c| c.is_ascii_digit()) && !w.is_empty() => {
                    inputs.push((p.to_string(), w.parse()?))
                }
                _ => inputs.push((a, 1)),
            },
        }
    }
    if inputs.is_empty() {
        return Err("請指定至少一個語料檔".into());
    }

    // 詞庫：同一個詞取各讀音中最高的分數
    let (trie, _) = load_trie(&dict)?;
    let big5 = load_big5(&base)?;
    let nwords = trie.words.len();
    eprintln!("詞庫 {nwords} 個詞，Big5 字 {} 個", big5.len());

    let mut c = Counter {
        trie,
        big5,
        bigrams: HashMap::new(),
        prev_count: vec![0; nwords],
        uni_count: vec![0; nwords],
        weight: 1,
        chars_seen: 0,
        runs_rejected: 0,
        prune_floor: 0,
        max_pairs,
        seg: vec![],
        buf: vec![],
    };
    for (path, w) in &inputs {
        let before = c.chars_seen;
        c.weight = *w;
        eprintln!("讀取 {path}（權重 {w}）");
        let input = open(path)?;
        let lim = if limit > 0 { before + limit } else { 0 };
        if path.contains(".xml") {
            feed_wiki(&mut c, input, lim, &mut wiki_holdout)?;
        } else {
            feed_text(&mut c, input, lim, &mut holdout)?;
        }
        eprintln!("  {} 萬字（累計 {} 萬字，捨棄非 Big5 片段 {} 個），組合 {} 個",
            (c.chars_seen - before) / 10_000, c.chars_seen / 10_000, c.runs_rejected, c.bigrams.len());
    }

    // 只保留：次數夠多、而且 P(後|前) 比 P(後) 高（真的有「常接在一起」的意義）
    let total: f64 = c.uni_count.iter().sum::<u64>() as f64;
    let mut rows: Vec<(u32, u32, f64)> = c
        .bigrams
        .iter()
        .filter(|(_, &n)| n as u64 >= min_count)
        .filter_map(|(&k, &n)| {
            let (a, b) = ((k >> 32) as u32, (k & 0xffff_ffff) as u32);
            let p_cond = n as f64 / c.prev_count[a as usize] as f64;
            let p_uni = c.uni_count[b as usize] as f64 / total;
            (p_cond > p_uni * 1.5).then_some((a, b, p_cond.log10()))
        })
        .collect();
    rows.sort_by(|x, y| x.0.cmp(&y.0).then(y.2.partial_cmp(&x.2).unwrap()));
    if top_k > 0 {
        // 每個前詞只留機率最高的 top_k 個後詞，控制檔案大小
        let mut last = u32::MAX;
        let mut k = 0;
        rows.retain(|r| {
            if r.0 != last {
                last = r.0;
                k = 0;
            }
            k += 1;
            k <= top_k
        });
    }
    let mut f = std::io::BufWriter::new(File::create(&out)?);
    writeln!(f, "# 順注 bigram：前詞<TAB>後詞<TAB>log10 P(後詞|前詞)")?;
    writeln!(f, "# 由 shunzhu-trainer 從語料統計：{}", inputs.iter().map(|i| i.0.as_str()).collect::<Vec<_>>().join(", "))?;
    for (a, b, p) in &rows {
        writeln!(f, "{}\t{}\t{p:.4}", c.trie.words[*a as usize], c.trie.words[*b as usize])?;
    }
    eprintln!("寫出 {} 組 → {out}", rows.len());

    // 語料單詞詞頻（斷詞後統計，所以「學校」裡的「校」不會算進單字「校」）
    if let Some(uni_out) = &uni_out {
        let mut f = std::io::BufWriter::new(File::create(uni_out)?);
        writeln!(f, "# 順注語料詞頻：詞<TAB>log10 P(詞)")?;
        let mut n = 0;
        for (id, &cnt) in c.uni_count.iter().enumerate() {
            if cnt >= min_count {
                writeln!(f, "{}\t{:.4}", c.trie.words[id], (cnt as f64 / total).log10())?;
                n += 1;
            }
        }
        eprintln!("寫出 {n} 個詞頻 → {uni_out}");
    }
    Ok(())
}
