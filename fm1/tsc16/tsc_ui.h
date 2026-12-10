/* TSC-16 on M-VAVE FM-1 — Complete 15-Page Hierarchical UI & Input Handler
 * Matches the reviewed final mockup using 2-strip Main Visual blitting (<= 74 px/strip)
 * so APP_CANVAS_PX stays compact (~35 KiB) alongside the 343 KiB AunState.
 */
#pragma once
#include <stdint.h>

#define C_BG_DARK  RGB(10, 12, 16)
#define C_PANEL    RGB(22, 25, 32)
#define C_CARD     RGB(28, 32, 42)
#define C_AMBER    RGB(245, 165, 45)
#define C_GREEN    RGB(72, 215, 120)
#define C_RED      RGB(235, 80, 68)
#define C_PURPLE   RGB(175, 120, 245)

enum {
    PG_HOME = 0,
    PG_EDIT,       /* sub: 0=OSC, 1=FILTER, 2=FM LINK */
    PG_ENV,        /* sub: 0=EG1, 1=EG2, 2=EG3 */
    PG_LFO,        /* sub: 0=LFO, 1=MOD SLOTS */
    PG_FX,         /* GLOBAL > FX: FDN Reverb */
    PG_PATCH_LIST, /* SEL > PATCHES */
    PG_GLO,        /* sub: 0=ROUTE, 1=SYS, 2=USB DISK, 3=HELP */
    PG_SAVE,       /* Pxx > SAVE */
    PG_COUNT
};

typedef struct {
    uint8_t page;
    uint8_t sub_edit;     /* 0..2 */
    uint8_t sub_env;      /* 0..2 */
    uint8_t sub_lfo;      /* 0..1 */
    uint8_t sub_glo;      /* 0..3 */
    uint8_t bank_home;    /* 0..1 (PERF 1 / PERF 2) */
    uint8_t bank_osc;     /* 0..1 (MAIN / PORTA) */
    uint8_t bank_env;     /* 0..2 (TIMES / LEVELS / REL+KS) */
    uint8_t bank_lfo;     /* 0..1 (WAVE+RATE / DEPTH) */
    uint8_t bank_help;    /* 0..1 (1/2 CONTROLS / 2/2 FM & USB) */
    uint8_t mod_slot_sel; /* 0..7 */
    uint8_t save_slot;    /* 0..63 */
    uint8_t save_pos;     /* 0..10 */
    uint8_t last_knob;    /* 0..3 */
    uint32_t home_down_ms;
    /* Live performance offsets (HOME K1-K4, do NOT dirty Edit Buffer) */
    int8_t perf_cut_ofs;  /* -64..+63 */
    uint8_t perf_mod_whl; /* 0..127 */
    int8_t perf_lfo_spd;  /* -64..+63 */
    uint8_t perf_rev_snd; /* 0..127 */
    int8_t perf_pan_ofs;  /* -64..+63 */
    int8_t perf_bend_st;  /* -12..+12 */
    uint8_t last_note;
    uint8_t last_vel;
    uint8_t dirty_screen;
} tsc_ui_t;

static tsc_ui_t g_ui;

/* --- Tiny integer/string formatters (freestanding safe) --- */
static void fmt_u(char *dst, uint32_t v)
{
    char t[12];
    int n = 0;
    do { t[n++] = (char)('0' + (v % 10u)); v /= 10u; } while (v && n < 11);
    while (n > 0) *dst++ = t[--n];
    *dst = 0;
}

static void fmt_u2(char *dst, uint32_t v)
{
    dst[0] = (char)('0' + ((v / 10u) % 10u));
    dst[1] = (char)('0' + (v % 10u));
    dst[2] = 0;
}

static void fmt_s(char *dst, int32_t v)
{
    if (v >= 0) { *dst++ = '+'; fmt_u(dst, (uint32_t)v); }
    else { *dst++ = '-'; fmt_u(dst, (uint32_t)(-v)); }
}

static void fmt_cat(char *dst, const char *s)
{
    while (*dst) dst++;
    while (*s) *dst++ = *s++;
    *dst = 0;
}

static void fmt_note(char *dst, uint8_t note)
{
    static const char *const NM[12] = {"C","C#","D","D#","E","F","F#","G","G#","A","A#","B"};
    dst[0] = 0;
    fmt_cat(dst, NM[note % 12u]);
    char o[8];
    int32_t oct = (int32_t)(note / 12u) - 1;
    if (oct < 0) { fmt_cat(dst, "-"); fmt_u(o, (uint32_t)(-oct)); }
    else fmt_u(o, (uint32_t)oct);
    fmt_cat(dst, o);
}

static void cv_box(int32_t x, int32_t y, int32_t w, int32_t h, uint16_t c)
{
    cv_rect(x, y, w, 1, c);
    cv_rect(x, y + h - 1, w, 1, c);
    cv_rect(x, y, 1, h, c);
    cv_rect(x + w - 1, y, 1, h, c);
}

static void cv_pill(int32_t x, int32_t y, int32_t w, int32_t h, const felucca_font_t *f,
                    const char *label, uint16_t bg, uint16_t fg)
{
    int32_t tw = text_w(f, label);
    cv_rect(x, y, w, h, bg);
    cv_text(x + (w - tw) / 2, y + (h - (int32_t)f->h) / 2, f, label, fg);
}

/* Band 1: Hierarchical Header (y = 0..27) */
static void ui_draw_header(const char *scope, const char *page, const char *right_text,
                           uint16_t scope_bg, int op_mode)
{
    cv_begin(240, 28, C_BG_DARK);
    int32_t bw = text_w(&FONT_XS, scope) + 10;
    cv_pill(4, 5, bw, 17, &FONT_XS, scope, scope_bg, C_BLACK);
    if (page && page[0]) {
        int32_t x = 4 + bw + 5;
        cv_text(x, 7, &FONT_XS, ">", C_DIM);
        cv_text(x + 9, 6, &FONT_B, page, C_WHITE);
    }
    if (op_mode == 1 || op_mode == 2) {
        int32_t tx = 160;
        cv_box(tx, 4, 76, 19, C_LINE);
        cv_pill(tx + 1, 5, 37, 17, &FONT_T, "CAR",
                op_mode == 1 ? C_HI : C_PANEL, op_mode == 1 ? C_BLACK : C_DIM);
        cv_pill(tx + 38, 5, 37, 17, &FONT_T, "MOD",
                op_mode == 2 ? C_AMBER : C_PANEL, op_mode == 2 ? C_BLACK : C_DIM);
    } else if (right_text && right_text[0]) {
        int32_t rw = text_w(&FONT_XS, right_text);
        cv_text(235 - rw, 7, &FONT_XS, right_text, C_HI);
    }
    cv_rect(0, 27, 240, 1, (op_mode == 2) ? C_AMBER : C_LINE);
    cv_blit(0, 0);
}

static void ui_draw_subtabs(const char *hint, const char *const tabs[], int n_tabs, int cur, uint16_t acc)
{
    int32_t sx = 6;
    if (hint && hint[0]) {
        int32_t hw = text_w(&FONT_T, hint) + 4;
        cv_text(6, 7, &FONT_T, hint, C_DIM);
        sx = 6 + hw + 2;
    }
    int32_t avail = 234 - sx;
    int32_t gap = 3;
    int32_t tw = (avail - gap * (n_tabs - 1)) / n_tabs;
    for (int i = 0; i < n_tabs; i++) {
        int32_t x = sx + i * (tw + gap);
        int32_t w = (i == n_tabs - 1) ? (234 - x) : tw;
        cv_pill(x, 5, w, 15, &FONT_T, tabs[i], i == cur ? acc : C_PANEL,
                i == cur ? C_BLACK : C_GRAY);
    }
}

typedef struct {
    const char *label;
    char val[10];
    int32_t pct;
    uint8_t bipolar;
    uint8_t active;
} ui_knob_t;

/* Band 3: K1-K4 Knob Strip (y = 176..239, height 64) */
static void ui_draw_knobs(const ui_knob_t k[4], const char *bank_hint,
                          const char *const bank_tabs[], int n_tabs, int cur_tab, uint16_t acc)
{
    cv_begin(240, 64, C_BG_DARK);
    cv_rect(0, 0, 240, 1, C_LINE);
    int32_t top_y = 6;
    if (n_tabs > 0) {
        int32_t sx = 4;
        if (bank_hint && bank_hint[0]) {
            int32_t hw = text_w(&FONT_T, bank_hint) + 4;
            cv_text(4, 3, &FONT_T, bank_hint, C_DIM);
            sx = 4 + hw + 2;
        }
        int32_t avail = 236 - sx;
        int32_t tw_each = avail / n_tabs;
        for (int i = 0; i < n_tabs; i++) {
            int32_t tx = sx + i * tw_each;
            int32_t w = (i == n_tabs - 1) ? (236 - tx) : tw_each;
            if (i == cur_tab) {
                cv_rect(tx + 1, 2, w - 2, 13, C_CARD);
                cv_rect(tx + 1, 14, w - 2, 1, acc);
            }
            int32_t lw = text_w(&FONT_T, bank_tabs[i]);
            cv_text(tx + (w - lw) / 2, 3, &FONT_T, bank_tabs[i], i == cur_tab ? acc : C_DIM);
        }
        top_y = 16;
    }

    for (int i = 0; i < 4; i++) {
        int32_t x = i * 60;
        if (i > 0) cv_rect(x, top_y, 1, 64 - top_y - 2, C_LINE);
        if (!k[i].label || !k[i].label[0]) continue;
        int32_t lw = text_w(&FONT_T, k[i].label);
        cv_text(x + (60 - lw) / 2, top_y + 1, &FONT_T, k[i].label, k[i].active ? acc : C_GRAY);
        int32_t vw = text_w(&FONT_B, k[i].val);
        cv_text(x + (60 - vw) / 2, top_y + 14, &FONT_B, k[i].val, k[i].active ? C_WHITE : acc);

        int32_t bx = x + 6, by = 56, bw = 48, bh = 5;
        cv_rect(bx, by, bw, bh, C_PANEL);
        if (k[i].bipolar) {
            int32_t mid = bx + bw / 2;
            cv_rect(mid, by - 1, 1, bh + 2, C_GRAY);
            int32_t len = (k[i].pct * (bw / 2)) / 100;
            if (len > 0) cv_rect(mid, by, len, bh, k[i].active ? C_WHITE : acc);
            else if (len < 0) cv_rect(mid + len, by, -len, bh, k[i].active ? C_WHITE : acc);
        } else {
            int32_t len = clamp((k[i].pct * bw) / 100, 0, bw);
            if (len > 0) cv_rect(bx, by, len, bh, k[i].active ? C_WHITE : acc);
        }
    }
    cv_blit(0, 176);
}

static void ui_patch_scope(char out[8])
{
    out[0] = 'P';
    out[1] = (char)('0' + (g_bank.cur_slot / 10u));
    out[2] = (char)('0' + (g_bank.cur_slot % 10u));
    if (g_bank.dirty) { out[3] = '*'; out[4] = 0; }
    else out[3] = 0;
}

static int ui_op_mode(void)
{
    if (!g_bank.meta[g_bank.cur_slot].fm_link) return 0;
    return g_bank.edit_mod ? 2 : 1;
}

static uint16_t ui_edit_accent(void)
{
    return (ui_op_mode() == 2) ? C_AMBER : C_HI;
}

/* =========================================================================
 * Page Renderers (Main Visual y = 28..175 split into 2 strips of 74 px)
 * ========================================================================= */
static void ui_render_home(void)
{
    char b[24];
    /* Header */
    cv_begin(240, 28, C_BG_DARK);
    cv_text(8, 6, &FONT_B, "TSC-16", C_WHITE);
    b[0] = 'O'; b[1] = 'C'; b[2] = 'T'; b[3] = ' ';
    fmt_s(b + 4, octave_shift);
    cv_text(102, 7, &FONT_XS, b, C_HI);
    fmt_u(b, active_voice_count); fmt_cat(b, "/16v");
    cv_text(154, 7, &FONT_XS, b, C_GRAY);
    cv_text(194, 7, &FONT_XS, "USB", C_GREEN);
    cv_rect(0, 27, 240, 1, C_LINE);
    cv_blit(0, 0);

    /* Top strip (y = 28..101, h = 74): Patch hero + top half of scope */
    cv_begin(240, 74, C_BG_DARK);
    fmt_u2(b, g_bank.cur_slot);
    cv_text(10, 6, &FONT_L, b, C_HI);
    if (g_bank.dirty) cv_text(44, 4, &FONT_M, "*", C_AMBER);
    cv_text(60, 8, &FONT_M, g_bank.meta[g_bank.cur_slot].name, C_WHITE);
    if (g_bank.meta[g_bank.cur_slot].fm_link)
        cv_pill(60, 36, 48, 14, &FONT_T, "FM LINK", C_AMBER, C_BLACK);
    else
        cv_pill(60, 36, 42, 14, &FONT_T, "1-OP", C_PANEL, C_GRAY);
    fmt_u(b, g_bank.poly_limit); fmt_cat(b, " POLY");
    cv_text(114, 37, &FONT_T, b, C_GRAY);
    if (g_bank.dirty) cv_text(168, 37, &FONT_T, "UNSAVED", C_AMBER);

    /* Top edge of scope box */
    cv_rect(10, 58, 220, 16, C_PANEL);
    cv_rect(10, 58, 220, 1, C_LINE);
    cv_rect(10, 58, 1, 16, C_LINE);
    cv_rect(229, 58, 1, 16, C_LINE);
    cv_blit(0, 28);

    /* Bottom strip (y = 102..175, h = 74): Live Oscilloscope (zero-cross triggered, 6x gain) */
    cv_begin(240, 74, C_BG_DARK);
    cv_rect(10, 0, 220, 48, C_PANEL);
    cv_rect(10, 47, 220, 1, C_LINE);
    cv_rect(10, 0, 1, 48, C_LINE);
    cv_rect(229, 0, 1, 48, C_LINE);
    cv_rect(11, 24, 218, 1, C_LINE);
    int trig = 0;
    for (int i = 1; i < 64; i++) {
        if (scope_buf[i - 1] <= 0 && scope_buf[i] > 0) { trig = i; break; }
    }
    int32_t px0 = 12, py0 = 24;
    for (int i = 0; i < 216; i++) {
        int idx = trig + i;
        if (idx >= 256) idx = 255;
        int32_t py = 24 - ((int32_t)scope_buf[idx] * 22) / 5460; /* ~6x gain so 1-voice shows clearly */
        py = clamp(py, 2, 45);
        if (i > 0) cv_line(px0, py0, 12 + i, py, C_HI);
        px0 = 12 + i; py0 = py;
    }
    if (g_ui.last_note > 0u) {
        fmt_note(b, g_ui.last_note);
        fmt_cat(b, "  V:");
        char vb[8]; fmt_u(vb, g_ui.last_vel); fmt_cat(b, vb);
        cv_text(10, 56, &FONT_T, b, C_GRAY);
    }
    cv_text(122, 56, &FONT_T, "HOLD [HOME]: HELP", C_DIM);
    cv_blit(0, 102);

    /* K1-K4 Performance Strip (2 banks via SELECT) */
    static const char *const TABS[2] = {"PERF 1", "PERF 2"};
    ui_knob_t k[4];
    tsc_zero(k, sizeof k);
    if (g_ui.bank_home == 0u) {
        k[0].label = "CUT OFS"; fmt_s(k[0].val, g_ui.perf_cut_ofs); k[0].pct = (g_ui.perf_cut_ofs * 100) / 64; k[0].bipolar = 1;
        k[1].label = "MOD WHL"; fmt_u(k[1].val, g_ui.perf_mod_whl); k[1].pct = (g_ui.perf_mod_whl * 100) / 127;
        k[2].label = "LFO SPD"; fmt_s(k[2].val, g_ui.perf_lfo_spd); k[2].pct = (g_ui.perf_lfo_spd * 100) / 64; k[2].bipolar = 1;
        k[3].label = "REV SND"; fmt_u(k[3].val, g_ui.perf_rev_snd); k[3].pct = (g_ui.perf_rev_snd * 100) / 127;
    } else {
        k[0].label = "PAN OFS"; fmt_s(k[0].val, g_ui.perf_pan_ofs); k[0].pct = (g_ui.perf_pan_ofs * 100) / 64; k[0].bipolar = 1;
        k[1].label = "BEND ST"; fmt_s(k[1].val, g_ui.perf_bend_st); k[1].pct = (g_ui.perf_bend_st * 100) / 12; k[1].bipolar = 1;
        k[2].label = ""; k[3].label = "";
    }
    k[g_ui.last_knob & 3u].active = 1;
    ui_draw_knobs(k, "SEL:", TABS, 2, g_ui.bank_home, C_HI);
}

static void ui_render_edit(void)
{
    char sc[8], b[24];
    uint16_t acc = ui_edit_accent();
    int op = ui_op_mode();
    uint8_t *p = tsc_active_patch_buf();
    ui_patch_scope(sc);
    ui_draw_header(sc, "EDIT", op ? NULL : g_bank.meta[g_bank.cur_slot].name, acc, op);

    static const char *const STABS[3] = {"OSC", "FILTER", "FM"};
    ui_knob_t k[4];
    tsc_zero(k, sizeof k);

    if (g_ui.sub_edit == 0u) {
        /* 1/3 OSC & PORTA */
        cv_begin(240, 74, C_BG_DARK);
        ui_draw_subtabs("ALGO:", STABS, 3, 0, acc);
        cv_rect(8, 28, 152, 46, C_PANEL);
        cv_box(8, 28, 152, 46, op == 2 ? C_AMBER : C_LINE);
        cv_rect(9, 51, 150, 1, C_LINE);
        int32_t px0 = 12, py0 = 51;
        for (int i = 0; i < 144; i++) {
            float ph = (float)i / 144.0f * 12.56637f;
            float v = (p[0] == 241u) ? (fm_sinf(ph) > 0.0f ? fm_sinf(ph) : 0.0f) :
                      (p[0] == 251u) ? (1.0f - 2.0f * ((float)(i % 72) / 72.0f)) :
                      (p[0] == 247u || p[0] == 248u) ? ((i % 72) < 36 ? 0.9f : -0.9f) : fm_sinf(ph);
            int32_t py = 51 - (int32_t)(v * 18.0f);
            if (i > 0) cv_line(px0, py0, 12 + i, py, acc);
            px0 = 12 + i; py0 = py;
        }
        cv_text(168, 28, &FONT_T, op == 2 ? "MOD WAVE" : "CAR WAVE", acc);
        b[0] = '#'; fmt_u(b + 1, p[0]);
        cv_text(168, 40, &FONT_B, b, C_WHITE);
        cv_text(168, 58, &FONT_T, p[0] >= 240u ? (p[0] == 255u ? "NOISE" : "ROM WAVE") : "USER PCM", C_GREEN);
        cv_blit(0, 28);

        cv_begin(240, 74, C_BG_DARK);
        cv_rect(8, 44, 224, 22, C_PANEL);
        b[0] = 0; fmt_cat(b, "PORTA: ");
        char pb[8]; fmt_u(pb, p[9]); fmt_cat(b, p[9] ? pb : "OFF");
        cv_text(14, 48, &FONT_XS, b, C_GRAY);
        cv_text(112, 48, &FONT_XS, (p[10] & 1u) ? "MODE: LEGATO" : "MODE: ALWAYS", C_GRAY);
        cv_blit(0, 102);

        static const char *const BTABS[2] = {"MAIN", "PORTA"};
        if (g_ui.bank_osc == 0u) {
            k[0].label = "SAMPLE"; fmt_u(k[0].val, p[0]); k[0].pct = (p[0] * 100) / 255;
            k[1].label = op == 2 ? "MOD LVL" : "ATTEN"; fmt_u(k[1].val, p[1]); k[1].pct = (p[1] * 100) / 127;
            k[2].label = "PAN"; fmt_s(k[2].val, (int8_t)p[7]); k[2].pct = ((int8_t)p[7] * 100) / 64; k[2].bipolar = 1;
            k[3].label = "SEND"; fmt_u(k[3].val, p[8]); k[3].pct = (p[8] * 100) / 127;
        } else {
            k[0].label = "PORTA"; fmt_u(k[0].val, p[9]); k[0].pct = (p[9] * 100) / 127;
            k[1].label = "P.MODE"; fmt_cat(k[1].val, (p[10] & 1u) ? "LEG" : "ALL"); k[1].pct = (p[10] & 1u) ? 100 : 0;
            k[2].label = ""; k[3].label = "";
        }
        k[g_ui.last_knob & 3u].active = 1;
        ui_draw_knobs(k, "SEL:", BTABS, 2, g_ui.bank_osc, acc);
    } else if (g_ui.sub_edit == 1u) {
        /* 2/3 FILTER */
        static const char *const MODES[5] = {"OFF", "LP", "BP", "HP", "NT"};
        uint16_t cut = (uint16_t)p[2] | ((uint16_t)p[3] << 8);
        cv_begin(240, 74, C_BG_DARK);
        ui_draw_subtabs("ALGO:", STABS, 3, 1, acc);
        for (int i = 0; i < 5; i++)
            cv_pill(8 + i * 45, 26, 42, 15, &FONT_T, MODES[i], p[4] == (uint8_t)i ? C_AMBER : C_PANEL,
                    p[4] == (uint8_t)i ? C_BLACK : C_GRAY);
        cv_rect(8, 46, 224, 28, C_PANEL);
        cv_rect(8, 46, 224, 1, C_LINE);
        cv_blit(0, 28);

        cv_begin(240, 74, C_BG_DARK);
        cv_rect(8, 0, 224, 66, C_PANEL);
        cv_rect(8, 65, 224, 1, C_LINE);
        int32_t cx = 12 + ((int32_t)cut * 212) / 32767;
        cv_rect(cx, 1, 2, 64, acc);
        cv_line(10, 24, cx, 24 - (int32_t)(p[6] / 7u), acc);
        cv_line(cx, 24 - (int32_t)(p[6] / 7u), 228, p[4] == 1u ? 62 : 24, acc);
        cv_text(14, 52, &FONT_T, "100", C_DIM);
        cv_text(112, 52, &FONT_T, "1k", C_DIM);
        cv_text(196, 52, &FONT_T, "10k", C_DIM);
        cv_blit(0, 102);

        k[0].label = "MODE"; fmt_cat(k[0].val, MODES[p[4] % 5u]); k[0].pct = (p[4] * 100) / 4;
        k[1].label = "CUTOFF"; fmt_u(k[1].val, cut >> 8); k[1].pct = ((int32_t)cut * 100) / 32767;
        k[2].label = "RESO"; fmt_u(k[2].val, p[6]); k[2].pct = (p[6] * 100) / 127;
        k[3].label = "KEYTRK"; fmt_s(k[3].val, (int8_t)p[5]); k[3].pct = ((int8_t)p[5] * 100) / 127; k[3].bipolar = 1;
        k[g_ui.last_knob & 3u].active = 1;
        ui_draw_knobs(k, NULL, NULL, 0, 0, acc);
    } else {
        /* 3/3 FM LINK */
        tsc_patch_meta_t *m = &g_bank.meta[g_bank.cur_slot];
        cv_begin(240, 74, C_BG_DARK);
        ui_draw_subtabs("ALGO:", STABS, 3, 2, acc);
        cv_rect(10, 30, 92, 42, C_CARD);
        cv_box(10, 30, 92, 42, m->fm_link ? C_AMBER : C_LINE);
        cv_pill(14, 34, 34, 13, &FONT_T, "MOD", m->fm_link ? C_AMBER : C_PANEL, m->fm_link ? C_BLACK : C_DIM);
        cv_text(52, 35, &FONT_T, g_bank.edit_mod ? "EDIT" : "V n-1", g_bank.edit_mod ? C_AMBER : C_GRAY);
        b[0] = '#'; fmt_u(b + 1, g_bank.mod[0]);
        cv_text(14, 52, &FONT_B, b, m->fm_link ? C_WHITE : C_DIM);

        cv_rect(104, 50, 28, 2, m->fm_link ? C_AMBER : C_LINE);
        cv_text(106, 36, &FONT_T, "PM", m->fm_link ? C_AMBER : C_DIM);

        cv_rect(136, 30, 94, 42, C_CARD);
        cv_box(136, 30, 94, 42, !g_bank.edit_mod ? C_HI : C_LINE);
        cv_pill(140, 34, 34, 13, &FONT_T, "CAR", C_HI, C_BLACK);
        cv_text(178, 35, &FONT_T, !g_bank.edit_mod ? "EDIT" : "V n", !g_bank.edit_mod ? C_HI : C_GRAY);
        b[0] = '#'; fmt_u(b + 1, g_bank.car[0]);
        cv_text(140, 52, &FONT_B, b, C_WHITE);
        cv_blit(0, 28);

        cv_begin(240, 74, C_BG_DARK);
        cv_rect(10, 34, 220, 32, C_PANEL);
        cv_text(16, 38, &FONT_XS, m->fm_link ? "FM LINK ACTIVE (8 POLY)" : "FM LINK OFF (16 POLY)", C_WHITE);
        cv_text(16, 52, &FONT_T, "K2 [TARGET] SWITCHES CAR / MOD", C_HI);
        cv_blit(0, 102);

        k[0].label = "FM LINK"; fmt_cat(k[0].val, m->fm_link ? "ON" : "OFF"); k[0].pct = m->fm_link ? 100 : 0;
        k[1].label = "TARGET"; fmt_cat(k[1].val, g_bank.edit_mod ? "MOD" : "CAR"); k[1].pct = g_bank.edit_mod ? 100 : 0;
        k[2].label = "MOD ST"; fmt_s(k[2].val, m->fm_ratio); k[2].pct = (m->fm_ratio * 100) / 24; k[2].bipolar = 1;
        k[3].label = "MOD LVL"; fmt_u(k[3].val, g_bank.mod[1]); k[3].pct = (g_bank.mod[1] * 100) / 127;
        k[g_ui.last_knob & 3u].active = 1;
        ui_draw_knobs(k, NULL, NULL, 0, 0, acc);
    }
}

static void ui_render_env(void)
{
    char sc[8];
    uint16_t acc = ui_edit_accent();
    int op = ui_op_mode();
    uint8_t *p = tsc_active_patch_buf();
    uint8_t *eg = p + 16u + (uint32_t)g_ui.sub_env * 11u;
    ui_patch_scope(sc);
    ui_draw_header(sc, "ENV", op ? NULL : g_bank.meta[g_bank.cur_slot].name, acc, op);

    static const char *const ETABS[3] = {"EG1", "EG2", "EG3"};
    cv_begin(240, 74, C_BG_DARK);
    ui_draw_subtabs("ALGO:", ETABS, 3, g_ui.sub_env, acc);
    cv_rect(8, 26, 224, 48, C_PANEL);
    cv_rect(8, 26, 224, 1, op == 2 ? C_AMBER : C_LINE);
    /* Top half of EG curve preview */
    int32_t y0 = 70 - (int32_t)((eg[5] * 40u) / 127u);
    int32_t y1 = 70 - (int32_t)((eg[6] * 40u) / 127u);
    int32_t y2 = 70 - (int32_t)((eg[7] * 40u) / 127u);
    int32_t y3 = 70 - (int32_t)((eg[8] * 40u) / 127u);
    int32_t y4 = 70 - (int32_t)((eg[9] * 40u) / 127u);
    cv_line(14, y0, 48, y1, C_WHITE);
    cv_line(48, y1, 96, y2, acc);
    cv_line(96, y2, 148, y3, acc);
    cv_line(148, y3, 184, y3, C_AMBER);
    cv_line(184, y3, 224, y4, C_GRAY);
    cv_blit(0, 28);

    cv_begin(240, 74, C_BG_DARK);
    cv_rect(8, 0, 224, 42, C_PANEL);
    cv_rect(8, 41, 224, 1, op == 2 ? C_AMBER : C_LINE);
    char b[40]; b[0] = 0;
    fmt_cat(b, "T:");
    for (int i = 0; i < 5; i++) { char t[6]; fmt_cat(b, " "); fmt_u(t, eg[i]); fmt_cat(b, t); }
    cv_text(12, 50, &FONT_T, b, C_WHITE);
    b[0] = 0; fmt_cat(b, "L:");
    for (int i = 5; i < 10; i++) { char t[6]; fmt_cat(b, " "); fmt_u(t, eg[i]); fmt_cat(b, t); }
    fmt_cat(b, "  KS:"); { char t[6]; fmt_u(t, eg[10]); fmt_cat(b, t); }
    cv_text(12, 62, &FONT_T, b, C_GRAY);
    cv_blit(0, 102);

    static const char *const BTABS[3] = {"TIMES", "LEVELS", "REL+KS"};
    ui_knob_t k[4]; tsc_zero(k, sizeof k);
    if (g_ui.bank_env == 0u) {
        k[0].label = "T1 ATK";  fmt_u(k[0].val, eg[0]); k[0].pct = (eg[0] * 100) / 127;
        k[1].label = "T2 DCY1"; fmt_u(k[1].val, eg[1]); k[1].pct = (eg[1] * 100) / 127;
        k[2].label = "T3 DCY2"; fmt_u(k[2].val, eg[2]); k[2].pct = (eg[2] * 100) / 127;
        k[3].label = "T4 SLP";  fmt_u(k[3].val, eg[3]); k[3].pct = (eg[3] * 100) / 127;
    } else if (g_ui.bank_env == 1u) {
        k[0].label = "L1 PEAK"; fmt_u(k[0].val, eg[6]); k[0].pct = (eg[6] * 100) / 127;
        k[1].label = "L2 BRK";  fmt_u(k[1].val, eg[7]); k[1].pct = (eg[7] * 100) / 127;
        k[2].label = "L3 SUS";  fmt_u(k[2].val, eg[8]); k[2].pct = (eg[8] * 100) / 127;
        k[3].label = "L0 INIT"; fmt_u(k[3].val, eg[5]); k[3].pct = (eg[5] * 100) / 127;
    } else {
        k[0].label = "T5 REL";  fmt_u(k[0].val, eg[4]); k[0].pct = (eg[4] * 100) / 127;
        k[1].label = "L4 END";  fmt_u(k[1].val, eg[9]); k[1].pct = (eg[9] * 100) / 127;
        k[2].label = "KEY SCL"; fmt_u(k[2].val, eg[10]); k[2].pct = (eg[10] * 100) / 127;
        k[3].label = "";
    }
    k[g_ui.last_knob & 3u].active = 1;
    ui_draw_knobs(k, "SEL:", BTABS, 3, g_ui.bank_env, acc);
}

static void ui_render_lfo(void)
{
    char sc[8];
    uint16_t acc = ui_edit_accent();
    int op = ui_op_mode();
    uint8_t *p = tsc_active_patch_buf();
    ui_patch_scope(sc);
    ui_draw_header(sc, "LFO", op ? NULL : g_bank.meta[g_bank.cur_slot].name, acc, op);

    static const char *const STABS[2] = {"LFO", "MOD SLOTS (8)"};
    ui_knob_t k[4]; tsc_zero(k, sizeof k);

    if (g_ui.sub_lfo == 0u) {
        static const char *const WF[6] = {"SINE", "TRI", "SAW+", "SAW-", "SQR", "S&H"};
        cv_begin(240, 74, C_BG_DARK);
        ui_draw_subtabs("ALGO:", STABS, 2, 0, acc);
        cv_rect(8, 28, 148, 44, C_PANEL);
        cv_box(8, 28, 148, 44, C_LINE);
        cv_line(14, 50, 48, 34, acc); cv_line(48, 34, 82, 66, acc); cv_line(82, 66, 116, 34, acc); cv_line(116, 34, 148, 50, acc);
        for (int i = 0; i < 4; i++) {
            int32_t ry = 28 + i * 11;
            cv_text(166, ry, &FONT_T, WF[i], p[11] == (uint8_t)i ? acc : C_GRAY);
        }
        cv_blit(0, 28);

        cv_begin(240, 74, C_BG_DARK);
        cv_text(166, 0, &FONT_T, WF[4], p[11] == 4u ? acc : C_GRAY);
        cv_text(166, 11, &FONT_T, WF[5], p[11] == 5u ? acc : C_GRAY);
        cv_rect(8, 36, 224, 30, C_PANEL);
        cv_text(14, 40, &FONT_XS, "PITCH / AMP DEPTH", C_WHITE);
        cv_text(14, 54, &FONT_T, "USE SEL: FOR AMP DEPTH", C_GRAY);
        cv_blit(0, 102);

        static const char *const BTABS[2] = {"WAVE / RATE", "AMP DEPTH"};
        if (g_ui.bank_lfo == 0u) {
            k[0].label = "WAVE"; fmt_cat(k[0].val, WF[p[11] % 6u]); k[0].pct = (p[11] * 100) / 5;
            k[1].label = "RATE"; fmt_u(k[1].val, p[12]); k[1].pct = (p[12] * 100) / 127;
            k[2].label = "AMP";  fmt_u(k[2].val, p[13]); k[2].pct = (p[13] * 100) / 127;
            k[3].label = "PITCH"; fmt_u(k[3].val, p[14]); k[3].pct = (p[14] * 100) / 127;
        } else {
            k[0].label = "AMP DEP"; fmt_u(k[0].val, p[15]); k[0].pct = (p[15] * 100) / 127;
            k[1].label = ""; k[2].label = ""; k[3].label = "";
        }
        k[g_ui.last_knob & 3u].active = 1;
        ui_draw_knobs(k, "SEL:", BTABS, 2, g_ui.bank_lfo, acc);
    } else {
        static const char *const DST[9] = {"NONE","VOL","PITCH","CUTOFF","RESO","PAN","SEND","LFO RT","LFO AM"};
        static const char *const SRC[3] = {"EG1", "EG2", "EG3"};
        uint8_t s0 = g_ui.mod_slot_sel < 4u ? 0u : 2u;

        cv_begin(240, 74, C_BG_DARK);
        ui_draw_subtabs("ALGO:", STABS, 2, 1, acc);
        for (int i = 0; i < 2; i++) {
            uint8_t idx = s0 + (uint8_t)i;
            uint8_t b0 = p[49u + idx * 2u]; int8_t dep = (int8_t)p[50u + idx * 2u];
            uint8_t eg = (b0 >> 6) & 3u, dst = b0 & 0x3Fu;
            int32_t ry = 26 + i * 22;
            int sel = (idx == g_ui.mod_slot_sel);
            cv_rect(8, ry, 224, 19, sel ? C_CARD : C_BG_DARK);
            if (sel) cv_rect(8, ry, 3, 19, acc);
            char nb[8]; fmt_u(nb, idx + 1u);
            cv_text(16, ry + 2, &FONT_XS, nb, sel ? C_WHITE : C_DIM);
            cv_text(32, ry + 2, &FONT_XS, dst ? SRC[eg % 3u] : "---", sel ? C_AMBER : C_GRAY);
            cv_text(68, ry + 2, &FONT_XS, "->", C_DIM);
            cv_text(86, ry + 2, &FONT_XS, DST[dst < 9u ? dst : 0u], sel ? C_WHITE : C_GRAY);
            fmt_s(nb, dep);
            cv_text(226 - text_w(&FONT_XS, nb), ry + 2, &FONT_XS, nb, sel ? acc : C_GRAY);
        }
        cv_blit(0, 28);

        cv_begin(240, 74, C_BG_DARK);
        for (int i = 2; i < 5; i++) {
            uint8_t idx = s0 + (uint8_t)i;
            if (idx >= 8u) break;
            uint8_t b0 = p[49u + idx * 2u]; int8_t dep = (int8_t)p[50u + idx * 2u];
            uint8_t eg = (b0 >> 6) & 3u, dst = b0 & 0x3Fu;
            int32_t ry = 2 + (i - 2) * 22;
            int sel = (idx == g_ui.mod_slot_sel);
            cv_rect(8, ry, 224, 19, sel ? C_CARD : C_BG_DARK);
            if (sel) cv_rect(8, ry, 3, 19, acc);
            char nb[8]; fmt_u(nb, idx + 1u);
            cv_text(16, ry + 2, &FONT_XS, nb, sel ? C_WHITE : C_DIM);
            cv_text(32, ry + 2, &FONT_XS, dst ? SRC[eg % 3u] : "---", sel ? C_AMBER : C_GRAY);
            cv_text(68, ry + 2, &FONT_XS, "->", C_DIM);
            cv_text(86, ry + 2, &FONT_XS, DST[dst < 9u ? dst : 0u], sel ? C_WHITE : C_GRAY);
            fmt_s(nb, dep);
            cv_text(226 - text_w(&FONT_XS, nb), ry + 2, &FONT_XS, nb, sel ? acc : C_GRAY);
        }
        cv_blit(0, 102);

        uint8_t b0 = p[49u + g_ui.mod_slot_sel * 2u];
        int8_t dep = (int8_t)p[50u + g_ui.mod_slot_sel * 2u];
        uint8_t eg = (b0 >> 6) & 3u, dst = b0 & 0x3Fu;
        k[0].label = "SLOT"; k[0].val[0] = '#'; fmt_u(k[0].val + 1, g_ui.mod_slot_sel + 1u); k[0].pct = ((g_ui.mod_slot_sel + 1) * 100) / 8;
        k[1].label = "SRC"; fmt_cat(k[1].val, SRC[eg % 3u]); k[1].pct = ((eg % 3u) * 100) / 2;
        k[2].label = "DEST"; fmt_cat(k[2].val, DST[dst < 9u ? dst : 0u]); k[2].pct = ((dst < 9u ? dst : 0u) * 100) / 8;
        k[3].label = "DEPTH"; fmt_s(k[3].val, dep); k[3].pct = (dep * 100) / 127; k[3].bipolar = 1;
        k[g_ui.last_knob & 3u].active = 1;
        ui_draw_knobs(k, NULL, NULL, 0, 0, acc);
    }
}

static void ui_render_fx(void)
{
    ui_draw_header("GLOBAL", "FX: REVERB", "22kHz", C_PURPLE, 0);
    cv_begin(240, 74, C_BG_DARK);
    cv_rect(8, 8, 224, 66, C_PANEL);
    cv_rect(8, 8, 224, 1, C_LINE);
    cv_rect(22, 22, 3, 52, C_WHITE);
    cv_text(16, 10, &FONT_T, "DRY", C_WHITE);
    cv_text(146, 14, &FONT_T, "8-LINE FDN", C_HI);
    cv_blit(0, 28);

    cv_begin(240, 74, C_BG_DARK);
    cv_rect(8, 0, 224, 40, C_PANEL);
    cv_rect(8, 39, 224, 1, C_LINE);
    int32_t pd_x = 28 + (g_bank.rev_predly * 40) / 100;
    for (int i = 0; i < 36; i++) {
        int32_t bh = (int32_t)((36 - i) * (int32_t)(g_bank.rev_time + 20u)) / 147;
        bh = clamp(bh, 2, 34);
        int32_t bx = pd_x + i * 4;
        if (bx < 224) cv_rect(bx, 36 - bh, 2, bh, i < 12 ? C_HI : C_DIM);
    }
    cv_rect(8, 48, 224, 20, C_PANEL);
    cv_text(14, 51, &FONT_XS, "SHARED FDN REVERB  STEREO OUT", C_GRAY);
    cv_blit(0, 102);

    ui_knob_t k[4]; tsc_zero(k, sizeof k);
    k[0].label = "LEVEL"; fmt_u(k[0].val, g_bank.rev_level); k[0].pct = (g_bank.rev_level * 100) / 127;
    k[1].label = "TIME";  fmt_u(k[1].val, g_bank.rev_time);  k[1].pct = (g_bank.rev_time * 100) / 127;
    k[2].label = "DAMP";  fmt_u(k[2].val, g_bank.rev_damp);  k[2].pct = (g_bank.rev_damp * 100) / 127;
    k[3].label = "PREDLY"; fmt_u(k[3].val, g_bank.rev_predly); fmt_cat(k[3].val, "ms"); k[3].pct = g_bank.rev_predly;
    k[g_ui.last_knob & 3u].active = 1;
    ui_draw_knobs(k, NULL, NULL, 0, 0, C_PURPLE);
}

static void ui_render_patch_list(void)
{
    char rt[16]; fmt_u2(rt, g_bank.cur_slot); fmt_cat(rt, " / 64");
    ui_draw_header("SEL", "PATCHES", rt, C_HI, 0);

    uint8_t top = (g_bank.cur_slot >= 2u) ? (uint8_t)(g_bank.cur_slot - 2u) : 0u;
    if (top > 58u) top = 58u;

    for (int half = 0; half < 2; half++) {
        cv_begin(240, 74, C_BG_DARK);
        for (int r = 0; r < 3; r++) {
            uint8_t idx = top + (uint8_t)(half * 3 + r);
            int sel = (idx == g_bank.cur_slot);
            int32_t ry = 4 + r * 23;
            cv_rect(6, ry, 222, 21, sel ? C_CARD : C_BG_DARK);
            if (sel) cv_rect(6, ry, 3, 21, C_HI);
            char nb[4]; fmt_u2(nb, idx);
            cv_text(14, ry + 3, &FONT_B, nb, sel ? C_HI : C_DIM);
            cv_text(40, ry + 3, &FONT_B, g_bank.meta[idx].name, sel ? C_WHITE : C_GRAY);
            const char *tag = g_bank.meta[idx].fm_link ? "LINK" :
                              (g_bank.meta[idx].flags & 8u) ? "NOIS" :
                              (g_bank.meta[idx].flags & 4u) ? "PSG" : "ROM";
            uint16_t tc = g_bank.meta[idx].fm_link ? C_AMBER : C_HI;
            cv_pill(188, ry + 4, 34, 13, &FONT_T, tag, sel ? tc : C_PANEL, sel ? C_BLACK : tc);
        }
        cv_blit(0, (uint32_t)(28 + half * 74));
    }

    ui_knob_t k[4]; tsc_zero(k, sizeof k);
    k[0].label = "PATCH"; fmt_u2(k[0].val, g_bank.cur_slot); k[0].pct = (g_bank.cur_slot * 100) / 63;
    k[1].label = "BANK";  fmt_cat(k[1].val, "INT");
    k[2].label = ""; k[3].label = "";
    k[0].active = 1;
    ui_draw_knobs(k, NULL, NULL, 0, 0, C_HI);
}

static void ui_render_save(void)
{
    char sc[8], b[24];
    ui_patch_scope(sc);
    ui_draw_header(sc, "SAVE", "FLASH", C_RED, 0);

    cv_begin(240, 74, C_BG_DARK);
    cv_rect(10, 8, 220, 66, C_CARD);
    cv_rect(10, 8, 220, 1, C_RED);
    cv_text(20, 14, &FONT_T, "DESTINATION SLOT", C_GRAY);
    fmt_u2(b, g_ui.save_slot);
    cv_text(20, 32, &FONT_M, b, C_HI);
    cv_text(58, 32, &FONT_M, g_bank.meta[g_ui.save_slot].name, C_WHITE);
    cv_blit(0, 28);

    cv_begin(240, 74, C_BG_DARK);
    cv_rect(10, 0, 220, 28, C_CARD);
    cv_rect(10, 27, 220, 1, C_RED);
    cv_text(20, 8, &FONT_T, g_bank.dirty ? "UNSAVED EDITS READY TO STORE" : "NO CHANGES (SAVE COPY)", C_AMBER);
    cv_pill(10, 40, 104, 24, &FONT_B, "[SAVE] WRITE", C_RED, C_WHITE);
    cv_pill(126, 40, 104, 24, &FONT_B, "[HOME] CANCEL", C_PANEL, C_GRAY);
    cv_blit(0, 102);

    ui_knob_t k[4]; tsc_zero(k, sizeof k);
    k[0].label = "SLOT"; k[0].val[0] = 'P'; fmt_u2(k[0].val + 1, g_ui.save_slot); k[0].pct = (g_ui.save_slot * 100) / 63;
    k[1].label = "REVERT"; fmt_cat(k[1].val, "K2>"); k[1].pct = 0;
    k[2].label = ""; k[3].label = "";
    k[0].active = 1;
    ui_draw_knobs(k, NULL, NULL, 0, 0, C_RED);
}

static void ui_render_glo(void)
{
    static const char *const STABS[4] = {"ROUTE", "SYS", "USB", "HELP"};
    ui_knob_t k[4]; tsc_zero(k, sizeof k);

    if (g_ui.sub_glo == 0u || g_ui.sub_glo == 1u) {
        ui_draw_header("GLOBAL", "GLO", "44.1kHz", C_GREEN, 0);
        cv_begin(240, 74, C_BG_DARK);
        ui_draw_subtabs("ALGO:", STABS, 4, g_ui.sub_glo, C_GREEN);
        cv_text(8, 28, &FONT_T, "16-VOICE ALLOCATION", C_GRAY);
        for (int i = 0; i < 16; i++) {
            uint16_t c = (i < (int)g_bank.poly_limit) ? (g_bank.meta[g_bank.cur_slot].fm_link ? C_AMBER : C_HI) : C_PANEL;
            cv_rect(8 + i * 14, 42, 12, 16, c);
        }
        cv_blit(0, 28);

        cv_begin(240, 74, C_BG_DARK);
        cv_rect(8, 6, 224, 60, C_PANEL);
        char b[24];
        cv_text(14, 10, &FONT_T, "CPU", C_GRAY);
        uint32_t cpu = plat_cpu_pct();
        cv_rect(48, 12, 110, 7, C_BG_DARK);
        cv_rect(48, 12, clamp((int32_t)(cpu * 110u / 100u), 0, 110), 7, cpu > 80u ? C_RED : C_GREEN);
        fmt_u(b, cpu); fmt_cat(b, "% 360M");
        cv_text(166, 10, &FONT_T, b, C_WHITE);

        cv_text(14, 28, &FONT_T, "PCM", C_GRAY);
        cv_rect(48, 30, 110, 7, C_BG_DARK);
        cv_rect(48, 30, (int32_t)((g_bank.pcm_used_bytes * 110u) / 262144u), 7, C_HI);
        fmt_u(b, g_bank.pcm_used_bytes / 1024u); fmt_cat(b, "/256K");
        cv_text(166, 28, &FONT_T, b, C_WHITE);

        cv_text(14, 48, &FONT_T, "MIDI: USB  TRS", C_HI);
        fmt_u(b, plat_xruns());
        cv_text(152, 48, &FONT_T, "XRUN:", C_GRAY);
        cv_text(184, 48, &FONT_T, b, C_GREEN);
        cv_blit(0, 102);

        static const char *const VC[3] = {"SOFT", "NORM", "HARD"};
        k[0].label = "MIDI CH"; if (g_bank.midi_ch == 0u) fmt_cat(k[0].val, "OMNI"); else fmt_u(k[0].val, g_bank.midi_ch); k[0].pct = (g_bank.midi_ch * 100) / 16;
        k[1].label = "POLY"; fmt_u(k[1].val, g_bank.poly_limit); fmt_cat(k[1].val, "v"); k[1].pct = (g_bank.poly_limit * 100) / 16;
        k[2].label = "VELO"; fmt_cat(k[2].val, VC[g_bank.velo_curve % 3u]); k[2].pct = (g_bank.velo_curve * 100) / 2;
        k[3].label = "THEME"; fmt_cat(k[3].val, PALETTES[g_bank.theme % NPALETTES].name); k[3].pct = (g_bank.theme * 100) / 4;
        k[g_ui.last_knob & 3u].active = 1;
        ui_draw_knobs(k, NULL, NULL, 0, 0, C_GREEN);
    } else if (g_ui.sub_glo == 2u) {
        /* 3/4 USB DISK MODE */
        ui_draw_header("GLOBAL", "USB DISK", "MSC", C_GREEN, 0);
        cv_begin(240, 74, C_BG_DARK);
        ui_draw_subtabs("ALGO:", STABS, 4, 2, C_GREEN);
        cv_rect(10, 28, 220, 46, C_CARD);
        cv_rect(10, 28, 220, 1, C_GREEN);
        const char *st = !msc_active ? "OFF" :
                         (msc_state_last == PLAT_DISK_MOUNTED) ? "MOUNTED" :
                         (msc_state_last == PLAT_DISK_EJECTED) ? "EJECTED" : "WAITING";
        cv_pill(18, 36, 76, 15, &FONT_T, st, msc_active ? C_GREEN : C_PANEL, msc_active ? C_BLACK : C_GRAY);
        cv_text(102, 37, &FONT_XS, "TSC-16 DRIVE", C_WHITE);
        cv_text(18, 56, &FONT_XS, "FILE: TSC16.BNK (266 KB)", C_HI);
        cv_blit(0, 28);

        cv_begin(240, 74, C_BG_DARK);
        cv_rect(10, 0, 220, 32, C_CARD);
        cv_rect(10, 31, 220, 1, C_GREEN);
        cv_text(18, 4, &FONT_T, "DROP BANK FROM VST / WEB", C_GRAY);
        cv_text(18, 17, &FONT_T, "EJECT DRIVE TO RELOAD BANK", C_AMBER);
        cv_pill(10, 40, 220, 24, &FONT_B, msc_active ? "[HOME] EXIT USB DISK" : "TURN K1 TO MOUNT DRIVE", C_PANEL, C_WHITE);
        cv_blit(0, 102);

        k[0].label = "DISK"; fmt_cat(k[0].val, msc_active ? "ON" : "OFF"); k[0].pct = msc_active ? 100 : 0; k[0].active = 1;
        k[1].label = "STATE"; fmt_cat(k[1].val, msc_active ? "LIVE" : "IDLE"); k[1].pct = msc_active ? 100 : 0;
        k[2].label = ""; k[3].label = "";
        ui_draw_knobs(k, NULL, NULL, 0, 0, C_GREEN);
    } else {
        /* 4/4 HELP (Physical Controls Reference) */
        ui_draw_header("GLOBAL", "HELP", g_ui.bank_help ? "2/2" : "1/2", C_GREEN, 0);
        cv_begin(240, 74, C_BG_DARK);
        ui_draw_subtabs("ALGO:", STABS, 4, 3, C_GREEN);
        if (g_ui.bank_help == 0u) {
            cv_text(8, 26, &FONT_T, "BUTTONS (SHORTCUTS)", C_HI);
            cv_rect(8, 38, 224, 36, C_PANEL);
            cv_text(12, 41, &FONT_T, "HOME  Root / Hold=Help", C_WHITE);
            cv_text(12, 53, &FONT_T, "EDIT  OSC / FILT / FM", C_GRAY);
            cv_text(12, 64, &FONT_T, "ENV   EG1-3   LFO  Mod", C_GRAY);
        } else {
            cv_text(8, 26, &FONT_T, "FM LINK & SAFE MODE", C_AMBER);
            cv_rect(8, 38, 224, 36, C_PANEL);
            cv_text(12, 41, &FONT_T, "EDIT>FM K2: CAR/MOD Toggle", C_WHITE);
            cv_text(12, 53, &FONT_T, "Cyan=CAR   Amber=MOD", C_AMBER);
            cv_text(12, 64, &FONT_T, "Hold [SAVE] at boot = Safe", C_RED);
        }
        cv_blit(0, 28);

        cv_begin(240, 74, C_BG_DARK);
        if (g_ui.bank_help == 0u) {
            cv_text(8, 8, &FONT_T, "ENCODERS & EDIT BUFFER", C_AMBER);
            cv_rect(8, 20, 224, 44, C_PANEL);
            cv_text(12, 23, &FONT_T, "PRESET Patch   ALGO Subpage", C_WHITE);
            cv_text(12, 35, &FONT_T, "SELECT Bank    K1-4 Params", C_WHITE);
            cv_text(12, 47, &FONT_T, "* = Unsaved (SAVE or Revert)", C_AMBER);
        } else {
            cv_text(8, 8, &FONT_T, "USB DISK BANK TRANSFER", C_GREEN);
            cv_rect(8, 20, 224, 44, C_PANEL);
            cv_text(12, 23, &FONT_T, "GLO > USB: Mount TSC-16", C_WHITE);
            cv_text(12, 35, &FONT_T, "Copy TSC16.BNK from VST/Web", C_GRAY);
            cv_text(12, 47, &FONT_T, "Eject drive to reload", C_GREEN);
        }
        cv_blit(0, 102);

        static const char *const HTABS[2] = {"1/2 CONTROLS", "2/2 FM & USB"};
        k[0].label = "PAGE"; fmt_cat(k[0].val, g_ui.bank_help ? "2/2" : "1/2"); k[0].pct = g_ui.bank_help ? 100 : 50; k[0].active = 1;
        k[1].label = ""; k[2].label = ""; k[3].label = "";
        ui_draw_knobs(k, "SEL:", HTABS, 2, g_ui.bank_help, C_GREEN);
    }
}

static void ui_draw_current_page(void)
{
    switch (g_ui.page) {
    case PG_HOME:       ui_render_home(); break;
    case PG_EDIT:       ui_render_edit(); break;
    case PG_ENV:        ui_render_env(); break;
    case PG_LFO:        ui_render_lfo(); break;
    case PG_FX:         ui_render_fx(); break;
    case PG_PATCH_LIST: ui_render_patch_list(); break;
    case PG_GLO:        ui_render_glo(); break;
    case PG_SAVE:       ui_render_save(); break;
    default:            ui_render_home(); break;
    }
}

static uint32_t ui_active_btn_led(void)
{
    uint32_t m = 0u;
    switch (g_ui.page) {
    case PG_HOME:       m = 1u << B_HOME; break;
    case PG_EDIT:       m = 1u << B_EDIT; break;
    case PG_ENV:        m = 1u << B_ENV; break;
    case PG_LFO:        m = 1u << B_LFO; break;
    case PG_FX:         m = 1u << B_FX; break;
    case PG_PATCH_LIST: m = 1u << B_SEL; break;
    case PG_GLO:        m = 1u << B_GLO; break;
    case PG_SAVE:       m = 1u << B_SAVE; break;
    }
    if (g_bank.dirty) m |= (1u << B_SAVE);
    return m;
}
