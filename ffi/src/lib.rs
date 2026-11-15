//! 順注引擎的 C 介面（給 fcitx5 addon 用），對應 `include/shunzhu.h`。
//!
//! 每次改變狀態的呼叫後會更新一份「畫面快照」，C 端讀到的字串都指向快照裡的 CString，
//! 下一次改變狀態的呼叫之前都有效。所有入口都用 catch_unwind 擋住 panic，不讓它跨過 FFI。

use shunzhu_engine::{load_dict, Composer, Key, Mode, Model, SpanKind, UserModel};
use std::ffi::{c_char, c_int, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;

#[derive(Default)]
struct Snapshot {
    spans: Vec<(CString, c_int)>,
    cursor: usize,
    cands: Vec<CString>,
    selected: usize,
    page: usize,
    pages: usize,
    expanded: bool,
    columns: Vec<Vec<CString>>,
    column: usize,
    status: Option<CString>,
}

pub struct ShunzhuEngine {
    composer: Composer,
    user_path: Option<String>,
    commit: String,
    commit_c: Option<CString>,
    snap: Snapshot,
}

fn cstring(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

unsafe fn opt_path(p: *const c_char) -> Option<String> {
    if p.is_null() {
        None
    } else {
        Some(CStr::from_ptr(p).to_string_lossy().into_owned())
    }
}

impl ShunzhuEngine {
    fn refresh(&mut self) {
        let p = self.composer.preedit();
        let mut bytes = 0;
        let mut chars = 0;
        let mut cursor = None;
        let mut spans = Vec::with_capacity(p.spans.len());
        for s in &p.spans {
            for ch in s.text.chars() {
                if chars == p.cursor {
                    cursor = Some(bytes);
                }
                bytes += ch.len_utf8();
                chars += 1;
            }
            let kind = match s.kind {
                SpanKind::Normal => 0,
                SpanKind::UserPicked => 1,
                SpanKind::AutoChanged => 2,
                SpanKind::Invalid => 3,
                SpanKind::Literal => 4,
                SpanKind::Pending => 5,
            };
            spans.push((cstring(&s.text), kind));
        }
        self.snap.spans = spans;
        self.snap.cursor = cursor.unwrap_or(bytes);
        match self.composer.candidates() {
            Some(v) => {
                self.snap.cands = v.items.iter().map(|w| cstring(w)).collect();
                self.snap.selected = v.selected_in_page;
                self.snap.page = v.page;
                self.snap.pages = v.pages;
                self.snap.expanded = v.expanded;
                self.snap.columns = v.columns.iter().map(|col| col.iter().map(|w| cstring(w)).collect()).collect();
                self.snap.column = v.column;
            }
            None => {
                self.snap.cands.clear();
                self.snap.selected = 0;
                self.snap.page = 0;
                self.snap.pages = 0;
                self.snap.expanded = false;
                self.snap.columns.clear();
                self.snap.column = 0;
            }
        }
        self.snap.status = self.composer.status.as_deref().map(cstring);
    }

    fn key(&mut self, k: Key) -> bool {
        let r = self.composer.process_key(k);
        if let Some(t) = r.commit {
            self.commit.push_str(&t);
        }
        self.refresh();
        r.handled
    }
}

fn to_key(kind: c_int, cp: u32) -> Option<Key> {
    let ch = || char::from_u32(cp);
    Some(match kind {
        0 => Key::Char(ch()?),
        1 => Key::Ctrl(ch()?),
        2 => Key::Space,
        3 => Key::Enter,
        4 => Key::Esc,
        5 => Key::Backspace,
        6 => Key::Delete,
        7 => Key::Left,
        8 => Key::Right,
        9 => Key::Up,
        10 => Key::Down,
        11 => Key::Home,
        12 => Key::End,
        13 => Key::PageUp,
        14 => Key::PageDown,
        15 => Key::Tab,
        16 => Key::ToggleMode,
        _ => return None,
    })
}

fn guard<T>(default: T, f: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(default)
}

/// # Safety
/// 路徑必須是 NUL 結尾的字串或 NULL（dict 不可為 NULL）。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_new(
    dict: *const c_char,
    bigram: *const c_char,
    unigram: *const c_char,
    user: *const c_char,
) -> *mut ShunzhuEngine {
    guard(ptr::null_mut(), || {
        let Some(dict) = opt_path(dict) else { return ptr::null_mut() };
        // 二進位詞庫（shunzhu.dict）會忽略 bigram、unigram；文字詞庫則一起載入
        let (bigram, unigram) = (opt_path(bigram), opt_path(unigram));
        let Ok(d) = load_dict(&dict, bigram.as_deref(), unigram.as_deref()) else { return ptr::null_mut() };
        let user_path = opt_path(user);
        let um = user_path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|t| UserModel::parse(&t))
            .unwrap_or_default();
        let mut e = ShunzhuEngine {
            composer: Composer::new(Model::new(d, um)),
            user_path,
            commit: String::new(),
            commit_c: None,
            snap: Snapshot::default(),
        };
        e.refresh();
        Box::into_raw(Box::new(e))
    })
}

/// # Safety
/// `e` 必須是 shunzhu_engine_new 回傳的指標或 NULL，且只能釋放一次。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_free(e: *mut ShunzhuEngine) {
    if !e.is_null() {
        guard((), || drop(Box::from_raw(e)));
    }
}

macro_rules! engine_mut {
    ($e:expr) => {
        match $e.as_mut() {
            Some(e) => e,
            None => return,
        }
    };
    ($e:expr, $default:expr) => {
        match $e.as_mut() {
            Some(e) => e,
            None => return $default,
        }
    };
}

macro_rules! engine_ref {
    ($e:expr, $default:expr) => {
        match $e.as_ref() {
            Some(e) => e,
            None => return $default,
        }
    };
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_process_key(e: *mut ShunzhuEngine, kind: c_int, codepoint: u32) -> c_int {
    let e = engine_mut!(e, 0);
    guard(0, || match to_key(kind, codepoint) {
        Some(k) => e.key(k) as c_int,
        None => 0,
    })
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_select_candidate(e: *mut ShunzhuEngine, index: usize) {
    let e = engine_mut!(e);
    guard((), || {
        if index < e.snap.cands.len() && index < 9 {
            e.key(Key::Char((b'1' + index as u8) as char));
        }
    })
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_flush(e: *mut ShunzhuEngine) {
    let e = engine_mut!(e);
    guard((), || {
        let t = e.composer.flush();
        e.commit.push_str(&t);
        e.refresh();
    })
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_reset(e: *mut ShunzhuEngine) {
    let e = engine_mut!(e);
    guard((), || {
        e.composer.clear();
        e.refresh();
    })
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_take_commit(e: *mut ShunzhuEngine) -> *const c_char {
    let e = engine_mut!(e, ptr::null());
    if e.commit.is_empty() {
        return ptr::null();
    }
    let s = cstring(&std::mem::take(&mut e.commit));
    e.commit_c = Some(s);
    e.commit_c.as_ref().map(|s| s.as_ptr()).unwrap_or(ptr::null())
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_is_composing(e: *const ShunzhuEngine) -> c_int {
    engine_ref!(e, 0).composer.is_composing() as c_int
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_mode(e: *const ShunzhuEngine) -> c_int {
    match engine_ref!(e, 0).composer.mode() {
        Mode::Chinese => 0,
        Mode::English => 1,
    }
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_preedit_count(e: *const ShunzhuEngine) -> usize {
    engine_ref!(e, 0).snap.spans.len()
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_preedit_text(e: *const ShunzhuEngine, i: usize) -> *const c_char {
    engine_ref!(e, ptr::null()).snap.spans.get(i).map(|s| s.0.as_ptr()).unwrap_or(ptr::null())
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_preedit_kind(e: *const ShunzhuEngine, i: usize) -> c_int {
    engine_ref!(e, 0).snap.spans.get(i).map(|s| s.1).unwrap_or(0)
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_preedit_cursor(e: *const ShunzhuEngine) -> usize {
    engine_ref!(e, 0).snap.cursor
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_cand_count(e: *const ShunzhuEngine) -> usize {
    engine_ref!(e, 0).snap.cands.len()
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_cand_text(e: *const ShunzhuEngine, i: usize) -> *const c_char {
    engine_ref!(e, ptr::null()).snap.cands.get(i).map(|s| s.as_ptr()).unwrap_or(ptr::null())
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_cand_selected(e: *const ShunzhuEngine) -> usize {
    engine_ref!(e, 0).snap.selected
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_cand_page(e: *const ShunzhuEngine) -> usize {
    engine_ref!(e, 0).snap.page
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_cand_pages(e: *const ShunzhuEngine) -> usize {
    engine_ref!(e, 0).snap.pages
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_cand_expanded(e: *const ShunzhuEngine) -> c_int {
    engine_ref!(e, 0).snap.expanded as c_int
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_cand_columns(e: *const ShunzhuEngine) -> usize {
    engine_ref!(e, 0).snap.columns.len()
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_cand_column_len(e: *const ShunzhuEngine, col: usize) -> usize {
    engine_ref!(e, 0).snap.columns.get(col).map_or(0, |c| c.len())
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_cand_cell(e: *const ShunzhuEngine, col: usize, row: usize) -> *const c_char {
    engine_ref!(e, ptr::null())
        .snap
        .columns
        .get(col)
        .and_then(|c| c.get(row))
        .map_or(ptr::null(), |s| s.as_ptr())
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_cand_column(e: *const ShunzhuEngine) -> usize {
    engine_ref!(e, 0).snap.column
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_status(e: *const ShunzhuEngine) -> *const c_char {
    engine_ref!(e, ptr::null()).snap.status.as_ref().map(|s| s.as_ptr()).unwrap_or(ptr::null())
}

/// # Safety
/// `e` 必須是有效的引擎指標。
#[no_mangle]
pub unsafe extern "C" fn shunzhu_engine_save_user(e: *mut ShunzhuEngine) -> c_int {
    let e = engine_mut!(e, 0);
    guard(0, || {
        let Some(path) = &e.user_path else { return 0 };
        if let Some(dir) = std::path::Path::new(path).parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(path, e.composer.model.user.serialize()).is_ok() as c_int
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe fn s(p: *const c_char) -> String {
        if p.is_null() {
            String::new()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }

    unsafe fn typ(e: *mut ShunzhuEngine, keys: &str) {
        for ch in keys.chars() {
            if ch == ' ' {
                shunzhu_engine_process_key(e, 2, 0);
            } else {
                shunzhu_engine_process_key(e, 0, ch as u32);
            }
        }
    }

    unsafe fn preedit(e: *mut ShunzhuEngine) -> String {
        (0..shunzhu_engine_preedit_count(e)).map(|i| s(shunzhu_engine_preedit_text(e, i))).collect()
    }

    fn engine() -> *mut ShunzhuEngine {
        let dict = concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/data/sample.tsv\0");
        let user = std::env::temp_dir().join(format!("shunzhu-ffi-test-{}.tsv", std::process::id()));
        let user = CString::new(user.to_string_lossy().as_bytes()).unwrap();
        let e = unsafe { shunzhu_engine_new(dict.as_ptr() as *const c_char, ptr::null(), ptr::null(), user.as_ptr()) };
        assert!(!e.is_null());
        e
    }

    #[test]
    fn typing_and_commit() {
        unsafe {
            let e = engine();
            typ(e, "ji3vu;3fm4");
            assert_eq!(preedit(e), "我想去");
            assert_eq!(shunzhu_engine_preedit_cursor(e), "我想去".len());
            assert_eq!(shunzhu_engine_process_key(e, 3, 0), 1);
            assert_eq!(s(shunzhu_engine_take_commit(e)), "我想去");
            assert!(shunzhu_engine_take_commit(e).is_null());
            assert_eq!(shunzhu_engine_is_composing(e), 0);
            assert_eq!(shunzhu_engine_save_user(e), 1);
            shunzhu_engine_free(e);
        }
    }

    #[test]
    fn candidates_and_mouse_select() {
        unsafe {
            let e = engine();
            typ(e, "g4");
            shunzhu_engine_process_key(e, 10, 0); // ↓
            assert!(shunzhu_engine_cand_count(e) > 1);
            let second = s(shunzhu_engine_cand_text(e, 1));
            shunzhu_engine_select_candidate(e, 1);
            assert_eq!(shunzhu_engine_cand_count(e), 0);
            assert_eq!(preedit(e), second);
            shunzhu_engine_free(e);
        }
    }

    #[test]
    fn passthrough_flush_and_bad_input() {
        unsafe {
            let e = engine();
            // 沒在組字時 Enter、Ctrl+C 交給應用程式
            assert_eq!(shunzhu_engine_process_key(e, 3, 0), 0);
            assert_eq!(shunzhu_engine_process_key(e, 1, 'c' as u32), 0);
            // 不合法的 codepoint / 種類不會當掉
            assert_eq!(shunzhu_engine_process_key(e, 0, 0xD800), 0);
            assert_eq!(shunzhu_engine_process_key(e, 99, 0), 0);
            typ(e, "ji3vu");
            shunzhu_engine_flush(e);
            assert_eq!(s(shunzhu_engine_take_commit(e)), "我ㄒㄧ");
            // NULL 指標安全
            assert_eq!(shunzhu_engine_process_key(ptr::null_mut(), 0, 'a' as u32), 0);
            shunzhu_engine_free(e);
        }
    }
}
