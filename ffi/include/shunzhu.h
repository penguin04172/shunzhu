/*
 * 順注（Shunzhu）引擎 C 介面。
 *
 * 用法：每次呼叫 shunzhu_engine_process_key / flush / reset / select 之後，
 * 用 take_commit 取出要送出的文字，再用 preedit_* / cand_* / status 讀畫面狀態。
 * 所有 const char* 都是 UTF-8，由引擎持有，下一次改變狀態的呼叫之前都有效。
 */
#ifndef SHUNZHU_H
#define SHUNZHU_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct ShunzhuEngine ShunzhuEngine;

typedef enum {
    SHUNZHU_KEY_CHAR = 0,      /* 一般字元（codepoint，Shift 已套用） */
    SHUNZHU_KEY_CTRL = 1,      /* Ctrl + 字元（codepoint，Shift 已套用） */
    SHUNZHU_KEY_SPACE,
    SHUNZHU_KEY_ENTER,
    SHUNZHU_KEY_ESC,
    SHUNZHU_KEY_BACKSPACE,
    SHUNZHU_KEY_DELETE,
    SHUNZHU_KEY_LEFT,
    SHUNZHU_KEY_RIGHT,
    SHUNZHU_KEY_UP,
    SHUNZHU_KEY_DOWN,
    SHUNZHU_KEY_HOME,
    SHUNZHU_KEY_END,
    SHUNZHU_KEY_PAGE_UP,
    SHUNZHU_KEY_PAGE_DOWN,
    SHUNZHU_KEY_TAB,
    SHUNZHU_KEY_TOGGLE_MODE,   /* 中／英切換 */
} ShunzhuKeyKind;

typedef enum {
    SHUNZHU_SPAN_NORMAL = 0,
    SHUNZHU_SPAN_USER_PICKED = 1,  /* 使用者手動選的字 */
    SHUNZHU_SPAN_AUTO_CHANGED = 2, /* 前面的字被自動修改 */
    SHUNZHU_SPAN_INVALID = 3,      /* 打錯的注音 */
    SHUNZHU_SPAN_LITERAL = 4,      /* 標點、英文 */
    SHUNZHU_SPAN_PENDING = 5,      /* 還沒打完的注音 */
} ShunzhuSpanKind;

/*
 * 建立引擎。dict 必填，可以是二進位詞庫（shunzhu.dict，此時忽略 bigram、unigram）
 * 或文字詞庫；bigram、unigram、user 可以是 NULL。
 * user 是使用者學習檔，不存在會自動建立。失敗回傳 NULL。
 */
ShunzhuEngine *shunzhu_engine_new(const char *dict, const char *bigram,
                                  const char *unigram, const char *user);
void shunzhu_engine_free(ShunzhuEngine *e);

/* 處理按鍵；回傳 1 代表輸入法吃掉這個鍵，0 代表交給應用程式。 */
int shunzhu_engine_process_key(ShunzhuEngine *e, int kind, uint32_t codepoint);

/* 選目前候選頁的第 index 個（從 0 開始），給滑鼠點選用。 */
void shunzhu_engine_select_candidate(ShunzhuEngine *e, size_t index);

/* 把組字區全部送出（切換視窗時用），文字用 take_commit 取。 */
void shunzhu_engine_flush(ShunzhuEngine *e);
/* 清空組字區，不送出。 */
void shunzhu_engine_reset(ShunzhuEngine *e);

/* 取出待送出的文字；沒有則回傳 NULL。 */
const char *shunzhu_engine_take_commit(ShunzhuEngine *e);

int shunzhu_engine_is_composing(const ShunzhuEngine *e);
/* 0 = 中文，1 = 英文 */
int shunzhu_engine_mode(const ShunzhuEngine *e);

/* 組字區 */
size_t shunzhu_engine_preedit_count(const ShunzhuEngine *e);
const char *shunzhu_engine_preedit_text(const ShunzhuEngine *e, size_t i);
int shunzhu_engine_preedit_kind(const ShunzhuEngine *e, size_t i);
/* 游標位置（UTF-8 位元組） */
size_t shunzhu_engine_preedit_cursor(const ShunzhuEngine *e);

/* 候選窗（目前頁，直式）；沒開候選窗時 count 為 0 */
size_t shunzhu_engine_cand_count(const ShunzhuEngine *e);
const char *shunzhu_engine_cand_text(const ShunzhuEngine *e, size_t i);
/* 選中的是第幾列（收合時是頁內第幾個；展開時是欄內第幾列） */
size_t shunzhu_engine_cand_selected(const ShunzhuEngine *e);
size_t shunzhu_engine_cand_page(const ShunzhuEngine *e);
size_t shunzhu_engine_cand_pages(const ShunzhuEngine *e);

/*
 * 按 → 展開成多欄（每欄一頁，最多 4 欄）。展開時用下列函式畫成表格；
 * 數字鍵與 select_candidate 選的是目前欄（cand_column）裡的第幾列。
 */
int shunzhu_engine_cand_expanded(const ShunzhuEngine *e);
size_t shunzhu_engine_cand_columns(const ShunzhuEngine *e);
size_t shunzhu_engine_cand_column_len(const ShunzhuEngine *e, size_t col);
/* 第 col 欄第 row 列的候選字；超出範圍回傳 NULL */
const char *shunzhu_engine_cand_cell(const ShunzhuEngine *e, size_t col, size_t row);
size_t shunzhu_engine_cand_column(const ShunzhuEngine *e);

/* 提示訊息；沒有則回傳 NULL */
const char *shunzhu_engine_status(const ShunzhuEngine *e);

/* 儲存使用者學習檔；成功回傳 1 */
int shunzhu_engine_save_user(ShunzhuEngine *e);

#ifdef __cplusplus
}
#endif

#endif /* SHUNZHU_H */
