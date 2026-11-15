//! 順注（Shunzhu）注音輸入法引擎核心（與平台無關，之後由 fcitx5-shunzhu 包裝）。

pub mod composer;
mod bindict;
pub mod decoder;
pub mod dict;
pub mod keymap;
pub mod model;
pub mod syllable;
pub mod user;

pub use composer::{CandidateView, Composer, Key, KeyResult, Mode, Preedit, Span, SpanKind};
pub use dict::Dict;
pub use model::{load_dict, Model, DEFAULT_UNIGRAM_ALPHA};
pub use user::UserModel;
