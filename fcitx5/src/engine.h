// 順注（Shunzhu）fcitx5 輸入法：把按鍵轉給 Rust 引擎，再把組字區、候選窗畫出來。
#pragma once

#include <chrono>
#include <memory>
#include <string>

#include <fcitx/addonfactory.h>
#include <fcitx/addonmanager.h>
#include <fcitx/candidatelist.h>
#include <fcitx/inputmethodengine.h>
#include <fcitx/instance.h>

#include "shunzhu.h"

namespace shunzhu {

class Engine final : public fcitx::InputMethodEngineV2 {
public:
    explicit Engine(fcitx::Instance *instance);
    ~Engine() override;

    void keyEvent(const fcitx::InputMethodEntry &entry, fcitx::KeyEvent &event) override;
    void activate(const fcitx::InputMethodEntry &entry, fcitx::InputContextEvent &event) override;
    void deactivate(const fcitx::InputMethodEntry &entry, fcitx::InputContextEvent &event) override;
    void reset(const fcitx::InputMethodEntry &entry, fcitx::InputContextEvent &event) override;
    std::string subMode(const fcitx::InputMethodEntry &entry, fcitx::InputContext &ic) override;
    std::string subModeLabelImpl(const fcitx::InputMethodEntry &entry, fcitx::InputContext &ic) override;

    // 滑鼠點候選字
    void selectCandidate(fcitx::InputContext *ic, size_t index);

private:
    bool ensureEngine();
    void commitAndUpdate(fcitx::InputContext *ic);
    void updateUI(fcitx::InputContext *ic);
    void flushTo(fcitx::InputContext *ic);
    void saveUser(bool force);
    void appendExpandedRows(fcitx::CommonCandidateList &list);
    void onShift(fcitx::KeyEvent &event);

    fcitx::Instance *instance_;
    ShunzhuEngine *engine_ = nullptr;
    bool loadFailed_ = false;
    // 只有「單獨按放 Shift」才切換中英
    bool shiftAlone_ = false;
    std::chrono::steady_clock::time_point shiftPressed_;
    std::unique_ptr<fcitx::HandlerTableEntry<fcitx::EventHandler>> shiftWatcher_;
    std::chrono::steady_clock::time_point lastSave_;
};

class EngineFactory : public fcitx::AddonFactory {
public:
    fcitx::AddonInstance *create(fcitx::AddonManager *manager) override {
        return new Engine(manager->instance());
    }
};

} // namespace shunzhu
