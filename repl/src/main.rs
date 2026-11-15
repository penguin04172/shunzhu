//! 順注（Shunzhu）終端機試打工具。
//!
//! 互動模式：  cargo run -p shunzhu-repl
//! 腳本模式：  cargo run -p shunzhu-repl -- --keys "ji3vu;3fm4<enter>"
//! 產生詞庫：  cargo run -p shunzhu-repl -- build-dict third_party/mcbopomofo engine/data/mcbopomofo.tsv
//! 回歸測試：  cargo run -p shunzhu-repl -- check engine/data/mcbopomofo.tsv third_party/mcbopomofo/Postprocess.txt
//! 匯入其他詞庫：cargo run -p shunzhu-repl -- import <來源檔> <輸出.tsv>
//! 選項：      --dict 詞庫（文字檔或 shunzhu.dict）
//!               預設：有 engine/data/shunzhu.dict 就用它，否則用 engine/data/mcbopomofo.tsv
//!                     加上存在的 engine/data/bigram.tsv、unigram.tsv
//!             --bigram bigram.tsv  --no-bigram（文字詞庫時不載入 bigram 與語料詞頻）
//!             --sample（用內建小詞庫）  --user 使用者檔.tsv（預設 user.tsv）

mod dictgen;

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::style::{Print, Stylize};
use crossterm::{cursor, execute, queue, terminal};
use std::error::Error;
use std::fs;
use std::io::{stdout, Write};
use std::path::Path;
use std::time::Instant;
use shunzhu_engine::syllable::{is_bopomofo_char, normalize_reading};
use shunzhu_engine::{load_dict, Composer, Key, Mode, Model, SpanKind, UserModel};

type R<T> = Result<T, Box<dyn Error>>;

const DATA_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/data");

struct Opts {
    dict: Option<String>,
    sample: bool,
    bigram: Option<String>,
    no_bigram: bool,
    user: String,
    keys: Option<String>,
}

fn main() -> R<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let sub = args.first().map(|s| s.as_str());
    match sub {
        Some("import") | Some("build-dict") | Some("check") => {
            if args.len() < 3 {
                return Err(format!("用法：{} <來源> <輸出或檔案>", args[0]).into());
            }
            return match sub {
                Some("import") => import(&args[1], &args[2]),
                Some("build-dict") => dictgen::build(&args[1], &args[2]),
                _ => dictgen::check(&args[1], &args[2], args.get(3).map(|s| s.as_str())),
            };
        }
        _ => {}
    }
    let mut o = Opts { dict: None, sample: false, bigram: None, no_bigram: false, user: "user.tsv".into(), keys: None };
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dict" => o.dict = it.next(),
            "--sample" => o.sample = true,
            "--bigram" => o.bigram = it.next(),
            "--no-bigram" => o.no_bigram = true,
            "--user" => o.user = it.next().ok_or("--user 需要檔名")?,
            "--keys" => o.keys = it.next(),
            _ => return Err(format!("不認得的參數：{a}").into()),
        }
    }
    let user = fs::read_to_string(&o.user).map(|t| UserModel::parse(&t)).unwrap_or_default();
    let model = if o.sample {
        Model::sample(user)
    } else {
        let existing = |name: &str| {
            let p = format!("{DATA_DIR}/{name}");
            Path::new(&p).exists().then_some(p)
        };
        let compiled = existing("shunzhu.dict");
        let use_compiled = o.dict.is_none() && o.bigram.is_none() && !o.no_bigram && compiled.is_some();
        let dict_path = match (&o.dict, use_compiled) {
            (Some(d), _) => d.clone(),
            (None, true) => compiled.unwrap(),
            (None, false) => format!("{DATA_DIR}/mcbopomofo.tsv"),
        };
        let (bigram, unigram) = if o.no_bigram {
            (None, None)
        } else {
            (o.bigram.clone().or_else(|| existing("bigram.tsv")), existing("unigram.tsv"))
        };
        let start = Instant::now();
        let d = load_dict(&dict_path, bigram.as_deref(), unigram.as_deref())
            .map_err(|e| format!("{e}；先執行 build-dict，或加 --sample 用內建小詞庫"))?;
        if o.keys.is_none() {
            eprintln!("載入 {dict_path}（{:.2} 秒）", start.elapsed().as_secs_f64());
        }
        Model::new(d, user)
    };
    let mut c = Composer::new(model);
    match &o.keys {
        Some(k) => script(&mut c, k, &o.user),
        None => interactive(&mut c, &o.user),
    }
}

fn save_user(c: &Composer, path: &str) {
    let _ = fs::write(path, c.model.user.serialize());
}

// ---------- 腳本模式 ----------

/// 按鍵腳本：一般字元直接打；特殊鍵用 <名稱>，例如 <enter> <down> <bs>；
/// Ctrl+符號用 <c-X>，例如 <c-,>。
fn parse_keys(s: &str) -> R<Vec<Key>> {
    let mut out = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        i += 1;
        if ch == '<' {
            // <c-X>：Ctrl + 任意字元
            if chars.get(i) == Some(&'c') && chars.get(i + 1) == Some(&'-') && chars.get(i + 3) == Some(&'>') {
                out.push(Key::Ctrl(chars[i + 2]));
                i += 4;
                continue;
            }
            // <名稱>：名稱是小寫英文字母時才算特殊鍵，否則 '<' 就是一般按鍵
            let name: Option<String> = chars[i..]
                .iter()
                .position(|&c| c == '>')
                .map(|n| chars[i..i + n].iter().collect::<String>())
                .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_lowercase()));
            if let Some(name) = name {
                i += name.chars().count() + 1;
                out.push(match name.as_str() {
                    "left" => Key::Left,
                    "right" => Key::Right,
                    "up" => Key::Up,
                    "down" => Key::Down,
                    "home" => Key::Home,
                    "end" => Key::End,
                    "bs" => Key::Backspace,
                    "del" => Key::Delete,
                    "enter" => Key::Enter,
                    "esc" => Key::Esc,
                    "space" => Key::Space,
                    "tab" => Key::Tab,
                    "pgup" => Key::PageUp,
                    "pgdn" => Key::PageDown,
                    "toggle" => Key::ToggleMode,
                    _ => return Err(format!("不認得的按鍵 <{name}>").into()),
                });
                continue;
            }
        }
        out.push(if ch == ' ' { Key::Space } else { Key::Char(ch) });
    }
    Ok(out)
}

fn plain_preedit(c: &Composer) -> String {
    let p = c.preedit();
    let mut s = String::new();
    let mut pos = 0;
    for span in &p.spans {
        for ch in span.text.chars() {
            if pos == p.cursor {
                s.push('|');
            }
            s.push(ch);
            pos += 1;
        }
        s.push_str(match span.kind {
            SpanKind::Invalid => "[錯]",
            SpanKind::AutoChanged => "[改]",
            SpanKind::UserPicked => "[選]",
            _ => "",
        });
    }
    if pos == p.cursor {
        s.push('|');
    }
    s
}

fn script(c: &mut Composer, keys: &str, user_path: &str) -> R<()> {
    let mut committed = String::new();
    for k in parse_keys(keys)? {
        let r = c.process_key(k);
        if let Some(t) = r.commit {
            committed += &t;
            save_user(c, user_path);
        }
    }
    println!("已送出：{committed}");
    println!("組字區：{}", plain_preedit(c));
    if let Some(v) = c.candidates() {
        println!("候選窗：{}", if v.expanded { "（展開）" } else { "" });
        for row in candidate_rows(&v) {
            let line: String = row.iter().map(|(cell, sel)| if *sel { format!("[{}]", cell.trim()) } else { cell.clone() }).collect();
            println!("  {line}");
        }
    }
    if let Some(s) = &c.status {
        println!("提示：{s}");
    }
    Ok(())
}

/// 候選窗的每一列：收合時一列一個字；展開時一列有各欄的字。回傳 (顯示文字, 是否選中)。
fn candidate_rows(v: &shunzhu_engine::CandidateView) -> Vec<Vec<(String, bool)>> {
    let width = |col: &Vec<String>| col.iter().map(|w| w.chars().count()).max().unwrap_or(1);
    let pad = |w: &str, n: usize| format!("{w}{}", "\u{3000}".repeat(n.saturating_sub(w.chars().count())));
    if !v.expanded {
        let n = width(&v.items);
        return v
            .items
            .iter()
            .enumerate()
            .map(|(i, w)| vec![(format!("{}. {}", i + 1, pad(w, n)), i == v.selected_in_page)])
            .collect();
    }
    let rows = v.columns.iter().map(|c| c.len()).max().unwrap_or(0);
    (0..rows)
        .map(|r| {
            let mut row = vec![(format!("{}. ", r + 1), false)];
            for (ci, col) in v.columns.iter().enumerate() {
                let cell = col.get(r).map(|w| pad(w, width(col))).unwrap_or_else(|| pad("", width(col)));
                row.push((format!("{cell}\u{3000}"), ci == v.column && r == v.selected_in_page));
            }
            row
        })
        .collect()
}

// ---------- 互動模式 ----------

fn map_key(code: KeyCode, mods: KeyModifiers) -> Option<Key> {
    if mods.contains(KeyModifiers::CONTROL) {
        return match code {
            KeyCode::Char(c) => Some(Key::Ctrl(c)),
            _ => None,
        };
    }
    Some(match code {
        KeyCode::Char(' ') => Key::Space,
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Delete => Key::Delete,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Tab => Key::Tab,
        KeyCode::F(2) => Key::ToggleMode,
        _ => return None,
    })
}

fn render(c: &Composer, committed: &str) -> R<()> {
    let mut out = stdout();
    queue!(out, cursor::MoveTo(0, 0), terminal::Clear(terminal::ClearType::All))?;
    let mode = if c.mode() == Mode::Chinese { "中" } else { "英" };
    queue!(
        out,
        Print(format!(
            "[{mode}] 順注試打 — Enter 送出｜↓/空白 選字｜←→ 移動｜Ctrl+符號 全形符號｜F2 中/英｜Ctrl+C 離開\r\n\r\n"
        ))
    )?;
    let tail: String = {
        let v: Vec<char> = committed.chars().collect();
        v[v.len().saturating_sub(60)..].iter().collect()
    };
    queue!(out, Print("已送出："), Print(tail), Print("\r\n"))?;
    queue!(out, Print("組字區："))?;
    let p = c.preedit();
    let mut pos = 0;
    for span in &p.spans {
        for ch in span.text.chars() {
            if pos == p.cursor {
                queue!(out, Print("│".dark_grey()))?;
            }
            let s = ch.to_string();
            let styled = match span.kind {
                SpanKind::Normal | SpanKind::Literal => s.underlined(),
                SpanKind::UserPicked => s.green().underlined(),
                SpanKind::AutoChanged => s.black().on_yellow(),
                SpanKind::Invalid => s.red().underlined(),
                SpanKind::Pending => s.cyan(),
            };
            queue!(out, Print(styled))?;
            pos += 1;
        }
    }
    if pos == p.cursor {
        queue!(out, Print("│".dark_grey()))?;
    }
    queue!(out, Print("\r\n"))?;
    if let Some(v) = c.candidates() {
        queue!(out, Print("候選窗：（→ 展開／← 收合）\r\n"))?;
        for row in candidate_rows(&v) {
            queue!(out, Print("  "))?;
            for (cell, selected) in row {
                if selected {
                    queue!(out, Print(cell.black().on_cyan()))?;
                } else {
                    queue!(out, Print(cell))?;
                }
            }
            queue!(out, Print("\r\n"))?;
        }
    } else {
        queue!(out, Print("\r\n"))?;
    }
    if let Some(s) = &c.status {
        queue!(out, Print(s.as_str().yellow()))?;
    }
    queue!(out, Print("\r\n\r\n綠＝你選的字　黃底＝被自動修改　紅＝打錯的注音\r\n"))?;
    out.flush()?;
    Ok(())
}

fn interactive(c: &mut Composer, user_path: &str) -> R<()> {
    terminal::enable_raw_mode()?;
    execute!(stdout(), terminal::EnterAlternateScreen)?;
    let mut committed = String::new();
    let res = (|| -> R<()> {
        loop {
            render(c, &committed)?;
            let Event::Key(ev) = event::read()? else { continue };
            if ev.kind != KeyEventKind::Press {
                continue;
            }
            if ev.modifiers.contains(KeyModifiers::CONTROL) && matches!(ev.code, KeyCode::Char('c') | KeyCode::Char('q')) {
                return Ok(());
            }
            let Some(k) = map_key(ev.code, ev.modifiers) else { continue };
            let r = c.process_key(k);
            if let Some(t) = r.commit {
                committed += &t;
                save_user(c, user_path);
            }
            if !r.handled {
                // 模擬應用程式收到按鍵
                match k {
                    Key::Char(ch) => committed.push(ch),
                    Key::Space => committed.push(' '),
                    Key::Enter => committed.push_str(" ⏎ "),
                    Key::Backspace => {
                        committed.pop();
                    }
                    _ => {}
                }
            }
        }
    })();
    execute!(stdout(), terminal::LeaveAlternateScreen)?;
    terminal::disable_raw_mode()?;
    res
}

// ---------- 匯入其他格式的詞庫 ----------

/// 支援兩種常見格式：
/// - 小麥注音 data.txt：`讀音 詞 log機率`（或 `詞 讀音 分數`），多音節用 `-` 連接
/// - 新酷音 tsi.src：`詞 頻率 ㄘˊ ㄏㄨㄟˋ`（讀音以空白分開、分數是正整數頻率）
fn import(src: &str, out_path: &str) -> R<()> {
    let text = fs::read_to_string(src)?;
    let mut rows: Vec<(String, String, f64)> = Vec::new();
    for line in text.lines() {
        if line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        let bpmf: Vec<&str> = f.iter().copied().filter(|x| x.chars().any(is_bopomofo_char)).collect();
        if bpmf.is_empty() {
            continue;
        }
        let rest: Vec<&str> = f.iter().copied().filter(|x| !x.chars().any(is_bopomofo_char)).collect();
        let score = rest.iter().find_map(|x| x.parse::<f64>().ok());
        let Some(word) = rest.iter().find(|x| x.parse::<f64>().is_err()) else { continue };
        let reading = normalize_reading(&bpmf.join("-"));
        if reading.split('-').count() != word.chars().count() {
            continue;
        }
        rows.push((reading, word.to_string(), score.unwrap_or(-8.0)));
    }
    // 全部是正數 → 視為頻率，換算成 log10 機率
    if !rows.is_empty() && rows.iter().all(|r| r.2 >= 0.0) {
        let total: f64 = rows.iter().map(|r| r.2 + 1.0).sum();
        for r in &mut rows {
            r.2 = ((r.2 + 1.0) / total).log10();
        }
    }
    let mut out = String::from("# 由 shunzhu-repl import 產生\n");
    for (r, w, p) in &rows {
        out.push_str(&format!("{r}\t{w}\t{p:.4}\n"));
    }
    fs::write(out_path, out)?;
    println!("匯入 {} 筆 → {out_path}", rows.len());
    Ok(())
}
