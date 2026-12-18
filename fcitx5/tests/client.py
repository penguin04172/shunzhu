#!/usr/bin/env python3
"""模擬應用程式：透過 D-Bus 連到 fcitx5，用順注打字並檢查送出的文字。

由 session.sh 在隔離的 fcitx5 裡執行。全部通過回傳 0。
"""
import sys
import time

from gi.repository import Gio, GLib

FCITX = "org.fcitx.Fcitx5"
ICI = "org.fcitx.Fcitx.InputContext1"
ENTER, DOWN, SHIFT, BACKSPACE = 0xFF0D, 0xFF54, 0xFFE1, 0xFF08
CTRL = 1 << 2

bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
commits = []
preedit = [""]
# 組字區游標（UTF-8 位元組）
preedit_cursor = [0]


def on_signal(_conn, _sender, _path, _iface, name, params, *_):
    if name == "CommitString":
        commits.append(params.unpack()[0])
    elif name == "UpdateFormattedPreedit":
        segs, cursor = params.unpack()
        preedit_cursor[0] = cursor
        preedit[0] = "".join(s for s, _ in segs)


bus.signal_subscribe(FCITX, ICI, None, None, None, Gio.DBusSignalFlags.NONE, on_signal)


def call(path, iface, method, args=None):
    return bus.call_sync(FCITX, path, iface, method, args, None, Gio.DBusCallFlags.NONE, 5000, None)


def pump(seconds=0.05):
    ctx = GLib.MainContext.default()
    end = time.time() + seconds
    while time.time() < end:
        while ctx.iteration(False):
            pass
        time.sleep(0.005)


ic = call(
    "/org/freedesktop/portal/inputmethod",
    "org.fcitx.Fcitx.InputMethod1",
    "CreateInputContext",
    GLib.Variant("(a(ss))", ([("program", "shunzhu-test")],)),
).unpack()[0]
# Preedit | FormattedPreedit：讓組字區送到應用程式端，才看得到內容
call(ic, ICI, "SetCapability", GLib.Variant("(t)", (2 | 16,)))
call(ic, ICI, "FocusIn")
call("/controller", "org.fcitx.Fcitx.Controller1", "SetCurrentIM", GLib.Variant("(s)", ("shunzhu",)))
pump(0.5)


def key(sym, state=0):
    """按下再放開，回傳按下時 fcitx5 是否吃掉這個鍵。"""
    handled = None
    for release in (False, True):
        r = call(ic, ICI, "ProcessKeyEvent", GLib.Variant("(uuubu)", (sym, 0, state, release, 0)))
        if not release:
            handled = r.unpack()[0]
    pump()
    return handled


def typ(s):
    return [key(ord(c)) for c in s]


def take():
    pump(0.2)
    out = "".join(commits)
    commits.clear()
    return out


# 第一次打字會觸發載入詞庫（約 2 秒），先等它
key(ord("j"))
key(0xFF1B)  # Esc 清掉
pump(3)
take()

results = []


def check(name, got, want):
    ok = got == want if not callable(want) else want(got)
    results.append(ok)
    print(f"{'✓' if ok else '✗'} {name}：得到 {got!r}" + ("" if ok or callable(want) else f"，期望 {want!r}"))


typ("ji3vu;3vul4")
check("組字區", preedit[0], "我想笑")
key(ENTER)
check("整句送出", take(), "我想笑")

typ("g4")
key(DOWN)
key(ord("2"))
key(ENTER)
picked = take()
check("候選窗選第 2 個", picked, lambda s: len(s) == 1 and s != "是")

typ("g4")
key(ENTER)
check("選過一次就記住", take(), picked)

HOME = 0xFF50
typ("g4ji3")
key(HOME)
key(DOWN)
check("候選窗開著時游標在正在選的字前面", preedit_cursor[0], 0)
key(ord("1"))
after = preedit_cursor[0]
check("選完字游標移到詞後面", after, lambda c: c > 0)
key(DOWN)
check("再按 ↓ 從游標處選下一個字", preedit_cursor[0], after)
key(0xFF1B)  # Esc 關候選窗
key(ENTER)
take()

# 展開候選窗：→ 展開成 4 欄、再 → 到第 2 欄，按 1 = 第 2 頁第 1 個（跟 PageDown 再按 1 一樣）
RIGHT, LEFT, PAGEDOWN, ESC = 0xFF53, 0xFF51, 0xFF56, 0xFF1B


def pick_with(keys):
    typ("g4")
    key(DOWN)
    for k in keys:
        key(k)
    result = preedit[0]
    key(ESC)  # 清掉組字區（不送出、不學習）
    take()
    return result


via_page = pick_with([PAGEDOWN, ord("1")])
check("展開後 → 換欄選字", pick_with([RIGHT, RIGHT, ord("1")]), lambda s: s == via_page and s != "")
check("最左欄按 ← 收合", pick_with([RIGHT, LEFT, ord("2")]), pick_with([ord("2")]))

typ("1m4")
check("打錯的注音留在組字區", preedit[0], "ㄅㄩˋ")
key(ENTER)
check("有錯時 Enter 不送出", take(), "")
key(BACKSPACE)
check("Backspace 拆開打錯的注音", preedit[0], "ㄅㄩ")
key(BACKSPACE)
typ("j4")
key(ENTER)
check("改成 ㄅㄨˋ 後送出", take(), "不")

typ("ji31m4")
key(LEFT)
typ("1j4")
check("游標移到打錯的注音前重打會取代它", preedit[0], "我不")
key(ENTER)
take()

key(ord(","), CTRL)
check("Ctrl+, 全形逗號先放進組字區", preedit[0], "，")
key(DOWN)
key(ord("2"))
key(ENTER)
check("符號按 ↓ 換成其他寫法", take(), "、")
check("Ctrl+C 交給應用程式", key(ord("c"), CTRL), False)

key(SHIFT)
check("Shift 切英文後按鍵交給應用程式", typ("abc"), [False, False, False])
key(SHIFT)
typ("ji3")
key(ENTER)
check("再按 Shift 切回中文", take(), "我")

typ("ji3")
key(SHIFT)
check("組字中切英文不送出", take(), "")
typ("ok")
key(SHIFT)
typ("vu;3")
key(ENTER)
check("英文接在組字區裡一起送出", take(), "我ok想")

typ("ji3")
key(0x20)
typ("vu;3")
key(ENTER)
check("注音打完按空白是空格", take(), "我 想")

typ("ji3vu;3")
call(ic, ICI, "FocusOut")
check("換視窗時組字區自動送出", take(), "我想")

call(ic, ICI, "DestroyIC")
passed = sum(results)
print(f"\n通過 {passed} / {len(results)}")
sys.exit(0 if passed == len(results) else 1)
