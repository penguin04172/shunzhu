//! 組字狀態機：處理按鍵、維護組字區、候選窗與學習。
//!
//! 設計重點：
//! - 打錯的音節保留在組字區（Invalid），Backspace 會把它拆回注音讓你修改；
//!   游標在它前面重打，新音節會直接取代它。
//! - 使用者手動選的字永遠不會被自動改掉。
//! - 只有游標前 `window` 個音節內可以被重算；更前面的字固定。
//! - 要改掉前面已顯示的字，新整句分數必須高出 `margin`；被改的字會標示出來。
//! - Ctrl+符號、Shift+標點輸入全形符號，先放進組字區，按 ↓ 可換成同組的其他符號。
//! - Shift 切換中英不送出組字區；英文模式打的字接在組字區裡。

use crate::decoder::{self, Candidate, Fixed, Path, Segment, Slot};
use crate::keymap;
use crate::model::Model;
use crate::syllable::{category, Cat, Syllable, TONE1};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Space,
    Enter,
    Esc,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Tab,
    ToggleMode,
    /// Ctrl + 字元（Shift 已套用，例如 Ctrl+Shift+; 是 Ctrl(':')）
    Ctrl(char),
}

#[derive(Debug, Default, PartialEq)]
pub struct KeyResult {
    /// false 代表輸入法不處理，按鍵應交給應用程式
    pub handled: bool,
    /// 要送給應用程式的文字
    pub commit: Option<String>,
}

impl KeyResult {
    fn handled() -> Self {
        Self { handled: true, commit: None }
    }
    fn pass() -> Self {
        Self::default()
    }
    fn commit(s: String) -> Self {
        Self { handled: true, commit: Some(s) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Chinese,
    English,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanKind {
    Normal,
    UserPicked,
    AutoChanged,
    Invalid,
    Literal,
    Pending,
}

#[derive(Clone, Debug)]
pub struct Span {
    pub text: String,
    pub kind: SpanKind,
}

#[derive(Clone, Debug)]
pub struct Preedit {
    pub spans: Vec<Span>,
    /// 游標位置（以字元計）
    pub cursor: usize,
}

impl Preedit {
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }
}

#[derive(Clone, Debug)]
pub struct CandidateView {
    /// 目前這一頁（收合時顯示的直式清單）
    pub items: Vec<String>,
    /// 選中的是第幾列（收合時是頁內第幾個；展開時是欄內第幾列）
    pub selected_in_page: usize,
    pub page: usize,
    pub pages: usize,
    /// 是否展開成多欄
    pub expanded: bool,
    /// 展開時的各欄（每欄一頁），沒展開時是空的
    pub columns: Vec<Vec<String>>,
    /// 展開時選中的是第幾欄
    pub column: usize,
}

/// 按 → 展開時並排顯示幾頁
pub const EXPAND_PAGES: usize = 4;

struct CandState {
    list: Vec<Candidate>,
    selected: usize,
    /// 正在選的字的位置；候選窗開著時游標放在這裡，讓應用程式把候選窗畫在這個字旁邊
    anchor: usize,
    /// 按 → 展開成多欄（每頁一欄，最多 EXPAND_PAGES 欄）
    expanded: bool,
}

pub struct Composer {
    pub model: Model,
    slots: Vec<Slot>,
    cursor: usize,
    pending: Syllable,
    fixed: Vec<Fixed>,
    path: Vec<Segment>,
    auto_changed: Vec<bool>,
    cands: Option<CandState>,
    /// 正在打的注音完成後要取代游標後面那個打錯的音節
    replace: bool,
    mode: Mode,
    /// 給使用者看的提示訊息
    pub status: Option<String>,
    /// 修正窗口：游標前幾個音節內允許自動重算
    pub window: usize,
    /// 要改掉已顯示的字，整句分數至少要高出多少
    pub margin: f64,
    pub page_size: usize,
}

fn punct(c: char) -> Option<&'static str> {
    Some(match c {
        '<' => "，",
        '>' => "。",
        '?' => "？",
        '!' => "！",
        ':' => "：",
        '"' => "；",
        '\'' => "、",
        '[' => "「",
        ']' => "」",
        '{' => "『",
        '}' => "』",
        '(' => "（",
        ')' => "）",
        '~' => "～",
        _ => return None,
    })
}

/// Ctrl+符號 → 全形符號。Shift 已套用在字元上，例如 Ctrl+Shift+1 會是 '!'。
pub fn ctrl_symbol(c: char) -> Option<&'static str> {
    Some(match c {
        ',' => "，",
        '.' => "。",
        ';' => "；",
        '\'' => "、",
        '/' => "？",
        '[' => "「",
        ']' => "」",
        '{' => "『",
        '}' => "』",
        ':' => "：",
        '?' => "？",
        '!' | '1' => "！",
        '(' | '9' => "（",
        ')' | '0' => "）",
        '<' => "《",
        '>' => "》",
        '-' => "—",
        '_' => "——",
        '=' => "＝",
        '+' => "＋",
        '~' | '`' => "～",
        '"' => "「",
        '\\' => "＼",
        '|' => "｜",
        '@' | '2' => "＠",
        '#' | '3' => "＃",
        '$' | '4' => "＄",
        '%' | '5' => "％",
        '&' | '7' => "＆",
        '*' | '8' => "＊",
        '^' | '6' => "…",
        _ => return None,
    })
}

/// 全形符號的變體：符號在組字區時按 ↓ 可以換成同一組的其他符號。
const SYMBOL_GROUPS: &[&[&str]] = &[
    &["，", "、", "；", "：", "﹐", "﹑", "﹔", "﹕"],
    &["。", "．", "…", "‥", "・", "‧", "﹒"],
    &["？", "！", "﹖", "﹗", "‼", "⁇", "⁉"],
    &["「", "」", "『", "』", "“", "”", "‘", "’", "〝", "〞", "﹁", "﹂", "﹃", "﹄"],
    &["（", "）", "《", "》", "〈", "〉", "【", "】", "〔", "〕", "［", "］", "｛", "｝", "﹙", "﹚"],
    &["—", "——", "～", "－", "─", "＿", "﹏"],
    &["＝", "＋", "－", "×", "÷", "±", "≠", "≒", "≦", "≧", "＜", "＞", "∞"],
    &["＄", "￥", "￡", "€", "￠"],
    &["％", "‰", "℃", "℉", "°"],
    &["＊", "※", "☆", "★", "○", "●", "◎", "◇", "◆", "□", "■", "△", "▲"],
    &["＼", "／", "｜", "∕", "∣"],
    &["＠", "＃", "＆", "§"],
];

/// 符號 s 所屬的變體組（第一個出現的組）。
pub fn symbol_variants(s: &str) -> Option<&'static [&'static str]> {
    SYMBOL_GROUPS.iter().copied().find(|g| g.contains(&s))
}

/// 在位置 p 插入（ins=true）或刪除（ins=false）一格後，調整舊的分段。
fn shift_segments(segs: &[Segment], p: usize, ins: bool) -> Vec<Segment> {
    segs.iter()
        .filter_map(|s| {
            if s.end() <= p {
                Some(s.clone())
            } else if ins && s.start >= p {
                Some(Segment { start: s.start + 1, ..s.clone() })
            } else if !ins && s.start > p {
                Some(Segment { start: s.start - 1, ..s.clone() })
            } else {
                None
            }
        })
        .collect()
}

fn flush_run(user: &mut crate::user::UserModel, run: &mut Vec<(String, String)>) {
    if (2..=4).contains(&run.len()) {
        let reading = run.iter().map(|r| r.0.as_str()).collect::<Vec<_>>().join("-");
        let word: String = run.iter().map(|r| r.1.as_str()).collect();
        user.learn_word(&reading, &word, 1.0);
    }
    run.clear();
}

impl Composer {
    pub fn new(model: Model) -> Self {
        Self {
            model,
            slots: vec![],
            cursor: 0,
            pending: Syllable::default(),
            fixed: vec![],
            path: vec![],
            auto_changed: vec![],
            cands: None,
            replace: false,
            mode: Mode::Chinese,
            status: None,
            window: 4,
            margin: 1.5,
            page_size: 9,
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn is_composing(&self) -> bool {
        !self.slots.is_empty() || !self.pending.is_empty()
    }

    pub fn process_key(&mut self, key: Key) -> KeyResult {
        self.status = None;
        if key == Key::ToggleMode {
            // 切換中英不送出組字區：沒打完的注音先留成待修改的音節，候選字照樣保留
            if !self.pending.is_empty() {
                let r = self.pending.reading();
                self.pending = Syllable::default();
                if std::mem::take(&mut self.replace) {
                    self.remove_slot(self.cursor);
                }
                self.insert_slot(Slot::Invalid(r));
            }
            self.mode = match self.mode {
                Mode::Chinese => Mode::English,
                Mode::English => Mode::Chinese,
            };
            return KeyResult::handled();
        }
        if self.cands.is_some() {
            return self.candidate_key(key);
        }
        if self.mode == Mode::English {
            // 英文模式：沒在組字就交給應用程式；組字中打的英文放進組字區，跟中文一起送出
            if !self.is_composing() {
                return KeyResult::pass();
            }
            match key {
                Key::Char(c) if c.is_ascii_graphic() => {
                    self.insert_slot(Slot::Literal(c.to_string()));
                    return KeyResult::handled();
                }
                Key::Space => {
                    self.insert_slot(Slot::Literal(" ".into()));
                    return KeyResult::handled();
                }
                Key::Char(_) | Key::Ctrl(_) => return KeyResult::pass(),
                _ => {}
            }
        }
        let composing = self.is_composing();
        let idle = self.pending.is_empty();
        match key {
            Key::Char(c) => self.on_char(c),
            Key::Ctrl(c) => match ctrl_symbol(c) {
                // 其他 Ctrl 組合（Ctrl+C、Ctrl+V…）一律交給應用程式
                None => KeyResult::pass(),
                Some(_) if !idle => KeyResult::handled(),
                Some(p) => self.insert_symbol(p),
            },
            Key::Space => {
                if !self.pending.is_empty() {
                    self.type_symbol(TONE1);
                    KeyResult::handled()
                } else if !self.slots.is_empty() {
                    // 注音打完再按空白就是空格（選字用 ↓），跟其他符號一樣先放進組字區
                    self.insert_slot(Slot::Literal(" ".into()));
                    KeyResult::handled()
                } else {
                    KeyResult::pass()
                }
            }
            Key::Enter => {
                if !self.pending.is_empty() {
                    self.status = Some("注音還沒打完（缺聲調）".into());
                    KeyResult::handled()
                } else if self.slots.is_empty() {
                    KeyResult::pass()
                } else {
                    self.commit()
                }
            }
            Key::Esc => {
                if !self.pending.is_empty() {
                    self.pending = Syllable::default();
                    self.replace = false;
                    KeyResult::handled()
                } else if composing {
                    self.clear();
                    KeyResult::handled()
                } else {
                    KeyResult::pass()
                }
            }
            _ if !composing => KeyResult::pass(),
            Key::Backspace => {
                self.backspace();
                KeyResult::handled()
            }
            Key::Delete => {
                if idle && self.cursor < self.slots.len() {
                    self.remove_slot(self.cursor);
                }
                KeyResult::handled()
            }
            Key::Left => {
                if idle && self.cursor > 0 {
                    self.cursor -= 1;
                }
                KeyResult::handled()
            }
            Key::Right => {
                if idle && self.cursor < self.slots.len() {
                    self.cursor += 1;
                }
                KeyResult::handled()
            }
            Key::Home => {
                if idle {
                    self.cursor = 0;
                }
                KeyResult::handled()
            }
            Key::End => {
                if idle {
                    self.cursor = self.slots.len();
                }
                KeyResult::handled()
            }
            Key::Down => {
                if idle {
                    self.open_candidates();
                }
                KeyResult::handled()
            }
            _ => KeyResult::handled(),
        }
    }

    fn on_char(&mut self, c: char) -> KeyResult {
        if let Some(sym) = keymap::standard(c) {
            if category(sym) == Some(Cat::Tone) && !self.pending.has_sound() {
                return if self.is_composing() { KeyResult::handled() } else { KeyResult::pass() };
            }
            self.type_symbol(sym);
            return KeyResult::handled();
        }
        if !self.pending.is_empty() {
            return KeyResult::handled();
        }
        if let Some(p) = punct(c) {
            return self.insert_symbol(p);
        }
        if self.is_composing() {
            if c.is_ascii_graphic() {
                self.insert_slot(Slot::Literal(c.to_string()));
            }
            KeyResult::handled()
        } else {
            KeyResult::pass()
        }
    }

    /// 全形符號一律放進組字區（並固定它前面的字），按 ↓ 可以換成其他變體，Enter 送出。
    fn insert_symbol(&mut self, p: &str) -> KeyResult {
        self.insert_slot(Slot::Literal(p.to_string()));
        KeyResult::handled()
    }

    /// 游標正好在打錯的音節前面時開始打注音，打完的新音節會取代那個打錯的音節。
    fn replacing(&self) -> bool {
        self.replace && !self.pending.is_empty()
    }

    fn type_symbol(&mut self, sym: char) {
        if self.pending.is_empty() {
            self.replace = matches!(self.slots.get(self.cursor), Some(Slot::Invalid(_)));
        }
        if self.pending.insert(sym) {
            let r = self.pending.reading();
            self.pending = Syllable::default();
            if std::mem::take(&mut self.replace) {
                self.remove_slot(self.cursor);
            }
            let slot = if self.model.is_syllable(&r) {
                Slot::Reading(r)
            } else {
                self.status = Some(format!("「{r}」不是有效的注音，已保留；按 Backspace 可以拆開修改"));
                Slot::Invalid(r)
            };
            self.insert_slot(slot);
        }
    }

    fn freeze(fixed: &mut Vec<Fixed>, s: &Segment) {
        if !fixed.iter().any(|f| f.overlaps(s.start, s.end())) {
            fixed.push(Fixed { start: s.start, len: s.len, word: s.word.clone(), user: s.user });
        }
    }

    fn insert_slot(&mut self, slot: Slot) {
        let p = self.cursor;
        let literal = matches!(slot, Slot::Literal(_));
        self.slots.insert(p, slot);
        self.auto_changed.insert(p, false);
        self.fixed.retain(|f| !(f.start < p && p < f.end()));
        for f in &mut self.fixed {
            if f.start >= p {
                f.start += 1;
            }
        }
        let old = shift_segments(&self.path, p, true);
        self.cursor += 1;
        if literal {
            // 標點之前的內容全部固定
            for s in old.iter().filter(|s| s.end() <= p) {
                Self::freeze(&mut self.fixed, s);
            }
        }
        self.recompute(p, old);
    }

    fn remove_slot(&mut self, p: usize) {
        self.slots.remove(p);
        self.auto_changed.remove(p);
        self.fixed.retain(|f| !(f.start <= p && p < f.end()));
        for f in &mut self.fixed {
            if f.start > p {
                f.start -= 1;
            }
        }
        let old = shift_segments(&self.path, p, false);
        if self.cursor > p {
            self.cursor -= 1;
        }
        self.recompute(p, old);
    }

    fn backspace(&mut self) {
        if !self.pending.is_empty() {
            self.pending.pop();
            if self.pending.is_empty() {
                self.replace = false;
            }
            return;
        }
        if self.cursor == 0 {
            return;
        }
        let p = self.cursor - 1;
        let reopen = match &self.slots[p] {
            Slot::Invalid(r) => Some(Syllable::parse(r)),
            _ => None,
        };
        self.remove_slot(p);
        if let Some(mut s) = reopen {
            // 打錯的音節拆回注音，只刪最後一個符號
            s.pop();
            self.pending = s;
        }
    }

    fn decode_with(&self, fixed: &[Fixed]) -> Path {
        decoder::decode(&self.slots, fixed, &self.model)
            .or_else(|| {
                let u: Vec<Fixed> = fixed.iter().filter(|f| f.user).cloned().collect();
                decoder::decode(&self.slots, &u, &self.model)
            })
            .or_else(|| decoder::decode(&self.slots, &[], &self.model))
            .unwrap_or(Path { segs: vec![], score: 0.0 })
    }

    /// 在位置 p 有變動後重新解碼，套用修正窗口與信心門檻。
    fn recompute(&mut self, p: usize, old: Vec<Segment>) {
        let boundary = p.saturating_sub(self.window);
        for s in old.iter().filter(|s| s.end() <= boundary) {
            Self::freeze(&mut self.fixed, s);
        }
        let n = self.slots.len();
        let best = self.decode_with(&self.fixed);
        let old_prefix: Vec<Segment> = old.iter().filter(|s| s.end() <= p).cloned().collect();
        let old_text = decoder::per_slot_text(&old_prefix, n);
        let new_text = decoder::per_slot_text(&best.segs, n);
        // 跟剛打的音節連成同一個詞的字（例如 書入 + ㄈㄚˇ → 輸入法）屬於正常組詞，
        // 不算「改前面的字」；只有其他位置被改才需要過門檻、並標示出來。
        let anchor_lo = p.saturating_sub(1);
        let local = |i: usize| {
            best.segs.iter().any(|s| s.start <= i && i < s.end() && s.start <= p && anchor_lo < s.end())
        };
        let changed: Vec<usize> = (0..p.min(n))
            .filter(|&i| !old_text[i].is_empty() && old_text[i] != new_text[i] && !local(i))
            .collect();
        if changed.is_empty() {
            self.path = best.segs;
            return;
        }
        // 對照組：凍結沒被組詞牽動的舊字，其餘照常解碼
        let mut keep_fixed = self.fixed.clone();
        for s in old_prefix.iter().filter(|s| !(s.start..s.end()).any(local)) {
            Self::freeze(&mut keep_fixed, s);
        }
        if let Some(keep) = decoder::decode(&self.slots, &keep_fixed, &self.model) {
            if best.score - keep.score < self.margin {
                self.path = keep.segs;
                return;
            }
        }
        for &i in &changed {
            self.auto_changed[i] = true;
        }
        self.path = best.segs;
    }

    fn open_candidates(&mut self) {
        let n = self.slots.len();
        if n == 0 {
            return;
        }
        let p = if self.cursor >= n { n - 1 } else { self.cursor };
        if let Slot::Literal(s) = &self.slots[p] {
            // 符號：列出同一組的變體
            let Some(group) = symbol_variants(s) else {
                self.status = Some("這個符號沒有其他寫法".into());
                return;
            };
            let selected = group.iter().position(|g| g == s).unwrap_or(0);
            let list = group.iter().map(|g| Candidate { start: p, len: 1, word: g.to_string(), score: 0.0 }).collect();
            self.cands = Some(CandState { list, selected, anchor: p, expanded: false });
            return;
        }
        let list = decoder::candidates_at(&self.slots, p, &self.model);
        if list.is_empty() {
            self.status = Some("這個位置沒有候選字".into());
            return;
        }
        let selected = self
            .path
            .iter()
            .find(|s| s.start <= p && p < s.end())
            .and_then(|c| list.iter().position(|x| x.start == c.start && x.len == c.len && x.word == c.word))
            .unwrap_or(0);
        // 候選窗對齊這個位置所屬詞的開頭（例如選「今天」時對齊「今」），換高亮時不會跳來跳去
        let anchor = self.path.iter().find(|s| s.start <= p && p < s.end()).map_or(p, |s| s.start);
        self.cands = Some(CandState { list, selected, anchor, expanded: false });
    }

    fn candidate_key(&mut self, key: Key) -> KeyResult {
        let ps = self.page_size;
        let st = self.cands.as_mut().unwrap();
        let len = st.list.len();
        let pages = len.div_ceil(ps);
        let page = st.selected / ps;
        let mut chosen = None;
        // 直式候選窗，每頁一欄。收合時：↑↓ 一個一個移（到頭自動換頁），PageUp/PageDown/空白鍵 換頁，→ 展開。
        // 展開時並排 EXPAND_PAGES 頁：↑↓ 在欄內移，←→ 換欄（最左欄按 ← 收合），PageUp/PageDown 一次跳一整排。
        let step = if st.expanded { EXPAND_PAGES } else { 1 };
        let block = page / EXPAND_PAGES * EXPAND_PAGES;
        match key {
            Key::Up => st.selected = (st.selected + len - 1) % len,
            Key::Down => st.selected = (st.selected + 1) % len,
            Key::Right if !st.expanded => st.expanded = pages > 1,
            Key::Right => {
                if st.selected + ps < len {
                    st.selected += ps;
                } else if page + 1 < pages {
                    // 下一欄比較短，沒有同一列就停在最後一個
                    st.selected = len - 1;
                }
            }
            Key::Left if st.expanded => {
                if page == block {
                    st.expanded = false;
                } else {
                    st.selected -= ps;
                }
            }
            Key::PageDown | Key::Space | Key::Tab => {
                let np = if page / step * step + step < pages { page / step * step + step } else { 0 };
                st.selected = np * ps;
            }
            Key::PageUp => {
                let cur = page / step * step;
                let np = if cur >= step { cur - step } else { (pages - 1) / step * step };
                st.selected = np * ps;
            }
            Key::Char(d @ '1'..='9') => {
                let idx = page * ps + (d as usize - '1' as usize);
                if idx < len && (d as usize - '1' as usize) < ps {
                    chosen = Some(st.list[idx].clone());
                }
            }
            Key::Enter => chosen = Some(st.list[st.selected].clone()),
            Key::Esc | Key::Backspace if st.expanded => st.expanded = false,
            Key::Esc | Key::Backspace => self.cands = None,
            _ => {}
        }
        if let Some(c) = chosen {
            self.pick(c);
        }
        KeyResult::handled()
    }

    fn pick(&mut self, c: Candidate) {
        self.cands = None;
        let (s, e) = (c.start, c.start + c.len);
        if let Slot::Literal(_) = self.slots[s] {
            // 換符號：直接改這一格（符號不參與學習）
            self.slots[s] = Slot::Literal(c.word);
            self.fixed.retain(|f| f.start != s);
            self.path = self.decode_with(&self.fixed).segs;
            self.cursor = e.min(self.slots.len());
            return;
        }
        // 選字時，選字位置之前的字維持原樣
        let prefix: Vec<Segment> = self.path.iter().filter(|x| x.end() <= s).cloned().collect();
        self.fixed.retain(|f| !f.overlaps(s, e));
        self.fixed.push(Fixed { start: s, len: c.len, word: c.word, user: true });
        for x in &prefix {
            Self::freeze(&mut self.fixed, x);
        }
        self.path = self.decode_with(&self.fixed).segs;
        for i in s..e {
            self.auto_changed[i] = false;
        }
        // 跟微軟注音一樣：選完游標移到這個詞後面，再按 ↓ 就是選下一個字
        self.cursor = e.min(self.slots.len());
    }

    fn path_text(&self) -> String {
        self.path.iter().map(|s| s.word.as_str()).collect()
    }

    fn commit(&mut self) -> KeyResult {
        if self.slots.iter().any(|s| matches!(s, Slot::Invalid(_))) {
            self.status = Some("還有打錯的注音（紅色），請修正或刪除後再送出".into());
            return KeyResult::handled();
        }
        let text = self.path_text();
        self.learn();
        self.clear();
        KeyResult::commit(text)
    }

    fn force_commit(&mut self) -> String {
        let mut t = self.path_text();
        t.push_str(&self.pending.reading());
        self.learn();
        self.clear();
        t
    }

    /// 把組字區內容全部送出（例如切換視窗時），打錯的注音照原樣輸出。
    pub fn flush(&mut self) -> String {
        if self.is_composing() {
            self.force_commit()
        } else {
            String::new()
        }
    }

    /// 清空組字區，不送出、不學習。
    pub fn clear(&mut self) {
        self.slots.clear();
        self.cursor = 0;
        self.pending = Syllable::default();
        self.fixed.clear();
        self.path.clear();
        self.auto_changed.clear();
        self.cands = None;
        self.replace = false;
    }

    /// 送出時學習：手動選的詞 +1，系統選而你接受的詞 +0.2；
    /// 連續手動選的單字（2~4 字）會記成新詞。
    fn learn(&mut self) {
        let segs = self.path.clone();
        let user = &mut self.model.user;
        let mut prev: Option<(String, bool)> = None;
        let mut run: Vec<(String, String)> = Vec::new();
        for s in &segs {
            match decoder::reading_key(&self.slots[s.start..s.end()]) {
                Some(k) => {
                    user.learn_word(&k, &s.word, if s.user { 1.0 } else { 0.2 });
                    if let Some((pw, pu)) = &prev {
                        user.learn_bigram(pw, &s.word, if *pu || s.user { 1.0 } else { 0.2 });
                    }
                    prev = Some((s.word.clone(), s.user));
                    if s.user && s.len == 1 {
                        run.push((k, s.word.clone()));
                    } else {
                        flush_run(user, &mut run);
                    }
                }
                None => {
                    prev = None;
                    flush_run(user, &mut run);
                }
            }
        }
        flush_run(user, &mut run);
    }

    pub fn preedit(&self) -> Preedit {
        let n = self.slots.len();
        let texts = decoder::per_slot_text(&self.path, n);
        let mut user = vec![false; n];
        for s in &self.path {
            if s.user {
                for u in user.iter_mut().take(s.end().min(n)).skip(s.start) {
                    *u = true;
                }
            }
        }
        let mut spans = Vec::new();
        let mut cursor = 0;
        let mut pos = 0;
        // 候選窗開著時，游標放在正在選的字前面（應用程式會把候選窗畫在游標位置）
        let cursor_at = self.cands.as_ref().map_or(self.cursor, |c| c.anchor);
        for i in 0..=n {
            if i == cursor_at {
                if !self.pending.is_empty() {
                    let t = self.pending.reading();
                    pos += t.chars().count();
                    spans.push(Span { text: t, kind: SpanKind::Pending });
                }
                cursor = pos;
            }
            if i == n {
                break;
            }
            if i == cursor_at && self.replacing() {
                // 正在重打的音節取代這個打錯的音節，先不顯示它
                continue;
            }
            let kind = match &self.slots[i] {
                Slot::Invalid(_) => SpanKind::Invalid,
                Slot::Literal(_) => SpanKind::Literal,
                _ if self.auto_changed[i] => SpanKind::AutoChanged,
                _ if user[i] => SpanKind::UserPicked,
                _ => SpanKind::Normal,
            };
            let text = if texts[i].is_empty() { self.slots[i].text().to_string() } else { texts[i].clone() };
            pos += text.chars().count();
            spans.push(Span { text, kind });
        }
        Preedit { spans, cursor }
    }

    pub fn candidates(&self) -> Option<CandidateView> {
        let st = self.cands.as_ref()?;
        let ps = self.page_size;
        let page = st.selected / ps;
        let pages = st.list.len().div_ceil(ps);
        let page_words = |p: usize| st.list.iter().skip(p * ps).take(ps).map(|c| c.word.clone()).collect::<Vec<_>>();
        let block = page / EXPAND_PAGES * EXPAND_PAGES;
        let columns = if st.expanded { (block..pages.min(block + EXPAND_PAGES)).map(page_words).collect() } else { vec![] };
        Some(CandidateView {
            items: page_words(page),
            selected_in_page: st.selected % ps,
            page,
            pages,
            expanded: st.expanded,
            columns,
            column: page - block,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::user::UserModel;

    fn fresh() -> Composer {
        Composer::new(Model::sample(UserModel::new()))
    }

    fn typ(c: &mut Composer, s: &str) -> String {
        let mut out = String::new();
        for ch in s.chars() {
            let k = if ch == ' ' { Key::Space } else { Key::Char(ch) };
            if let Some(t) = c.process_key(k).commit {
                out += &t;
            }
        }
        out
    }

    fn pick_word(c: &mut Composer, word: &str) {
        c.process_key(Key::Down);
        for _ in 0..50 {
            let v = c.candidates().expect("候選窗應該開著");
            if let Some(i) = v.items.iter().position(|w| w == word) {
                c.process_key(Key::Char((b'1' + i as u8) as char));
                return;
            }
            c.process_key(Key::PageDown);
        }
        panic!("找不到候選字 {word}");
    }

    #[test]
    fn sentence_decoding() {
        let mut c = fresh();
        typ(&mut c, "ji3vu;3fm4");
        assert_eq!(c.preedit().text(), "我想去");
        assert_eq!(c.process_key(Key::Enter).commit.as_deref(), Some("我想去"));
    }

    #[test]
    fn extending_into_word_is_allowed() {
        let mut c = fresh();
        typ(&mut c, "rup wu0 ");
        assert_eq!(c.preedit().text(), "今天");
    }

    #[test]
    fn invalid_syllable_is_kept_and_editable() {
        let mut c = fresh();
        typ(&mut c, "1m4"); // ㄅㄩˋ 不存在
        let p = c.preedit();
        assert_eq!(p.text(), "ㄅㄩˋ");
        assert_eq!(p.spans[0].kind, SpanKind::Invalid);
        // 有錯字時 Enter 不送出
        assert_eq!(c.process_key(Key::Enter).commit, None);
        // Backspace 拆開、只刪聲調
        c.process_key(Key::Backspace);
        assert_eq!(c.preedit().text(), "ㄅㄩ");
        assert_eq!(c.preedit().spans[0].kind, SpanKind::Pending);
        c.process_key(Key::Backspace);
        typ(&mut c, "j4");
        assert_eq!(c.preedit().text(), "不");
    }

    #[test]
    fn learns_after_one_pick() {
        let mut c = fresh();
        typ(&mut c, "g4");
        assert_eq!(c.preedit().text(), "是");
        pick_word(&mut c, "事");
        assert_eq!(c.process_key(Key::Enter).commit.as_deref(), Some("事"));
        typ(&mut c, "g4");
        assert_eq!(c.preedit().text(), "事");
    }

    #[test]
    fn user_pick_never_overridden() {
        let mut c = fresh();
        typ(&mut c, "ji3");
        pick_word(&mut c, "我");
        typ(&mut c, "g4");
        pick_word(&mut c, "市");
        typ(&mut c, "ji3vu;3fm4");
        assert!(c.preedit().text().starts_with("我市"));
    }

    #[test]
    fn chars_outside_window_are_frozen() {
        let mut c = fresh();
        c.window = 2;
        typ(&mut c, "g4"); // 是
        typ(&mut c, "ji3"); // 我
        typ(&mut c, "vu;3fm4hk7"); // 想去 + 無效音節 ㄘㄜ˙? 只是拉長句子
        let t = c.preedit().text();
        assert!(t.starts_with("是我"), "{t}");
    }

    #[test]
    fn candidate_window_follows_char_and_cursor_moves_after_pick() {
        let mut c = fresh();
        typ(&mut c, "g4ji3vu;3"); // 是我想
        c.process_key(Key::Home);
        c.process_key(Key::Down);
        // 候選窗開著時游標在正在選的字（第一個字）前面
        assert_eq!(c.preedit().cursor, 0);
        pick_word(&mut c, "事");
        assert_eq!(c.preedit().text(), "事我想");
        // 選完游標移到「事」後面，再按 ↓ 就是選「我」
        assert_eq!(c.preedit().cursor, 1);
        c.process_key(Key::Down);
        assert_eq!(c.preedit().cursor, 1);
        assert!(c.candidates().unwrap().items.contains(&"我".to_string()));
    }

    #[test]
    fn expand_candidates_into_columns() {
        let mut c = fresh();
        c.page_size = 2; // ㄕˋ 有 7 個候選字 → 4 頁，方便測試
        typ(&mut c, "g4");
        c.process_key(Key::Down);
        let v = c.candidates().unwrap();
        assert!(!v.expanded && v.items.len() == 2 && v.pages == 4);
        let all: Vec<String> = decoder::candidates_at(&c.slots, 0, &c.model).into_iter().map(|x| x.word).collect();
        let first = v.selected_in_page;

        // ↓ 在收合時一個一個移、到頁尾自動換頁
        c.process_key(Key::Up);
        c.process_key(Key::Down);
        assert_eq!(c.candidates().unwrap().selected_in_page, first);

        // → 展開成 4 欄（每欄一頁）
        c.process_key(Key::Right);
        let v = c.candidates().unwrap();
        assert!(v.expanded);
        assert_eq!(v.columns.len(), 4);
        assert_eq!(v.columns.concat(), all);
        assert_eq!(v.column, 0);

        // 再 → 換到第 2 欄同一列，按 1 選這一欄的第 1 個
        c.process_key(Key::Right);
        assert_eq!(c.candidates().unwrap().column, 1);
        c.process_key(Key::Left);
        // 最左欄按 ← 收合
        c.process_key(Key::Left);
        assert!(!c.candidates().unwrap().expanded);
        c.process_key(Key::Right);
        c.process_key(Key::Right);
        c.process_key(Key::Char('1'));
        assert!(c.candidates().is_none());
        assert_eq!(c.preedit().text(), all[2]);
    }

    #[test]
    fn esc_collapses_then_closes() {
        let mut c = fresh();
        c.page_size = 2;
        typ(&mut c, "g4");
        c.process_key(Key::Down);
        c.process_key(Key::Right);
        c.process_key(Key::Esc);
        assert!(!c.candidates().unwrap().expanded);
        c.process_key(Key::Esc);
        assert!(c.candidates().is_none());
        assert_eq!(c.preedit().text(), "是");
    }

    #[test]
    fn ctrl_symbols() {
        let mut c = fresh();
        // 符號先放進組字區，Enter 才送出
        assert_eq!(c.process_key(Key::Ctrl(',')).commit, None);
        assert_eq!(c.preedit().text(), "，");
        assert_eq!(c.process_key(Key::Enter).commit.as_deref(), Some("，"));
        // 不認得的 Ctrl 組合交給應用程式
        assert!(!c.process_key(Key::Ctrl('c')).handled);
        typ(&mut c, "ji3");
        c.process_key(Key::Ctrl('.'));
        assert_eq!(c.preedit().text(), "我。");
        assert_eq!(c.process_key(Key::Enter).commit.as_deref(), Some("我。"));
    }

    #[test]
    fn symbol_variants_can_be_chosen() {
        let mut c = fresh();
        typ(&mut c, "ji3");
        c.process_key(Key::Char('<'));
        assert_eq!(c.preedit().text(), "我，");
        c.process_key(Key::Down);
        let v = c.candidates().unwrap();
        assert_eq!(v.items[0], "，");
        assert!(v.items.contains(&"、".to_string()));
        c.process_key(Key::Char('2'));
        assert_eq!(c.preedit().text(), "我、");
        assert_eq!(c.process_key(Key::Enter).commit.as_deref(), Some("我、"));
    }

    #[test]
    fn retyping_before_typo_replaces_it() {
        let mut c = fresh();
        typ(&mut c, "ji31m4");
        assert_eq!(c.preedit().text(), "我ㄅㄩˋ");
        // 游標移到打錯的音節前面，重打一次就取代它
        c.process_key(Key::Left);
        typ(&mut c, "1j");
        assert_eq!(c.preedit().text(), "我ㄅㄨ");
        typ(&mut c, "4");
        assert_eq!(c.preedit().text(), "我不");
        // 打一半按 Esc：打錯的音節還在
        let mut c = fresh();
        typ(&mut c, "1m4");
        c.process_key(Key::Home);
        typ(&mut c, "1j");
        c.process_key(Key::Esc);
        assert_eq!(c.preedit().text(), "ㄅㄩˋ");
    }

    #[test]
    fn space_after_syllable_is_a_space() {
        let mut c = fresh();
        // 注音沒打完：空白是一聲
        typ(&mut c, "ji3");
        c.process_key(Key::Space);
        assert!(c.candidates().is_none());
        assert_eq!(c.preedit().text(), "我 ");
        typ(&mut c, "vu;3");
        assert_eq!(c.process_key(Key::Enter).commit.as_deref(), Some("我 想"));
        // 沒在組字：空白交給應用程式
        assert!(!c.process_key(Key::Space).handled);
    }

    #[test]
    fn toggle_mode_keeps_preedit() {
        let mut c = fresh();
        typ(&mut c, "ji3");
        assert_eq!(c.process_key(Key::ToggleMode).commit, None);
        assert_eq!(c.mode(), Mode::English);
        typ(&mut c, "ok");
        assert_eq!(c.preedit().text(), "我ok");
        c.process_key(Key::ToggleMode);
        typ(&mut c, "vu;3");
        assert_eq!(c.process_key(Key::Enter).commit.as_deref(), Some("我ok想"));
        // 英文模式、沒在組字：按鍵交給應用程式
        c.process_key(Key::ToggleMode);
        assert!(!c.process_key(Key::Char('a')).handled);
    }
}
