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
    out[0] = g_bank.cur_bank ? 'U' : 'B';
    out[1] = (char)('0' + (g_bank.cur_slot / 10u));
    out[2] = (char)('0' + (g_bank.cur_slot % 10u));
    if (g_bank.dirty) { out[3] = '*'; out[4] = 0; }
    else out[3] = 0;
}

static int ui_op_mode(void)
{
    if (!tsc_cur_meta()->fm_link) return 0;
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
    cv_text(60, 8, &FONT_M, tsc_cur_meta()->name, C_WHITE);
    if (tsc_cur_meta()->fm_link)
        cv_pill(60, 36, 48, 14, &FONT_T, "FM LINK", C_AMBER, C_BLACK);
    else
        cv_pill(60, 36, 42, 14, &FONT_T, "1-OP", C_PANEL, C_GRAY);
    b[0] = 0; fmt_cat(b, "CH"); { char nb2[8]; fmt_u(nb2, (uint32_t)kbd_ch + 1u); fmt_cat(b, nb2);
    fmt_cat(b, " "); fmt_u(nb2, ch_reserve[kbd_ch]); fmt_cat(b, nb2); } fmt_cat(b, "V");
    cv_text(114, 37, &FONT_T, b, C_GRAY);
    if (g_bank.dirty) cv_text(168, 37, &FONT_T, "UNSAVED", C_AMBER);

    /* Precompute auto-gain & zero-cross trigger across 64px-tall scope (y = 58..121 virtual) */
    int trig = 0;
    int32_t peak = 0;
    for (int i = 0; i < 256; i++) {
        int32_t a = scope_buf[i] < 0 ? -(int32_t)scope_buf[i] : (int32_t)scope_buf[i];
        if (a > peak) peak = a;
    }
    for (int i = 1; i < 64; i++) {
        if (scope_buf[i - 1] <= 0 && scope_buf[i] > 0) { trig = i; break; }
    }
    int32_t scale = (peak > 256) ? peak : 256;

    /* Top edge of scope box (virtual y = 58..73 -> top strip y = 58..73) */
    cv_rect(10, 58, 220, 16, C_PANEL);
    cv_rect(10, 58, 220, 1, C_LINE);
    cv_rect(10, 58, 1, 16, C_LINE);
    cv_rect(229, 58, 1, 16, C_LINE);
    if (peak >= 32) {
        int32_t px0 = 12, py0 = 90;
        for (int i = 0; i < 216; i++) {
            int idx = trig + i;
            if (idx >= 256) idx = 255;
            int32_t py = 90 - ((int32_t)scope_buf[idx] * 28) / scale;
            py = clamp(py, 60, 119);
            if (i > 0 && (py0 < 74 || py < 74)) cv_line(px0, py0, 12 + i, py, C_HI);
            px0 = 12 + i; py0 = py;
        }
    }
    cv_blit(0, 28);

    /* Bottom strip (y = 102..175, h = 74): Live Oscilloscope lower 48px (virtual y = 74..121) */
    cv_begin(240, 74, C_BG_DARK);
    cv_rect(10, 0, 220, 48, C_PANEL);
    cv_rect(10, 47, 220, 1, C_LINE);
    cv_rect(10, 0, 1, 48, C_LINE);
    cv_rect(229, 0, 1, 48, C_LINE);
    cv_rect(11, 16, 218, 1, C_LINE); /* center line at virtual y = 90 -> 90 - 74 = 16 */
    if (peak >= 32) {
        int32_t px0 = 12, py0 = 16;
        for (int i = 0; i < 216; i++) {
            int idx = trig + i;
            if (idx >= 256) idx = 255;
            int32_t py = 16 - ((int32_t)scope_buf[idx] * 28) / scale;
            py = clamp(py, -14, 45);
            if (i > 0 && (py0 >= 0 || py >= 0)) cv_line(px0, py0, 12 + i, py, C_HI);
            px0 = 12 + i; py0 = py;
        }
    } else {
        cv_rect(12, 16, 216, 1, C_HI);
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
    ui_draw_knobs(k, "ALGO:", TABS, 2, g_ui.bank_home, C_HI);
}

static void ui_render_edit(void)
{
    char sc[8], b[24];
    uint16_t acc = ui_edit_accent();
    int op = ui_op_mode();
    int fm = tsc_cur_meta()->fm_link ? 1 : 0;
    uint8_t *p = tsc_active_patch_buf();
    ui_patch_scope(sc);
    ui_draw_header(sc, "EDIT", op ? NULL : tsc_cur_meta()->name, acc, op);

    static const char *const STABS[3] = {"OSC", "FILTER", "FM"};
    static const char *const STABS_FM[4] = {"CAR", "MOD", "FILT", "FM"};
    const char *const *etabs = fm ? STABS_FM : STABS;
    int n_etabs = fm ? 4 : 3;
    int cur_etab = fm ? (g_ui.sub_edit == 0u ? (g_bank.edit_mod ? 1 : 0) : ((int)g_ui.sub_edit + 1)) : (int)g_ui.sub_edit;
    ui_knob_t k[4];
    tsc_zero(k, sizeof k);

    if (g_ui.sub_edit == 0u) {
        /* 1/3 OSC & PORTA — full 84px tall waveform across both strips (virtual y = 28..112) */
        static const char *const ROM_NAMES[16] = {
            "SINE", "HALF SIN", "ABS SIN", "QTR SIN",
            "ALT SIN", "CAMEL", "LOG SAW", "SQR 50%",
            "PLS 25%", "PLS 12%", "TRI", "SAW",
            "NES TRI", "PLS 6%", "METAL NS", "NOISE"
        };
        const char *wname = (p[0] >= 240u) ? ROM_NAMES[p[0] - 240u] : "USER PCM";
        const char *wfmt  = (p[0] >= 240u && p[0] <= 246u) ? "16B LOOP" :
                            (p[0] >= 247u && p[0] <= 254u) ? "8B LOOP" :
                            (p[0] == 255u) ? "LFSR" : "EMPTY";
        char wlen_buf[16];
        const char *wlen  = (p[0] >= 240u && p[0] <= 246u) ? "1024 SMP" :
                            (p[0] == 252u) ? "32 SMP" :
                            (p[0] == 254u) ? "256 SMP" :
                            (p[0] >= 247u && p[0] <= 253u) ? "64 SMP" : "0 SMP";
        /* Inspect Flash Sample Table for real user PCM metadata & waveform */
        const uint8_t *fl_base = (p[0] < 240u && msc_load_status == 1u && g_bank.pcm_used_bytes > 0u)
                                 ? plat_data(TSC_BANK_FLASH) : NULL;
        uint32_t pcm_start = 0u, pcm_lstart = 0u, pcm_lend = 0u, pcm_nsmp = 0u;
        uint8_t pcm_flags = 0u, pcm_valid = 0u;
        if (fl_base) {
            const uint8_t *se = fl_base + TSC_STBL_OFF + (uint32_t)p[0] * 16u;
            pcm_start  = (uint32_t)se[0] | ((uint32_t)se[1] << 8) | ((uint32_t)se[2] << 16) | ((uint32_t)se[3] << 24);
            pcm_lstart = (uint32_t)se[4] | ((uint32_t)se[5] << 8) | ((uint32_t)se[6] << 16) | ((uint32_t)se[7] << 24);
            pcm_lend   = (uint32_t)se[8] | ((uint32_t)se[9] << 8) | ((uint32_t)se[10] << 16) | ((uint32_t)se[11] << 24);
            pcm_flags  = se[15];
            if (pcm_lend > pcm_start && pcm_lend <= g_bank.pcm_used_bytes) {
                uint32_t is16 = (pcm_flags & 4u) ? 1u : 0u;
                pcm_nsmp = (pcm_lend - pcm_start) >> is16;
                if (pcm_nsmp > 0u) {
                    pcm_valid = 1u;
                    wfmt = is16 ? ((pcm_flags & 2u) ? "16B P-P" : (pcm_flags & 1u) ? "16B LOOP" : "16B 1SHT")
                                : ((pcm_flags & 2u) ? "8B P-P"  : (pcm_flags & 1u) ? "8B LOOP"  : "8B 1SHT");
                    fmt_u(wlen_buf, pcm_nsmp);
                    fmt_cat(wlen_buf, " SMP");
                    wlen = wlen_buf;
                }
            }
        }
        for (int strip = 0; strip < 2; strip++) {
            int32_t y_ofs = strip * 74;
            cv_begin(240, 74, C_BG_DARK);
            if (strip == 0) {
                ui_draw_subtabs("SEL:", etabs, n_etabs, cur_etab, acc);
                cv_rect(8, 28, 152, 46, C_PANEL);
                cv_rect(8, 28, 152, 1, op == 2 ? C_AMBER : C_LINE);
                cv_rect(8, 28, 1, 46, op == 2 ? C_AMBER : C_LINE);
                cv_rect(159, 28, 1, 46, op == 2 ? C_AMBER : C_LINE);
                cv_rect(9, 70, 150, 1, C_LINE); /* center line virtual y = 70 */
                cv_text(166, 28, &FONT_T, op == 2 ? "MOD WAVE" : "CAR WAVE", acc);
                b[0] = 0; fmt_cat(b, p[0] >= 240u ? "ROM #" : "PCM #");
                char nb[6]; fmt_u(nb, p[0]); fmt_cat(b, nb);
                cv_text(166, 40, &FONT_B, b, C_WHITE);
                cv_text(166, 58, &FONT_T, "NAME", C_DIM);
            } else {
                cv_rect(8, 0, 152, 38, C_PANEL);
                cv_rect(8, 37, 152, 1, op == 2 ? C_AMBER : C_LINE);
                cv_rect(8, 0, 1, 38, op == 2 ? C_AMBER : C_LINE);
                cv_rect(159, 0, 1, 38, op == 2 ? C_AMBER : C_LINE);
                cv_text(166, 0, &FONT_XS, wname, acc);
                cv_text(166, 16, &FONT_T, wfmt, C_GREEN);
                cv_text(166, 27, &FONT_T, wlen, C_GRAY);
                cv_rect(8, 44, 224, 22, C_PANEL);
                if (op == 2) {
                    cv_text(14, 48, &FONT_XS, "FM LINK: MOD -> CARRIER", C_AMBER);
                } else {
                    b[0] = 0; fmt_cat(b, "PORTA: ");
                    char pb[8]; fmt_u(pb, p[9]); fmt_cat(b, p[9] ? pb : "OFF");
                    cv_text(14, 48, &FONT_XS, b, C_GRAY);
                    cv_text(112, 48, &FONT_XS, (p[10] & 1u) ? "MODE: LEGATO" : "MODE: ALWAYS", C_GRAY);
                }
            }
            if (p[0] < 240u) {
                if (pcm_valid) {
                    const uint8_t *pcm_data = fl_base + TSC_PCM_OFF + pcm_start;
                    uint32_t is16 = (pcm_flags & 4u) ? 1u : 0u;
                    int32_t prev_my = 70;
                    for (int i = 0; i < 144; i++) {
                        uint32_t s0 = ((uint32_t)i * pcm_nsmp) / 144u;
                        uint32_t s1 = ((uint32_t)(i + 1) * pcm_nsmp) / 144u;
                        if (s1 <= s0) s1 = s0 + 1u;
                        if (s1 > pcm_nsmp) s1 = pcm_nsmp;
                        uint32_t span = s1 - s0;
                        uint32_t step = (span > 48u) ? (span / 48u) : 1u;
                        int32_t smin = 32767, smax = -32768;
                        for (uint32_t s = s0; s < s1; s += step) {
                            int32_t sv;
                            if (is16) {
                                uint32_t bo = s << 1;
                                sv = (int16_t)((uint16_t)pcm_data[bo] | ((uint16_t)pcm_data[bo + 1u] << 8));
                            } else {
                                sv = ((int32_t)(int8_t)pcm_data[s]) << 8;
                            }
                            if (sv < smin) smin = sv;
                            if (sv > smax) smax = sv;
                        }
                        int32_t y_hi = clamp(70 - (smax * 36) / 32768, 32, 108);
                        int32_t y_lo = clamp(70 - (smin * 36) / 32768, 32, 108);
                        int32_t mid_y = (y_hi + y_lo) >> 1;
                        if (y_lo > y_hi) {
                            cv_line(12 + i, y_hi - y_ofs, 12 + i, y_lo - y_ofs, acc);
                        } else if (i > 0) {
                            cv_line(11 + i, prev_my - y_ofs, 12 + i, mid_y - y_ofs, acc);
                        }
                        prev_my = mid_y;
                    }
                    /* Draw loop-start marker if loop is enabled */
                    if ((pcm_flags & 1u) && pcm_lstart >= pcm_start && pcm_lstart < pcm_lend) {
                        uint32_t ls_smp = (pcm_lstart - pcm_start) >> is16;
                        int32_t lx = 12 + (int32_t)((ls_smp * 144u) / pcm_nsmp);
                        for (int32_t dy = 31; dy < 108; dy += 5)
                            cv_rect(lx, dy - y_ofs, 1, 3, C_AMBER);
                    }
                } else if (strip == 0) {
                    cv_text(44, 56, &FONT_T, "NO PCM DATA", C_DIM);
                }
            } else {
                uint32_t rng = 0xACE11234u;
                int32_t px0 = 12, py0 = 70;
                for (int i = 0; i < 144; i++) {
                    int cyc_i = i % 72;
                    float t = (float)cyc_i / 72.0f;
                    float ph = t * 6.2831853f;
                    float v = 0.0f;
                    switch (p[0]) {
                    case 240u: v = fm_sinf(ph); break;
                    case 241u: v = (cyc_i < 36) ? fm_sinf(ph) : 0.0f; break;
                    case 242u: v = (cyc_i < 36) ? fm_sinf(ph) : -fm_sinf(ph); break;
                    case 243u: v = ((cyc_i % 36) < 18) ? fm_sinf((float)(cyc_i % 36) / 72.0f * 6.2831853f) : 0.0f; break;
                    case 244u: v = (cyc_i < 36) ? fm_sinf(ph * 2.0f) : 0.0f; break;
                    case 245u: v = (cyc_i < 36) ? (fm_sinf(ph * 2.0f) >= 0.0f ? fm_sinf(ph * 2.0f) : -fm_sinf(ph * 2.0f)) : 0.0f; break;
                    case 246u: {
                        float u = (cyc_i < 36) ? (1.0f - t * 2.0f) : (t * 2.0f - 1.0f);
                        v = (cyc_i < 36) ? (u * u) : -(u * u);
                        break;
                    }
                    case 247u: v = (cyc_i < 36) ? 0.9f : -0.9f; break;
                    case 248u: v = (cyc_i < 18) ? 0.9f : -0.9f; break;
                    case 249u: v = (cyc_i < 9)  ? 0.9f : -0.9f; break;
                    case 250u: v = (cyc_i < 18) ? (t * 4.0f) : (cyc_i < 54) ? (2.0f - t * 4.0f) : (t * 4.0f - 4.0f); break;
                    case 251u: v = t * 2.0f - 1.0f; break;
                    case 252u: {
                        int st = (cyc_i * 32) / 72;
                        int lv = (st < 16) ? (15 - st) : (st - 16);
                        v = ((float)lv - 7.5f) / 7.5f;
                        break;
                    }
                    case 253u: v = (cyc_i < 5) ? 0.9f : -0.9f; break;
                    case 254u:
                    case 255u: {
                        rng ^= rng << 13; rng ^= rng >> 17; rng ^= rng << 5;
                        if (p[0] == 254u && (i & 3) != 0) v = (float)(70 - py0) / 34.0f;
                        else v = (float)((int32_t)(rng >> 24) - 128) / 128.0f;
                        break;
                    }
                    default: break;
                    }
                    int32_t py = clamp(70 - (int32_t)(v * 34.0f), 32, 108);
                    if (i > 0) cv_line(px0, py0 - y_ofs, 12 + i, py - y_ofs, acc);
                    px0 = 12 + i; py0 = py;
                }
            }
            cv_blit(0, strip == 0 ? 28 : 102);
        }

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
        ui_draw_knobs(k, "ALGO:", BTABS, 2, g_ui.bank_osc, acc);
    } else if (g_ui.sub_edit == 1u) {
        /* 2/3 FILTER */
        static const char *const MODES[5] = {"OFF", "LP", "BP", "HP", "NT"};
        uint16_t cut = (uint16_t)p[2] | ((uint16_t)p[3] << 8);
        /* True 2nd-order SVF magnitude response curve across both strips (virtual y = 48..136)
         * Passband = 86 (0 dB), Peak max = 50 (+15 dB), Floor = 134 (-24 dB). */
        int32_t cx = 18 + ((int32_t)cut * 204) / 32767;
        float q = 0.707f + ((float)p[6] / 127.0f) * 5.5f;
        float inv_q = 1.0f / q;
        uint8_t fm = p[4] % 5u;

        for (int strip = 0; strip < 2; strip++) {
            int32_t y_ofs = strip * 74;
            cv_begin(240, 74, C_BG_DARK);
            if (strip == 0) {
                ui_draw_subtabs("SEL:", etabs, n_etabs, cur_etab, acc);
                for (int i = 0; i < 5; i++)
                    cv_pill(8 + i * 45, 26, 42, 15, &FONT_T, MODES[i], fm == (uint8_t)i ? C_AMBER : C_PANEL,
                            fm == (uint8_t)i ? C_BLACK : C_GRAY);
                cv_rect(8, 46, 224, 28, C_PANEL);
                cv_rect(8, 46, 224, 1, C_LINE);
                cv_rect(cx, 48, 1, 26, C_LINE);
            } else {
                cv_rect(8, 0, 224, 66, C_PANEL);
                cv_rect(8, 65, 224, 1, C_LINE);
                cv_rect(cx, 0, 1, 64, C_LINE);
                cv_rect(10, 86 - 74, 220, 1, C_LINE); /* 0 dB reference line */
            }
            if (fm == 0u) {
                if (strip == 1) cv_line(12, 86 - 74, 228, 86 - 74, C_GRAY);
            } else {
                int32_t px0 = 12, py0 = 86;
                for (int32_t x = 12; x <= 228; x += 2) {
                    float oct = (float)(x - cx) / 28.0f;
                    float r = fm_exp2f(oct);
                    float r2 = r * r;
                    float a = 1.0f - r2;
                    float b_q = inv_q * r;
                    float den2 = a * a + b_q * b_q;
                    float num2 = (fm == 1u) ? 1.0f :
                                 (fm == 2u) ? (b_q * b_q) :
                                 (fm == 3u) ? (r2 * r2) : (a * a);
                    float mag2 = num2 / (den2 + 1e-6f);
                    /* Approximate log2(mag) for dB-like vertical axis */
                    float py_f;
                    if (mag2 <= 0.004f) {
                        py_f = 134.0f;
                    } else {
                        /* Fast bit-level log2(mag2) */
                        union { float f; uint32_t u; } u;
                        u.f = mag2;
                        float lg2 = (float)((int32_t)(u.u >> 23) - 127) +
                                    (float)(u.u & 0x7FFFFFu) / 8388608.0f;
                        /* 0 dB (lg2=0) -> y=86; +6 dB (lg2=2) -> -12px; -24 dB (lg2=-8) -> +48px */
                        py_f = 86.0f - lg2 * 6.0f;
                    }
                    int32_t py = clamp((int32_t)py_f, 49, 134);
                    if (x > 12) cv_line(px0, py0 - y_ofs, x, py - y_ofs, acc);
                    px0 = x; py0 = py;
                }
            }
            if (strip == 1) {
                cv_text(14, 52, &FONT_T, "100", C_DIM);
                cv_text(112, 52, &FONT_T, "1k", C_DIM);
                cv_text(196, 52, &FONT_T, "10k", C_DIM);
            }
            cv_blit(0, strip == 0 ? 28 : 102);
        }

        k[0].label = "MODE"; fmt_cat(k[0].val, MODES[p[4] % 5u]); k[0].pct = (p[4] * 100) / 4;
        k[1].label = "CUTOFF"; fmt_u(k[1].val, cut >> 8); k[1].pct = ((int32_t)cut * 100) / 32767;
        k[2].label = "RESO"; fmt_u(k[2].val, p[6]); k[2].pct = (p[6] * 100) / 127;
        k[3].label = "KEYTRK"; fmt_s(k[3].val, (int8_t)p[5]); k[3].pct = ((int8_t)p[5] * 100) / 127; k[3].bipolar = 1;
        k[g_ui.last_knob & 3u].active = 1;
        ui_draw_knobs(k, NULL, NULL, 0, 0, acc);
    } else {
        /* 3/3 FM LINK — full-height MOD -> CAR diagram matching mockup */
        static const char *const ROM_N[16] = {
            "SINE", "HALF-SIN", "ABS-SIN", "QTR-SIN",
            "ALT-SIN", "CAMEL", "LOG-SAW", "SQR 50%",
            "PLS 25%", "PLS 12%", "TRI", "SAW",
            "NES TRI", "PLS 6%", "METAL", "NOISE"
        };
        static const char *const FMODES[5] = {"OFF", "LP", "BP", "HP", "NT"};
        tsc_patch_meta_t *m = tsc_cur_meta();
        const char *m_wn = (g_bank.mod[0] >= 240u) ? ROM_N[g_bank.mod[0] - 240u] : "USER PCM";
        const char *c_wn = (g_bank.car[0] >= 240u) ? ROM_N[g_bank.car[0] - 240u] : "USER PCM";

        cv_begin(240, 74, C_BG_DARK);
        ui_draw_subtabs("SEL:", etabs, n_etabs, cur_etab, acc);
        /* Top half of MOD & CAR boxes (virtual y = 30..98) */
        cv_rect(10, 30, 92, 44, C_CARD);
        cv_rect(10, 30, 92, 1, m->fm_link ? C_AMBER : C_LINE);
        cv_rect(10, 30, 1, 44, m->fm_link ? C_AMBER : C_LINE);
        cv_rect(101, 30, 1, 44, m->fm_link ? C_AMBER : C_LINE);
        cv_pill(14, 35, 34, 13, &FONT_T, "MOD", m->fm_link ? C_AMBER : C_PANEL, m->fm_link ? C_BLACK : C_DIM);
        cv_text(52, 36, &FONT_T, g_bank.edit_mod ? "EDIT" : "V n-1", g_bank.edit_mod ? C_AMBER : C_GRAY);
        cv_text(14, 54, &FONT_XS, m_wn, m->fm_link ? C_WHITE : C_DIM);

        cv_rect(104, 62, 28, 2, m->fm_link ? C_AMBER : C_LINE);
        cv_text(109, 48, &FONT_T, "PM", m->fm_link ? C_AMBER : C_DIM);

        cv_rect(136, 30, 94, 44, C_CARD);
        cv_rect(136, 30, 94, 1, !g_bank.edit_mod ? C_HI : C_LINE);
        cv_rect(136, 30, 1, 44, !g_bank.edit_mod ? C_HI : C_LINE);
        cv_rect(229, 30, 1, 44, !g_bank.edit_mod ? C_HI : C_LINE);
        cv_pill(140, 35, 34, 13, &FONT_T, "CAR", C_HI, C_BLACK);
        cv_text(178, 36, &FONT_T, !g_bank.edit_mod ? "EDIT" : "V n", !g_bank.edit_mod ? C_HI : C_GRAY);
        cv_text(140, 54, &FONT_XS, c_wn, C_WHITE);
        cv_blit(0, 28);

        cv_begin(240, 74, C_BG_DARK);
        /* Bottom half of MOD & CAR boxes (y = 0..24) */
        cv_rect(10, 0, 92, 24, C_CARD);
        cv_rect(10, 23, 92, 1, m->fm_link ? C_AMBER : C_LINE);
        cv_rect(10, 0, 1, 24, m->fm_link ? C_AMBER : C_LINE);
        cv_rect(101, 0, 1, 24, m->fm_link ? C_AMBER : C_LINE);
        b[0] = 0; fmt_s(b, m->fm_ratio); fmt_cat(b, "st LVL ");
        { char lb[6]; fmt_u(lb, g_bank.mod[1]); fmt_cat(b, lb); }
        cv_text(14, 6, &FONT_T, b, m->fm_link ? C_AMBER : C_DIM);

        cv_rect(136, 0, 94, 24, C_CARD);
        cv_rect(136, 23, 94, 1, !g_bank.edit_mod ? C_HI : C_LINE);
        cv_rect(136, 0, 1, 24, !g_bank.edit_mod ? C_HI : C_LINE);
        cv_rect(229, 0, 1, 24, !g_bank.edit_mod ? C_HI : C_LINE);
        b[0] = 0; fmt_cat(b, FMODES[g_bank.car[4] % 5u]); fmt_cat(b, " OUT");
        cv_text(140, 6, &FONT_T, b, C_HI);

        cv_rect(10, 34, 220, 32, C_PANEL);
        {
            char fl[32], nb3[8];
            uint32_t notes = m->fm_link ? (uint32_t)ch_reserve[kbd_ch] / 2u : (uint32_t)ch_reserve[kbd_ch];
            fl[0] = 0; fmt_cat(fl, m->fm_link ? "FM LINK ACTIVE (" : "FM LINK OFF (");
            fmt_u(nb3, notes); fmt_cat(fl, nb3); fmt_cat(fl, " POLY)");
            cv_text(16, 38, &FONT_XS, fl, C_WHITE);
        }
        cv_text(16, 52, &FONT_T, "SEL CYCLES CAR/MOD | K2 TARGET", C_HI);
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
    ui_draw_header(sc, "ENV", op ? NULL : tsc_cur_meta()->name, acc, op);

    static const char *const ETABS[3] = {"EG1", "EG2", "EG3"};
    static const char *const ETABS_FM[6] = {"C1", "C2", "C3", "M1", "M2", "M3"};
    int fm = tsc_cur_meta()->fm_link ? 1 : 0;
    const char *const *env_tabs = fm ? ETABS_FM : ETABS;
    int n_env_tabs = fm ? 6 : 3;
    int cur_env_tab = fm ? ((g_bank.edit_mod ? 3 : 0) + (int)g_ui.sub_env) : (int)g_ui.sub_env;
    /* Compute 5-stage EG curve across full 86px panel (virtual y = 30..112, x = 14..224) */
    int32_t w0 = 8 + (int32_t)eg[0];
    int32_t w1 = 8 + (int32_t)eg[1];
    int32_t w2 = 8 + (int32_t)eg[2];
    int32_t w3 = 16 + (int32_t)eg[3]; /* sustain/slope segment */
    int32_t w4 = 8 + (int32_t)eg[4];
    int32_t wsum = w0 + w1 + w2 + w3 + w4;
    int32_t x0 = 14;
    int32_t x1 = x0 + (w0 * 210) / wsum;
    int32_t x2 = x1 + (w1 * 210) / wsum;
    int32_t x3 = x2 + (w2 * 210) / wsum;
    int32_t x4 = x3 + (w3 * 210) / wsum;
    int32_t x5 = 224;
    int32_t y0 = 110 - (int32_t)((eg[5] * 78u) / 127u);
    int32_t y1 = 110 - (int32_t)((eg[6] * 78u) / 127u);
    int32_t y2 = 110 - (int32_t)((eg[7] * 78u) / 127u);
    int32_t y3 = 110 - (int32_t)((eg[8] * 78u) / 127u);
    int32_t y4 = 110 - (int32_t)((eg[9] * 78u) / 127u);

    for (int strip = 0; strip < 2; strip++) {
        int32_t y_ofs = strip * 74;
        cv_begin(240, 74, C_BG_DARK);
        if (strip == 0) {
            ui_draw_subtabs("SEL:", env_tabs, n_env_tabs, cur_env_tab, acc);
            cv_rect(8, 26, 224, 48, C_PANEL);
            cv_rect(8, 26, 224, 1, op == 2 ? C_AMBER : C_LINE);
            cv_rect(8, 26, 1, 48, C_LINE);
            cv_rect(231, 26, 1, 48, C_LINE);
            for (int dy = 30; dy < 74; dy += 6) cv_rect(x4, dy, 1, 3, C_DIM);
            cv_text(x4 - 22, 29, &FONT_T, "OFF", C_DIM);
        } else {
            cv_rect(8, 0, 224, 42, C_PANEL);
            cv_rect(8, 41, 224, 1, op == 2 ? C_AMBER : C_LINE);
            cv_rect(8, 0, 1, 42, C_LINE);
            cv_rect(231, 0, 1, 42, C_LINE);
            for (int dy = 2; dy < 38; dy += 6) cv_rect(x4, dy, 1, 3, C_DIM);
        }
        cv_line(x0, y0 - y_ofs, x1, y1 - y_ofs, C_WHITE);
        cv_line(x1, y1 - y_ofs, x2, y2 - y_ofs, acc);
        cv_line(x2, y2 - y_ofs, x3, y3 - y_ofs, acc);
        cv_line(x3, y3 - y_ofs, x4, y3 - y_ofs, C_AMBER);
        cv_line(x4, y3 - y_ofs, x5, y4 - y_ofs, C_GRAY);
        /* Vertex markers + L1/L2/SUS labels */
        cv_rect(x1 - 1, y1 - y_ofs - 1, 3, 3, C_WHITE);
        cv_rect(x2 - 1, y2 - y_ofs - 1, 3, 3, acc);
        cv_rect(x3 - 1, y3 - y_ofs - 1, 3, 3, C_AMBER);
        cv_rect(x4 - 1, y3 - y_ofs - 1, 3, 3, C_AMBER);
        if ((y1 - y_ofs) >= 28 && (y1 - y_ofs) <= 62) cv_text(x1 + 3, y1 - y_ofs - 2, &FONT_T, "L1", C_GRAY);
        if ((y2 - y_ofs) >= 2 && (y2 - y_ofs) <= 62)  cv_text(x2 + 3, y2 - y_ofs - 9, &FONT_T, "L2", C_GRAY);
        if ((y3 - y_ofs) >= 2 && (y3 - y_ofs) <= 62)  cv_text((x3 + x4) / 2 - 8, y3 - y_ofs - 12, &FONT_T, "SUS", C_AMBER);
        if (strip == 1) {
            char b[40]; b[0] = 0;
            fmt_cat(b, "T:");
            for (int i = 0; i < 5; i++) { char t[6]; fmt_cat(b, " "); fmt_u(t, eg[i]); fmt_cat(b, t); }
            cv_text(12, 50, &FONT_T, b, C_WHITE);
            b[0] = 0; fmt_cat(b, "L:");
            for (int i = 5; i < 10; i++) { char t[6]; fmt_cat(b, " "); fmt_u(t, eg[i]); fmt_cat(b, t); }
            fmt_cat(b, "  KS:"); { char t[6]; fmt_u(t, eg[10]); fmt_cat(b, t); }
            cv_text(12, 62, &FONT_T, b, C_GRAY);
        }
        cv_blit(0, strip == 0 ? 28 : 102);
    }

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
    ui_draw_knobs(k, "ALGO:", BTABS, 3, g_ui.bank_env, acc);
}

static void ui_render_lfo(void)
{
    char sc[8];
    uint16_t acc = ui_edit_accent();
    int op = ui_op_mode();
    uint8_t *p = tsc_active_patch_buf();
    ui_patch_scope(sc);
    ui_draw_header(sc, "LFO", op ? NULL : tsc_cur_meta()->name, acc, op);

    static const char *const STABS[2] = {"LFO", "MOD SLOTS (8)"};
    ui_knob_t k[4]; tsc_zero(k, sizeof k);

    if (g_ui.sub_lfo == 0u) {
        static const char *const WF[6] = {"SINE", "TRI", "SAW+", "SAW-", "SQR", "S&H"};
        static const int8_t SIN16[17] = {0,10,18,24,26,24,18,10,0,-10,-18,-24,-26,-24,-18,-10,0};
        static const int8_t SH8[8] = {20,-16,26,-6,-22,14,8,-18};
        uint8_t wf = (p[11] & 7u) % 6u;
        int32_t cyc = 1 + (int32_t)p[12] / 48; /* 1..3 cycles by RATE */

        for (int strip = 0; strip < 2; strip++) {
            int32_t y_ofs = strip * 74;
            cv_begin(240, 74, C_BG_DARK);
            if (strip == 0) {
                ui_draw_subtabs("SEL:", STABS, 2, 0, acc);
                /* Top half of 74px-tall LFO waveform box (virtual y = 28..102, center = 65) */
                cv_rect(8, 28, 148, 46, C_PANEL);
                cv_rect(8, 28, 148, 1, C_LINE);
                cv_rect(8, 28, 1, 46, C_LINE);
                cv_rect(155, 28, 1, 46, C_LINE);
                cv_rect(9, 65, 146, 1, C_LINE);
                for (int i = 0; i < 4; i++) {
                    int32_t ry = 27 + i * 12;
                    if (wf == (uint8_t)i) cv_rect(162, ry, 70, 11, acc);
                    cv_text(166, ry, &FONT_T, WF[i], wf == (uint8_t)i ? C_BLACK : C_GRAY);
                }
            } else {
                cv_rect(8, 0, 148, 28, C_PANEL);
                cv_rect(8, 27, 148, 1, C_LINE);
                cv_rect(8, 0, 1, 28, C_LINE);
                cv_rect(155, 0, 1, 28, C_LINE);
                for (int i = 4; i < 6; i++) {
                    int32_t ry = 1 + (i - 4) * 12;
                    if (wf == (uint8_t)i) cv_rect(162, ry, 70, 11, acc);
                    cv_text(166, ry, &FONT_T, WF[i], wf == (uint8_t)i ? C_BLACK : C_GRAY);
                }
                cv_rect(8, 36, 224, 30, C_PANEL);
                char b[32], nb[8];
                b[0] = 0; fmt_cat(b, "RATE: "); fmt_u(nb, p[12]); fmt_cat(b, nb);
                cv_text(14, 40, &FONT_XS, b, C_WHITE);
                b[0] = 0; fmt_cat(b, "PITCH: "); fmt_u(nb, p[13]); fmt_cat(b, nb);
                cv_text(122, 40, &FONT_XS, b, acc);
                b[0] = 0; fmt_cat(b, "AMP: "); fmt_u(nb, p[14]); fmt_cat(b, nb);
                cv_text(14, 54, &FONT_T, b, C_GRAY);
                b[0] = 0; fmt_cat(b, "CUT: "); fmt_u(nb, p[15]); fmt_cat(b, nb);
                cv_text(122, 54, &FONT_T, b, C_GRAY);
            }
            int32_t px0 = 14, py0 = 65;
            for (int32_t i = 0; i <= 134; i += 2) {
                int32_t ph = ((i * cyc * 64) / 134) & 63;
                int32_t v = 0;
                if (wf == 0u)      v = SIN16[ph >> 2];
                else if (wf == 1u) v = (ph < 16) ? (ph * 26 / 16) : (ph < 48) ? ((32 - ph) * 26 / 16) : ((ph - 64) * 26 / 16);
                else if (wf == 2u) v = (ph * 52 / 64) - 26;
                else if (wf == 3u) v = 26 - (ph * 52 / 64);
                else if (wf == 4u) v = (ph < 32) ? 24 : -24;
                else               v = SH8[((i * cyc * 4) / 134) & 7];
                int32_t py = clamp(65 - v, 32, 98);
                if (i > 0) cv_line(px0, py0 - y_ofs, 14 + i, py - y_ofs, acc);
                px0 = 14 + i; py0 = py;
            }
            cv_blit(0, strip == 0 ? 28 : 102);
        }

        static const char *const BTABS[2] = {"WAVE / DEP", "CUT / SYNC"};
        if (g_ui.bank_lfo == 0u) {
            k[0].label = "WAVE"; fmt_cat(k[0].val, WF[wf]); k[0].pct = (wf * 100) / 5;
            k[1].label = "RATE"; fmt_u(k[1].val, p[12]); k[1].pct = (p[12] * 100) / 127;
            k[2].label = "PITCH"; fmt_u(k[2].val, p[13]); k[2].pct = (p[13] * 100) / 127;
            k[3].label = "AMP"; fmt_u(k[3].val, p[14]); k[3].pct = (p[14] * 100) / 127;
        } else {
            uint8_t sync = (p[11] >> 3) & 1u;
            k[0].label = "CUTOFF"; fmt_u(k[0].val, p[15]); k[0].pct = (p[15] * 100) / 127;
            k[1].label = "SYNC"; fmt_cat(k[1].val, sync ? "ON" : "OFF"); k[1].pct = sync ? 100 : 0;
            k[2].label = ""; k[3].label = "";
        }
        k[g_ui.last_knob & 3u].active = 1;
        ui_draw_knobs(k, "ALGO:", BTABS, 2, g_ui.bank_lfo, acc);
    } else {
        static const char *const DST[9] = {"NONE","VOL","PITCH","CUTOFF","RESO","PAN","SEND","LFO RT","LFO AM"};
        static const char *const SRC[3] = {"EG1", "EG2", "EG3"};
        uint8_t s0 = g_ui.mod_slot_sel < 4u ? 0u : 2u;

        cv_begin(240, 74, C_BG_DARK);
        ui_draw_subtabs("SEL:", STABS, 2, 1, acc);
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
        for (int i = 2; i < 6; i++) {
            uint8_t idx = s0 + (uint8_t)i;
            if (idx >= 8u) break;
            uint8_t b0 = p[49u + idx * 2u]; int8_t dep = (int8_t)p[50u + idx * 2u];
            uint8_t eg = (b0 >> 6) & 3u, dst = b0 & 0x3Fu;
            int32_t ry = 1 + (i - 2) * 18;
            int sel = (idx == g_ui.mod_slot_sel);
            cv_rect(8, ry, 224, 17, sel ? C_CARD : C_BG_DARK);
            if (sel) cv_rect(8, ry, 3, 17, acc);
            char nb[8]; fmt_u(nb, idx + 1u);
            cv_text(16, ry + 1, &FONT_XS, nb, sel ? C_WHITE : C_DIM);
            cv_text(32, ry + 1, &FONT_XS, dst ? SRC[eg % 3u] : "---", sel ? C_AMBER : C_GRAY);
            cv_text(68, ry + 1, &FONT_XS, "->", C_DIM);
            cv_text(86, ry + 1, &FONT_XS, DST[dst < 9u ? dst : 0u], sel ? C_WHITE : C_GRAY);
            fmt_s(nb, dep);
            cv_text(226 - text_w(&FONT_XS, nb), ry + 1, &FONT_XS, nb, sel ? acc : C_GRAY);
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
    /* Full-height FDN impulse plot across both strips (virtual y = 26..110, max bar h = 84px) */
    int32_t pd_x = 28 + (int32_t)((g_bank.rev_predly * 48u) / 100u);
    int32_t peak_h = (int32_t)((g_bank.rev_level * 84u) / 127u);
    int32_t tail_bars = 6 + (int32_t)((g_bank.rev_time * 30u) / 127u); /* 6..36 bars */

    cv_begin(240, 74, C_BG_DARK);
    cv_rect(8, 8, 224, 66, C_PANEL);
    cv_rect(8, 8, 224, 1, C_LINE);
    cv_rect(22, 26, 3, 48, C_WHITE);
    cv_text(16, 10, &FONT_T, "DRY", C_WHITE);
    {
        char fb[20], nb[8];
        fb[0] = 0; fmt_cat(fb, "DAMP "); fmt_u(nb, (uint32_t)((g_bank.rev_damp * 100u) / 127u)); fmt_cat(fb, nb); fmt_cat(fb, "%");
        cv_text(156, 12, &FONT_T, "8-LINE FDN", C_HI);
        cv_text(156, 24, &FONT_T, fb, C_GRAY);
    }
    for (int i = 0; i < tail_bars; i++) {
        int32_t decay = ((tail_bars - i) * (tail_bars - i) * 256) / (tail_bars * tail_bars);
        int32_t damp_att = 256 - (int32_t)((g_bank.rev_damp * (uint32_t)i * 140u) / (127u * (uint32_t)tail_bars));
        int32_t bh = (peak_h * decay) / 256;
        bh = (bh * clamp(damp_att, 64, 256)) / 256;
        int32_t top_y = 110 - clamp(bh, 0, 84);
        int32_t bx = pd_x + i * 4;
        if (bx < 224 && top_y < 74) {
            uint16_t col = (i < tail_bars / 3) ? C_HI : (g_bank.rev_damp > 80u ? C_DIM : C_PURPLE);
            cv_rect(bx, top_y, 2, 74 - top_y, col);
        }
    }
    cv_blit(0, 28);

    cv_begin(240, 74, C_BG_DARK);
    cv_rect(8, 0, 224, 40, C_PANEL);
    cv_rect(8, 39, 224, 1, C_LINE);
    cv_rect(22, 0, 3, 36, C_WHITE);
    {
        char pb[12]; fmt_u(pb, g_bank.rev_predly); fmt_cat(pb, "ms");
        cv_text(28, 26, &FONT_T, pb, C_AMBER);
    }
    for (int i = 0; i < tail_bars; i++) {
        int32_t decay = ((tail_bars - i) * (tail_bars - i) * 256) / (tail_bars * tail_bars);
        int32_t damp_att = 256 - (int32_t)((g_bank.rev_damp * (uint32_t)i * 140u) / (127u * (uint32_t)tail_bars));
        int32_t bh = (peak_h * decay) / 256;
        bh = (bh * clamp(damp_att, 64, 256)) / 256;
        int32_t top_y = 110 - clamp(bh, 0, 84);
        int32_t bx = pd_x + i * 4;
        if (bx < 224 && bh > 0) {
            int32_t lo_y = (top_y > 74) ? (top_y - 74) : 0;
            uint16_t col = (i < tail_bars / 3) ? C_HI : (g_bank.rev_damp > 80u ? C_DIM : C_PURPLE);
            cv_rect(bx, lo_y, 2, 36 - lo_y, col);
        }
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
    uint32_t tot = tsc_rot_total();
    uint32_t pos = tsc_rot_pos();
    char rt[16], nb_tot[8];
    rt[0] = g_bank.cur_bank ? 'U' : 'B';
    fmt_u2(rt + 1, g_bank.cur_slot);
    fmt_cat(rt, " / "); fmt_u(nb_tot, tot); fmt_cat(rt, nb_tot);
    ui_draw_header("SEL", "PATCHES", rt, g_bank.cur_bank ? C_GREEN : C_HI, 0);

    uint32_t top = (pos >= 2u) ? (pos - 2u) : 0u;
    if (tot > 6u && top > tot - 6u) top = tot - 6u;
    if (tot <= 6u) top = 0u;

    for (int half = 0; half < 2; half++) {
        cv_begin(240, 74, C_BG_DARK);
        for (int r = 0; r < 3; r++) {
            uint32_t row = top + (uint32_t)(half * 3 + r);
            if (row >= tot) break;
            int is_usr = (row >= TSC_NBUILTIN);
            uint8_t sl = is_usr ? (uint8_t)(row - TSC_NBUILTIN) : (uint8_t)row;
            const tsc_patch_meta_t *pm = is_usr ? &g_bank.meta[sl] : &g_builtin_meta[sl];
            int sel = (row == pos);
            int32_t ry = 4 + r * 23;
            uint16_t bcol = is_usr ? C_GREEN : C_HI;
            cv_rect(6, ry, 222, 21, sel ? C_CARD : C_BG_DARK);
            if (sel) cv_rect(6, ry, 3, 21, bcol);
            char nb[6]; nb[0] = is_usr ? 'U' : 'B'; fmt_u2(nb + 1, sl);
            cv_text(13, ry + 3, &FONT_B, nb, sel ? bcol : C_DIM);
            char nm[16]; nm[0] = 0;
            fmt_cat(nm, pm->name);
            if (sel && g_bank.dirty) fmt_cat(nm, "*");
            cv_text(46, ry + 3, &FONT_B, nm, sel ? C_WHITE : C_GRAY);
            const char *tag = pm->fm_link ? "LINK" :
                              (pm->flags & 0x10u) ? "INIT" :
                              (pm->flags & 8u) ? "NOIS" :
                              (pm->flags & 4u) ? "PSG" :
                              (pm->flags & 2u) ? "PCM" : "ROM";
            uint16_t tc = pm->fm_link ? C_AMBER : (pm->flags & 0x10u) ? C_GRAY : bcol;
            cv_pill(188, ry + 4, 34, 13, &FONT_T, tag, sel ? tc : C_PANEL, sel ? C_BLACK : tc);
        }
        cv_blit(0, (uint32_t)(28 + half * 74));
    }

    ui_knob_t k[4]; tsc_zero(k, sizeof k);
    k[0].label = "PATCH"; k[0].val[0] = g_bank.cur_bank ? 'U' : 'B'; fmt_u2(k[0].val + 1, g_bank.cur_slot);
    k[0].pct = (tot > 1u) ? (int32_t)((pos * 100u) / (tot - 1u)) : 0;
    k[1].label = "BANK";  fmt_cat(k[1].val, g_bank.cur_bank ? "USER" : "ROM");
    k[2].label = ""; k[3].label = "";
    k[0].active = 1;
    ui_draw_knobs(k, NULL, NULL, 0, 0, g_bank.cur_bank ? C_GREEN : C_HI);
}

static void ui_render_save(void)
{
    char sc[8], b[24];
    uint8_t dbank = 0u, dslot = TSC_NBUILTIN_RO;
    const tsc_patch_meta_t *dm = tsc_save_target_meta(g_ui.save_slot, &dbank, &dslot);
    uint32_t max_t = tsc_save_target_count();
    ui_patch_scope(sc);
    ui_draw_header(sc, "SAVE", dbank ? "USB" : "INT", C_RED, 0);

    cv_begin(240, 74, C_BG_DARK);
    cv_rect(10, 8, 220, 66, C_CARD);
    cv_rect(10, 8, 220, 1, C_RED);
    cv_text(20, 14, &FONT_T,
            (g_bank.cur_bank == 0u && g_bank.cur_slot < TSC_NBUILTIN_RO)
                ? "B00-B05 LOCKED -> SAVE TO:"
                : (dbank ? "DESTINATION USB SLOT" : "DESTINATION BUILT-IN SLOT"),
            C_GRAY);
    b[0] = dbank ? 'U' : 'B'; fmt_u2(b + 1, dslot);
    cv_text(18, 32, &FONT_M, b, dbank ? C_GREEN : C_HI);
    const char *snm = dm->name;
    cv_text(64, 32, &FONT_M, snm, C_WHITE);
    /* Character edit cursor underline under g_ui.save_pos */
    {
        char pre[14];
        uint8_t pos = g_ui.save_pos < 11u ? g_ui.save_pos : 10u;
        for (uint8_t j = 0; j < pos; j++) pre[j] = snm[j] ? snm[j] : ' ';
        pre[pos] = 0;
        char cur_s[2] = { snm[pos] ? snm[pos] : ' ', 0 };
        int32_t cx = 64 + text_w(&FONT_M, pre);
        int32_t cw = text_w(&FONT_M, cur_s);
        if (cw < 8) cw = 10;
        cv_rect(cx, 58, cw, 2, C_AMBER);
    }
    cv_blit(0, 28);

    cv_begin(240, 74, C_BG_DARK);
    cv_rect(10, 0, 220, 28, C_CARD);
    cv_rect(10, 27, 220, 1, C_RED);
    cv_text(20, 8, &FONT_T, g_bank.dirty ? "UNSAVED EDITS READY TO STORE" : "NO CHANGES (SAVE COPY)", C_AMBER);
    cv_pill(10, 40, 104, 24, &FONT_B, "[SAVE] WRITE", C_RED, C_WHITE);
    cv_pill(126, 40, 104, 24, &FONT_B, "[HOME] CANCEL", C_PANEL, C_GRAY);
    cv_blit(0, 102);

    ui_knob_t k[4]; tsc_zero(k, sizeof k);
    k[0].label = "SLOT"; k[0].val[0] = dbank ? 'U' : 'B'; fmt_u2(k[0].val + 1, dslot);
    k[0].pct = (max_t > 1u) ? (int32_t)(((uint32_t)g_ui.save_slot * 100u) / (max_t - 1u)) : 0;
    k[1].label = "POS"; fmt_u(k[1].val, (uint32_t)g_ui.save_pos + 1u); fmt_cat(k[1].val, "/11"); k[1].pct = ((g_ui.save_pos + 1) * 100) / 11;
    k[2].label = "CHAR";
    {
        char ch = snm[g_ui.save_pos] ? snm[g_ui.save_pos] : ' ';
        k[2].val[0] = '\''; k[2].val[1] = ch; k[2].val[2] = '\''; k[2].val[3] = 0;
        k[2].pct = 50;
    }
    k[3].label = "REVERT"; fmt_cat(k[3].val, "K4>"); k[3].pct = 0;
    k[g_ui.last_knob & 3u].active = 1;
    ui_draw_knobs(k, NULL, NULL, 0, 0, C_RED);
}

static void ui_render_glo(void)
{
    static const char *const STABS[4] = {"ROUTE", "SYS", "USB", "HELP"};
    ui_knob_t k[4]; tsc_zero(k, sizeof k);

    if (g_ui.sub_glo == 0u) {
        ui_draw_header("GLOBAL", "GLO", "44.1kHz", C_GREEN, 0);
        cv_begin(240, 74, C_BG_DARK);
        ui_draw_subtabs("SEL:", STABS, 4, 0, C_GREEN);
        cv_text(8, 28, &FONT_T, "VOICE RESERVE (GS SYSEX)", C_GRAY);
        /* 16 physical voices, packed per MIDI channel; the keyboard channel's run highlighted */
        for (int i = 0; i < 16; i++) cv_rect(8 + i * 14, 42, 12, 16, C_PANEL);
        for (uint32_t ch = 0; ch < NMIDI; ch++) {
            if (ch_reserve[ch] == 0u) continue;
            uint16_t col = (ch == kbd_ch) ? (tsc_cur_meta()->fm_link ? C_AMBER : C_HI) : ((ch & 1u) ? C_DIM : C_GRAY);
            for (uint32_t i = 0; i < ch_reserve[ch]; i++)
                cv_rect(8 + (int)(ch_base[ch] + i) * 14, 42, 12, 16, col);
            char cb[4];
            fmt_u(cb, ch + 1u);
            cv_text(9 + (int)ch_base[ch] * 14, 44, &FONT_T, cb, C_BLACK);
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
        cv_text(184, 48, &FONT_T, b, plat_xruns() ? C_RED : C_GREEN);
        cv_blit(0, 102);

        static const char *const VC[3] = {"SOFT", "NORM", "HARD"};
        k[0].label = "KBD CH"; fmt_u(k[0].val, (uint32_t)kbd_ch + 1u); k[0].pct = ((int32_t)kbd_ch * 100) / 15;
        k[1].label = "POLY"; fmt_u(k[1].val, ch_reserve[kbd_ch]); fmt_cat(k[1].val, "v"); k[1].pct = (ch_reserve[kbd_ch] * 100) / 16;
        k[2].label = "VELO"; fmt_cat(k[2].val, VC[g_bank.velo_curve % 3u]); k[2].pct = (g_bank.velo_curve * 100) / 2;
        k[3].label = "THEME"; fmt_cat(k[3].val, PALETTES[g_bank.theme % NPALETTES].name); k[3].pct = (g_bank.theme * 100) / 4;
        k[g_ui.last_knob & 3u].active = 1;
        ui_draw_knobs(k, NULL, NULL, 0, 0, C_GREEN);
    } else if (g_ui.sub_glo == 1u) {
        /* 2/4 SYSTEM DIAGNOSTICS */
        ui_draw_header("GLOBAL", "SYS", "AC791N", C_GREEN, 0);
        char b[32], nb[12];
        cv_begin(240, 74, C_BG_DARK);
        ui_draw_subtabs("SEL:", STABS, 4, 1, C_GREEN);
        cv_rect(8, 28, 224, 46, C_PANEL);
        cv_text(14, 32, &FONT_T, "ENGINE: TSC-16 AUN PI32V2", C_WHITE);
        cv_text(14, 46, &FONT_T, "AUDIO: 44.1KHZ NATIVE  360MHZ", C_HI);
        b[0] = 0; fmt_cat(b, "ACTIVE: "); fmt_u(nb, active_voice_count); fmt_cat(b, nb); fmt_cat(b, "/16V");
        cv_text(14, 60, &FONT_T, b, C_GREEN);
        cv_blit(0, 28);

        cv_begin(240, 74, C_BG_DARK);
        cv_rect(8, 4, 224, 62, C_PANEL);
        b[0] = 0; fmt_cat(b, "CPU LOAD: "); fmt_u(nb, plat_cpu_pct()); fmt_cat(b, nb); fmt_cat(b, "%");
        cv_text(14, 10, &FONT_XS, b, plat_cpu_pct() > 80u ? C_RED : C_GREEN);
        b[0] = 0; fmt_cat(b, "XRUNS: "); fmt_u(nb, plat_xruns()); fmt_cat(b, nb);
        cv_text(140, 10, &FONT_XS, b, plat_xruns() ? C_RED : C_WHITE);
        cv_text(14, 30, &FONT_T, "FLASH BANK: 64 PATCHES + 256K PCM", C_GRAY);
        cv_text(14, 46, &FONT_T, "HOLD [SAVE] AT BOOT: C SAFE MODE", C_AMBER);
        cv_blit(0, 102);

        k[0].label = "THEME"; fmt_cat(k[0].val, PALETTES[g_bank.theme % NPALETTES].name); k[0].pct = (g_bank.theme * 100) / 4;
        k[1].label = ""; k[2].label = ""; k[3].label = "";
        k[0].active = 1;
        ui_draw_knobs(k, NULL, NULL, 0, 0, C_GREEN);
    } else if (g_ui.sub_glo == 2u) {
        /* 3/4 USB DISK MODE */
        ui_draw_header("GLOBAL", "USB DISK", "MSC", C_GREEN, 0);
        cv_begin(240, 74, C_BG_DARK);
        ui_draw_subtabs("SEL:", STABS, 4, 2, C_GREEN);
        cv_rect(10, 28, 220, 46, C_CARD);
        cv_rect(10, 28, 220, 1, C_GREEN);
        const char *st = !msc_active ? "OFF" :
                         (msc_state_last == PLAT_DISK_MOUNTED) ? "MOUNTED" :
                         (msc_state_last == PLAT_DISK_EJECTED) ? "EJECTED" : "WAITING";
        cv_pill(18, 36, 76, 15, &FONT_T, st, msc_active ? C_GREEN : C_PANEL, msc_active ? C_BLACK : C_GRAY);
        cv_text(102, 37, &FONT_XS, "TSC-16 DRIVE", C_WHITE);
        char b[32], nb[12];
        b[0] = 0;
        if (msc_active && msc_write_secs) {
            fmt_cat(b, "RX: "); fmt_u(nb, (uint32_t)msc_write_secs / 2u); fmt_cat(b, nb); fmt_cat(b, " KB WRITTEN");
            cv_text(18, 56, &FONT_XS, b, C_AMBER);
        } else if (msc_load_status == 1u) {
            fmt_cat(b, "FLASH: LOADED ("); fmt_u(nb, g_bank.pcm_used_bytes / 1024u); fmt_cat(b, nb); fmt_cat(b, " KB)");
            cv_text(18, 56, &FONT_XS, b, C_GREEN);
        } else if (msc_load_status == 2u) {
            cv_text(18, 56, &FONT_XS, "FLASH: BAD HEADER", C_RED);
        } else if (msc_load_status == 3u) {
            cv_text(18, 56, &FONT_XS, "FLASH: BAD SIZE", C_RED);
        } else if (msc_load_status == 4u) {
            cv_text(18, 56, &FONT_XS, "FLASH: CRC ERR", C_RED);
        } else if (msc_load_status == 5u) {
            cv_text(18, 56, &FONT_XS, "NO .BNK FILE FOUND", C_RED);
        } else {
            cv_text(18, 56, &FONT_XS, "FILE: TSC16.BNK (DEFAULT)", C_HI);
        }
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
        ui_draw_subtabs("SEL:", STABS, 4, 3, C_GREEN);
        if (g_ui.bank_help == 0u) {
            cv_text(8, 26, &FONT_T, "BUTTONS (SHORTCUTS)", C_HI);
            cv_rect(8, 38, 224, 36, C_PANEL);
            cv_text(12, 41, &FONT_T, "HOME  Root / Hold=Help", C_WHITE);
            cv_text(12, 53, &FONT_T, "EDIT  CAR/MOD/FILT/FM", C_GRAY);
            cv_text(12, 64, &FONT_T, "ENV   C1-3/M1-3  LFO Mod", C_GRAY);
        } else {
            cv_text(8, 26, &FONT_T, "FM LINK & SAFE MODE", C_AMBER);
            cv_rect(8, 38, 224, 36, C_PANEL);
            cv_text(12, 41, &FONT_T, "SEL/EDIT/ENV: CAR<->MOD", C_WHITE);
            cv_text(12, 53, &FONT_T, "Cyan=CAR   Amber=MOD", C_AMBER);
            cv_text(12, 64, &FONT_T, "Hold [SAVE] at boot = Safe", C_RED);
        }
        cv_blit(0, 28);

        cv_begin(240, 74, C_BG_DARK);
        if (g_ui.bank_help == 0u) {
            cv_text(8, 8, &FONT_T, "ENCODERS & EDIT BUFFER", C_AMBER);
            cv_rect(8, 20, 224, 44, C_PANEL);
            cv_text(12, 23, &FONT_T, "PRESET Patch   SEL Subpage", C_WHITE);
            cv_text(12, 35, &FONT_T, "ALGO Bank      K1-4 Params", C_WHITE);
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
        ui_draw_knobs(k, "ALGO:", HTABS, 2, g_ui.bank_help, C_GREEN);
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
