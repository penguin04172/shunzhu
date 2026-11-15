//! 單一注音音節（聲母、介音、韻母、聲調）。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cat {
    Initial,
    Medial,
    Final,
    Tone,
}

/// 一聲在內部用 'ˉ' 表示，輸出讀音時省略。
pub const TONE1: char = 'ˉ';

pub fn category(c: char) -> Option<Cat> {
    match c {
        '\u{3105}'..='\u{3119}' => Some(Cat::Initial),
        '\u{311A}'..='\u{3126}' => Some(Cat::Final),
        '\u{3127}'..='\u{3129}' => Some(Cat::Medial),
        'ˊ' | 'ˇ' | 'ˋ' | '˙' | TONE1 => Some(Cat::Tone),
        _ => None,
    }
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Syllable {
    pub initial: Option<char>,
    pub medial: Option<char>,
    pub fin: Option<char>,
    pub tone: Option<char>,
}

impl Syllable {
    pub fn is_empty(&self) -> bool {
        !self.has_sound() && self.tone.is_none()
    }

    pub fn has_sound(&self) -> bool {
        self.initial.is_some() || self.medial.is_some() || self.fin.is_some()
    }

    /// 放入一個符號；同類符號會取代舊的（跟微軟注音一樣）。
    /// 回傳 true 代表打了聲調、音節完成。
    pub fn insert(&mut self, c: char) -> bool {
        match category(c) {
            Some(Cat::Initial) => self.initial = Some(c),
            Some(Cat::Medial) => self.medial = Some(c),
            Some(Cat::Final) => self.fin = Some(c),
            Some(Cat::Tone) => {
                if !self.has_sound() {
                    return false;
                }
                self.tone = Some(c);
                return true;
            }
            None => {}
        }
        false
    }

    /// 刪掉最後一個符號（聲調 → 韻母 → 介音 → 聲母）。
    pub fn pop(&mut self) -> bool {
        self.tone.take().is_some()
            || self.fin.take().is_some()
            || self.medial.take().is_some()
            || self.initial.take().is_some()
    }

    /// 正規化讀音，例如 "ㄓㄨㄥ"、"ㄉㄜ˙"。
    pub fn reading(&self) -> String {
        let mut s: String = [self.initial, self.medial, self.fin].iter().flatten().collect();
        match self.tone {
            None | Some(TONE1) => {}
            Some(t) => s.push(t),
        }
        s
    }

    /// 解析讀音字串（輕聲符號放前面或後面都可以）。
    pub fn parse(r: &str) -> Syllable {
        let mut s = Syllable::default();
        for c in r.chars() {
            match category(c) {
                Some(Cat::Tone) => s.tone = Some(c),
                Some(_) => {
                    s.insert(c);
                }
                None => {}
            }
        }
        if s.tone.is_none() && s.has_sound() {
            s.tone = Some(TONE1);
        }
        s
    }
}

/// 把 "˙ㄉㄜ-ㄕˋ" 這類讀音正規化成 "ㄉㄜ˙-ㄕˋ"。
pub fn normalize_reading(r: &str) -> String {
    r.split(['-', ' '])
        .filter(|s| !s.is_empty())
        .map(|s| Syllable::parse(s).reading())
        .collect::<Vec<_>>()
        .join("-")
}

pub fn is_bopomofo_char(c: char) -> bool {
    ('\u{3105}'..='\u{3129}').contains(&c)
}
