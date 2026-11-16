#include "engine.h"

#include <memory>
#include <string>
#include <vector>

#include <algorithm>

#include <fcitx-utils/key.h>
#include <fcitx-utils/utf8.h>
#include <fcitx-utils/log.h>
#if __has_include(<fcitx-utils/standardpaths.h>)
#include <fcitx-utils/standardpaths.h>
#define SHUNZHU_NEW_STANDARD_PATHS 1
#else
#include <fcitx-utils/standardpath.h>
#endif
#include <fcitx/candidatelist.h>
#include <fcitx/event.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputpanel.h>
#include <fcitx/text.h>
#include <fcitx/userinterface.h>

namespace shunzhu {

namespace {

FCITX_DEFINE_LOG_CATEGORY(shunzhu_log, "shunzhu");
#define SHUNZHU_INFO() FCITX_LOGC(shunzhu_log, Info)
#define SHUNZHU_ERROR() FCITX_LOGC(shunzhu_log, Error)

// 使用者學習檔最多隔多久存一次
constexpr auto kSaveInterval = std::chrono::seconds(30);
// 按住 Shift 超過這麼久才放開不算「單獨按放」，不切換中英
constexpr auto kShiftTapTimeout = std::chrono::milliseconds(800);

class Candidate : public fcitx::CandidateWord {
public:
    Candidate(Engine *engine, size_t index, fcitx::Text text)
        : fcitx::CandidateWord(std::move(text)), engine_(engine), index_(index) {}

    void select(fcitx::InputContext *ic) const override { engine_->selectCandidate(ic, index_); }

private:
    Engine *engine_;
    size_t index_;
};

bool isKeypad(fcitx::KeySym sym) { return sym >= FcitxKey_KP_Space && sym <= FcitxKey_KP_9; }

bool isAsciiLetter(uint32_t c) { return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z'); }

// fcitx5 5.1.13 起改用 StandardPaths；舊版用 StandardPath
std::string locateData(const std::string &name) {
#ifdef SHUNZHU_NEW_STANDARD_PATHS
    return fcitx::StandardPaths::global().locate(fcitx::StandardPathsType::PkgData, name).string();
#else
    return fcitx::StandardPath::global().locate(fcitx::StandardPath::Type::PkgData, name);
#endif
}

std::string userDataDir() {
#ifdef SHUNZHU_NEW_STANDARD_PATHS
    return fcitx::StandardPaths::global().userDirectory(fcitx::StandardPathsType::PkgData).string();
#else
    return fcitx::StandardPath::global().userDirectory(fcitx::StandardPath::Type::PkgData);
#endif
}

} // namespace

Engine::Engine(fcitx::Instance *instance)
    : instance_(instance), lastSave_(std::chrono::steady_clock::now()) {
    // fcitx5 預設的 Shift 熱鍵（暫時切到第一個輸入法）在輸入法之前處理，會把順注整個切走、
    // 組字區被迫送出。所以在更早的階段自己接手「單獨按放 Shift」，改成順注內部的中英切換。
    shiftWatcher_ = instance_->watchEvent(
        fcitx::EventType::InputContextKeyEvent, fcitx::EventWatcherPhase::PreInputMethod,
        [this](fcitx::Event &e) { onShift(static_cast<fcitx::KeyEvent &>(e)); });
}

void Engine::onShift(fcitx::KeyEvent &event) {
    auto *ic = event.inputContext();
    if (instance_->inputMethod(ic) != "shunzhu") {
        shiftAlone_ = false;
        return;
    }
    const auto key = event.key();
    const bool isShift = key.sym() == FcitxKey_Shift_L || key.sym() == FcitxKey_Shift_R;
    if (!isShift) {
        if (!event.isRelease()) {
            shiftAlone_ = false;
        }
        return;
    }
    if (!event.isRelease()) {
        const auto states = key.states();
        shiftAlone_ = !states.test(fcitx::KeyState::Ctrl) && !states.test(fcitx::KeyState::Alt) &&
                      !states.test(fcitx::KeyState::Super);
        shiftPressed_ = std::chrono::steady_clock::now();
    } else if (shiftAlone_ && std::chrono::steady_clock::now() - shiftPressed_ < kShiftTapTimeout &&
               ensureEngine()) {
        shiftAlone_ = false;
        shunzhu_engine_process_key(engine_, SHUNZHU_KEY_TOGGLE_MODE, 0);
        commitAndUpdate(ic);
        instance_->showInputMethodInformation(ic);
    }
    // 不交給 fcitx5 的熱鍵和輸入法，但照樣送到應用程式
    event.filter();
}

Engine::~Engine() {
    if (engine_) {
        shunzhu_engine_save_user(engine_);
        shunzhu_engine_free(engine_);
    }
}

bool Engine::ensureEngine() {
    if (engine_) {
        return true;
    }
    if (loadFailed_) {
        return false;
    }
    // 優先用二進位詞庫（已含 bigram 與語料詞頻）；沒有才退回文字檔
    auto dict = locateData("shunzhu/shunzhu.dict");
    std::string bigram;
    std::string unigram;
    if (dict.empty()) {
        dict = locateData("shunzhu/mcbopomofo.tsv");
        bigram = locateData("shunzhu/bigram.tsv");
        unigram = locateData("shunzhu/unigram.tsv");
    }
    if (dict.empty()) {
        SHUNZHU_ERROR() << "找不到詞庫 shunzhu/shunzhu.dict 或 shunzhu/mcbopomofo.tsv";
        loadFailed_ = true;
        return false;
    }
    const auto user = userDataDir() + "/shunzhu/user.tsv";
    const auto start = std::chrono::steady_clock::now();
    engine_ = shunzhu_engine_new(dict.c_str(), bigram.empty() ? nullptr : bigram.c_str(),
                                 unigram.empty() ? nullptr : unigram.c_str(), user.c_str());
    if (!engine_) {
        SHUNZHU_ERROR() << "載入詞庫失敗：" << dict;
        loadFailed_ = true;
        return false;
    }
    const auto ms = std::chrono::duration_cast<std::chrono::milliseconds>(
                        std::chrono::steady_clock::now() - start)
                        .count();
    SHUNZHU_INFO() << "詞庫載入完成（" << ms << " ms）：" << dict;
    return true;
}

void Engine::activate(const fcitx::InputMethodEntry &, fcitx::InputContextEvent &) {
    // 第一次切到順注時就先載入詞庫，避免打第一個字時卡住
    ensureEngine();
}

void Engine::keyEvent(const fcitx::InputMethodEntry &, fcitx::KeyEvent &event) {
    if (!ensureEngine()) {
        return;
    }
    auto *ic = event.inputContext();
    const auto key = event.key();
    const auto sym = key.sym();
    const auto states = key.states();
    // 單獨按放 Shift 的中英切換在 onShift 處理
    if (event.isRelease() || key.isModifier()) {
        return;
    }
    if (states.test(fcitx::KeyState::Alt) || states.test(fcitx::KeyState::Super)) {
        return;
    }

    const bool composing = shunzhu_engine_is_composing(engine_);
    int kind = -1;
    uint32_t cp = 0;
    if (states.test(fcitx::KeyState::Ctrl)) {
        // Ctrl+符號 → 全形符號；其他 Ctrl 組合引擎會交還給應用程式
        cp = fcitx::Key::keySymToUnicode(sym);
        if (cp < 0x20 || cp >= 0x7f) {
            return;
        }
        kind = SHUNZHU_KEY_CTRL;
    } else {
        switch (sym) {
        case FcitxKey_space: kind = SHUNZHU_KEY_SPACE; break;
        case FcitxKey_Return:
        case FcitxKey_KP_Enter: kind = SHUNZHU_KEY_ENTER; break;
        case FcitxKey_Escape: kind = SHUNZHU_KEY_ESC; break;
        case FcitxKey_BackSpace: kind = SHUNZHU_KEY_BACKSPACE; break;
        case FcitxKey_Delete: kind = SHUNZHU_KEY_DELETE; break;
        case FcitxKey_Left: kind = SHUNZHU_KEY_LEFT; break;
        case FcitxKey_Right: kind = SHUNZHU_KEY_RIGHT; break;
        case FcitxKey_Up: kind = SHUNZHU_KEY_UP; break;
        case FcitxKey_Down: kind = SHUNZHU_KEY_DOWN; break;
        case FcitxKey_Home: kind = SHUNZHU_KEY_HOME; break;
        case FcitxKey_End: kind = SHUNZHU_KEY_END; break;
        case FcitxKey_Page_Up: kind = SHUNZHU_KEY_PAGE_UP; break;
        case FcitxKey_Page_Down: kind = SHUNZHU_KEY_PAGE_DOWN; break;
        case FcitxKey_Tab: kind = SHUNZHU_KEY_TAB; break;
        default:
            if (isKeypad(sym)) {
                // 數字鍵盤直接打數字
                return;
            }
            cp = fcitx::Key::keySymToUnicode(sym);
            if (cp < 0x21 || cp >= 0x7f) {
                return;
            }
            if (states.test(fcitx::KeyState::CapsLock) && isAsciiLetter(cp)) {
                // 大寫鎖定：沒在組字就直接打英文；組字中放進組字區當英文字
                if (!composing) {
                    return;
                }
                if (cp >= 'a') {
                    cp -= 'a' - 'A';
                }
            }
            kind = SHUNZHU_KEY_CHAR;
        }
    }

    const bool handled = shunzhu_engine_process_key(engine_, kind, cp);
    commitAndUpdate(ic);
    if (handled) {
        event.filterAndAccept();
    }
}

void Engine::selectCandidate(fcitx::InputContext *ic, size_t index) {
    if (!engine_) {
        return;
    }
    shunzhu_engine_select_candidate(engine_, index);
    commitAndUpdate(ic);
}

void Engine::flushTo(fcitx::InputContext *ic) {
    if (!engine_) {
        return;
    }
    shunzhu_engine_flush(engine_);
    commitAndUpdate(ic);
    saveUser(true);
}

void Engine::deactivate(const fcitx::InputMethodEntry &, fcitx::InputContextEvent &event) {
    // 切換輸入法時，把組字區的內容送出
    flushTo(event.inputContext());
}

void Engine::reset(const fcitx::InputMethodEntry &, fcitx::InputContextEvent &event) {
    if (!engine_) {
        return;
    }
    if (event.type() == fcitx::EventType::InputContextFocusOut) {
        // 換視窗時把打到一半的內容送出，不要讓它消失
        flushTo(event.inputContext());
        return;
    }
    shunzhu_engine_reset(engine_);
    updateUI(event.inputContext());
}

std::string Engine::subMode(const fcitx::InputMethodEntry &, fcitx::InputContext &) {
    if (!engine_) {
        return "";
    }
    return shunzhu_engine_mode(engine_) == 0 ? "中文" : "英文";
}

std::string Engine::subModeLabelImpl(const fcitx::InputMethodEntry &, fcitx::InputContext &) {
    if (!engine_) {
        return "順";
    }
    return shunzhu_engine_mode(engine_) == 0 ? "中" : "英";
}

void Engine::commitAndUpdate(fcitx::InputContext *ic) {
    if (const char *text = shunzhu_engine_take_commit(engine_)) {
        ic->commitString(text);
        saveUser(false);
    }
    updateUI(ic);
}

void Engine::updateUI(fcitx::InputContext *ic) {
    auto &panel = ic->inputPanel();
    panel.reset();

    // 組字區
    fcitx::Text preedit;
    const size_t spans = shunzhu_engine_preedit_count(engine_);
    for (size_t i = 0; i < spans; ++i) {
        // DontCommit：失去焦點時由我們自己送出（flushTo），不讓 frontend 再送一次
        fcitx::TextFormatFlags fmt{fcitx::TextFormatFlag::Underline, fcitx::TextFormatFlag::DontCommit};
        switch (shunzhu_engine_preedit_kind(engine_, i)) {
        case SHUNZHU_SPAN_AUTO_CHANGED: fmt |= fcitx::TextFormatFlag::HighLight; break;
        case SHUNZHU_SPAN_INVALID: fmt |= fcitx::TextFormatFlag::Strike; break;
        case SHUNZHU_SPAN_USER_PICKED: fmt |= fcitx::TextFormatFlag::Bold; break;
        default: break;
        }
        preedit.append(shunzhu_engine_preedit_text(engine_, i), fmt);
    }
    if (spans > 0) {
        preedit.setCursor(static_cast<int>(shunzhu_engine_preedit_cursor(engine_)));
        if (ic->capabilityFlags().test(fcitx::CapabilityFlag::Preedit)) {
            panel.setClientPreedit(preedit);
        } else {
            panel.setPreedit(preedit);
        }
    }

    // 候選窗：直式、不顯示頁碼（引擎自己管換頁，這裡只畫目前這一頁）。按 → 展開成 4 欄。
    // 引擎在候選窗開著時把組字區游標放在正在選的字前面，應用程式會把候選窗畫在那個字旁邊。
    const size_t cands = shunzhu_engine_cand_count(engine_);
    if (cands > 0) {
        auto list = std::make_unique<fcitx::CommonCandidateList>();
        list->setLabels(std::vector<std::string>{"1", "2", "3", "4", "5", "6", "7", "8", "9"});
        list->setPageSize(9);
        list->setLayoutHint(fcitx::CandidateLayoutHint::Vertical);
        if (shunzhu_engine_cand_expanded(engine_)) {
            appendExpandedRows(*list);
        } else {
            for (size_t i = 0; i < cands; ++i) {
                list->append(std::make_unique<Candidate>(this, i, fcitx::Text(shunzhu_engine_cand_text(engine_, i))));
            }
        }
        list->setGlobalCursorIndex(static_cast<int>(shunzhu_engine_cand_selected(engine_)));
        panel.setCandidateList(std::move(list));
    }

    if (const char *status = shunzhu_engine_status(engine_)) {
        panel.setAuxUp(fcitx::Text(status));
    }

    ic->updatePreedit();
    ic->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
}

// 展開的多欄候選窗：fcitx5 的候選窗只能畫一串清單，所以每一列畫成一個候選項，
// 列裡把各欄的字用全形空白對齊，選中的那格用【】框起來並加亮。點某一列 = 選目前欄的那一列。
void Engine::appendExpandedRows(fcitx::CommonCandidateList &list) {
    const size_t cols = shunzhu_engine_cand_columns(engine_);
    const size_t selCol = shunzhu_engine_cand_column(engine_);
    const size_t selRow = shunzhu_engine_cand_selected(engine_);
    size_t rows = 0;
    std::vector<size_t> width(cols, 1);
    for (size_t c = 0; c < cols; ++c) {
        const size_t n = shunzhu_engine_cand_column_len(engine_, c);
        rows = std::max(rows, n);
        for (size_t r = 0; r < n; ++r) {
            width[c] = std::max(width[c], fcitx::utf8::length(std::string(shunzhu_engine_cand_cell(engine_, c, r))));
        }
    }
    const std::string fullSpace = "　";
    for (size_t r = 0; r < rows; ++r) {
        fcitx::Text text;
        for (size_t c = 0; c < cols; ++c) {
            const char *cell = shunzhu_engine_cand_cell(engine_, c, r);
            std::string word = cell ? cell : "";
            std::string pad;
            for (size_t i = fcitx::utf8::length(word); i < width[c]; ++i) {
                pad += fullSpace;
            }
            const bool selected = c == selCol && r == selRow;
            if (selected) {
                text.append("【" + word + "】" + pad, fcitx::TextFormatFlag::HighLight);
            } else {
                text.append(fullSpace + word + fullSpace + pad);
            }
        }
        list.append(std::make_unique<Candidate>(this, r, std::move(text)));
    }
}

void Engine::saveUser(bool force) {
    const auto now = std::chrono::steady_clock::now();
    if (!force && now - lastSave_ < kSaveInterval) {
        return;
    }
    lastSave_ = now;
    if (engine_ && !shunzhu_engine_save_user(engine_)) {
        SHUNZHU_ERROR() << "無法儲存使用者學習檔";
    }
}

} // namespace shunzhu

FCITX_ADDON_FACTORY(shunzhu::EngineFactory);
