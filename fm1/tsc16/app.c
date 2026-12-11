/* TSC-16 Virtual Cartridge Expansion Sound Chip on M-VAVE FM-1
 *
 * Safety-first architecture:
 *   - Holding [SAVE] at power-on enters Pure-C Firmware Update Mode (`fw_safe_mode = 1`),
 *     which NEVER calls any Aun-generated code and keeps USB-MIDI SysEx OTA alive.
 *   - Combined with fm1-base's automatic 2-crash bootguard -> safe_main(), an Aun bug
 *     cannot lock out firmware updates.
 */
#ifdef PLAT_HOST
#include <string.h>
#endif
#include "fastmath.h"

#ifndef PLAT_HOST
#include "fm1_pi32v2.h"
#endif

static void tsc_zero(void *dst, uint32_t n)
{
    uint8_t *p = (uint8_t *)dst;
    for (uint32_t i = 0; i < n; i++) p[i] = 0u;
}

/* =========================================================================
 * Aun Sound Core Bridge (Real pi32v2 Aun on device; lightweight stub on host)
 * ========================================================================= */
#ifndef PLAT_HOST
PLAT_POOL static AunState tsc_ctx;
#define TSC_CTX (&tsc_ctx)
static inline void tsc_write_reg_locked(uint16_t off, uint8_t val)
{
    uint32_t f = plat_lock();
    PLAT_FAR(tsc_write_reg)(TSC_CTX, off, val);
    plat_unlock(f);
}
#define TSC_WRITE_REG(off, val) tsc_write_reg_locked((off), (val))
#else
typedef struct {
    uint8_t regs[512];
    uint8_t patch_table[64 * 65];
    uint8_t voice_active[16];
    uint16_t voice_pitch[16];
    uint8_t voice_vol[16];
    float phase[16];
    uint8_t data_tgt;
    uint32_t data_addr;
} HostTscStub;
static HostTscStub tsc_host;

static void aun_state_init(void *ctx) { (void)ctx; tsc_zero(&tsc_host, sizeof tsc_host); }
static void tsc_reset(void *ctx) { (void)ctx; tsc_zero(&tsc_host, sizeof tsc_host); }
static void tsc_write_reg(void *ctx, uint16_t off, uint8_t val)
{
    (void)ctx;
    if (off < 512u) tsc_host.regs[off] = val;
    if (off == 0x050u) tsc_host.data_addr = (tsc_host.data_addr & 0xFFFF00u) | val;
    else if (off == 0x051u) tsc_host.data_addr = (tsc_host.data_addr & 0xFF00FFu) | ((uint32_t)val << 8);
    else if (off == 0x052u) tsc_host.data_addr = (tsc_host.data_addr & 0x00FFFFu) | ((uint32_t)val << 16);
    else if (off == 0x053u) tsc_host.data_tgt = val;
    else if (off == 0x054u) {
        if (tsc_host.data_tgt == 2u && tsc_host.data_addr < sizeof(tsc_host.patch_table))
            tsc_host.patch_table[tsc_host.data_addr] = val;
        tsc_host.data_addr++;
    } else if (off >= 0x100u && off < 0x200u) {
        uint32_t v = (off - 0x100u) >> 4, r = (off - 0x100u) & 15u;
        if (r == 0u) tsc_host.voice_active[v] = (val & 0x80u) ? 1u : 0u;
        else if (r == 2u) tsc_host.voice_pitch[v] = (tsc_host.voice_pitch[v] & 0xFF00u) | val;
        else if (r == 3u) tsc_host.voice_pitch[v] = (tsc_host.voice_pitch[v] & 0x00FFu) | ((uint16_t)val << 8);
        else if (r == 4u) tsc_host.voice_vol[v] = val;
    }
}
static uint16_t tsc_voice_active_mask(void *ctx)
{
    uint16_t m = 0; (void)ctx;
    for (uint32_t i = 0; i < 16u; i++) if (tsc_host.voice_active[i]) m |= (uint16_t)(1u << i);
    return m;
}
static void tsc_render_block(void *ctx, int16_t *ol, int16_t *or_, int16_t *om)
{
    (void)ctx;
    for (uint32_t i = 0; i < 32u; i++) {
        float acc = 0.0f;
        for (uint32_t v = 0; v < 16u; v++) {
            if (!tsc_host.voice_active[v]) continue;
            float note = (float)tsc_host.voice_pitch[v] / 256.0f;
            float freq = 440.0f * fm_exp2f((note - 69.0f) / 12.0f);
            tsc_host.phase[v] += freq / 44100.0f;
            if (tsc_host.phase[v] >= 1.0f) tsc_host.phase[v] -= 1.0f;
            acc += fm_sinf(tsc_host.phase[v] * 6.2831853f) * ((float)tsc_host.voice_vol[v] / 127.0f) * 0.12f;
        }
        int32_t s = clamp((int32_t)(acc * 32767.0f), -32768, 32767);
        ol[i] = or_[i] = om[i] = (int16_t)s;
    }
}
static void *const tsc_ctx_ptr = &tsc_host;
#define TSC_CTX (tsc_ctx_ptr)
#define TSC_WRITE_REG(off, val) tsc_write_reg(TSC_CTX, (off), (val))
#endif

/* =========================================================================
 * Global Runtime State
 * ========================================================================= */
static volatile uint8_t fw_safe_mode;

#define MAX_VOICES 16u
static int8_t voice_note[MAX_VOICES];
static uint32_t voice_age[MAX_VOICES];
static uint32_t age_counter;
static int8_t octave_shift;
static uint8_t active_voice_count;
static int16_t scope_buf[256];
static volatile uint8_t scope_ready;
static uint32_t last_scope_ms;

#include "tsc_bank.h"
#include "tsc_ui.h"

static void tsc_upload_hw_patch(uint8_t hw_slot, const uint8_t p[65])
{
    uint32_t addr = (uint32_t)(hw_slot & 63u) * 65u;
    TSC_WRITE_REG(0x050u, (uint8_t)(addr & 0xFFu));
    TSC_WRITE_REG(0x051u, (uint8_t)((addr >> 8) & 0xFFu));
    TSC_WRITE_REG(0x052u, (uint8_t)((addr >> 16) & 0xFFu));
    TSC_WRITE_REG(0x053u, 2u); /* Patch Table */
    for (uint32_t i = 0; i < 65u; i++)
        TSC_WRITE_REG(0x054u, p[i]);
}

static void tsc_apply_reverb_regs(void)
{
    TSC_WRITE_REG(0x041u, g_bank.rev_level);
    TSC_WRITE_REG(0x042u, g_bank.rev_time);
    TSC_WRITE_REG(0x043u, g_bank.rev_damp);
    TSC_WRITE_REG(0x044u, g_bank.rev_predly);
}

static int16_t midi_bend_q8;

static void tsc_apply_perf_offsets(void)
{
    int32_t b = (int32_t)g_ui.perf_bend_st * 256 + (int32_t)midi_bend_q8;
    int16_t bend = (int16_t)clamp(b, -32768, 32767);
    for (uint32_t v = 0; v < MAX_VOICES; v++) {
        uint16_t base = (uint16_t)(0x100u + v * 16u);
        TSC_WRITE_REG(base + 5u, (uint8_t)g_ui.perf_pan_ofs);
        TSC_WRITE_REG(base + 6u, (uint8_t)g_ui.perf_cut_ofs);
        TSC_WRITE_REG(base + 7u, g_ui.perf_rev_snd);
        TSC_WRITE_REG(base + 8u, (uint8_t)(bend & 0xFF));
        TSC_WRITE_REG(base + 9u, (uint8_t)((bend >> 8) & 0xFF));
        TSC_WRITE_REG(base + 10u, (uint8_t)g_ui.perf_mod_whl);
        TSC_WRITE_REG(base + 11u, (uint8_t)g_ui.perf_lfo_spd);
    }
}

/* =========================================================================
 * Voice Allocator (Supports 1-OP and FM LINK adjacent pairs n-1 -> n)
 * ========================================================================= */
static uint8_t apply_velo_curve(uint8_t vel)
{
    if (vel == 0u) return 0u;
    if (g_bank.velo_curve == 0u) {
        /* SOFT: convex boost */
        int32_t inv = 127 - (int32_t)vel;
        return (uint8_t)clamp(127 - (inv * inv) / 127, 1, 127);
    }
    if (g_bank.velo_curve == 2u) {
        /* HARD: concave curve */
        return (uint8_t)clamp(((int32_t)vel * (int32_t)vel) / 127, 1, 127);
    }
    return vel;
}

static void synth_note_on(uint8_t note, uint8_t vel)
{
    tsc_patch_meta_t *m = tsc_cur_meta();
    vel = apply_velo_curve(vel);
    g_ui.last_note = note;
    g_ui.last_vel = vel;

    if (m->fm_link) {
        /* Allocate even/odd pair (mod = 2p, car = 2p+1) */
        uint32_t max_pairs = clamp((int32_t)g_bank.poly_limit, 1, 8);
        uint32_t best = 0u, best_age = 0xFFFFFFFFu;
        for (uint32_t p = 0; p < max_pairs; p++) {
            uint32_t car = p * 2u + 1u;
            if (voice_note[car] < 0) { best = p; break; }
            if (voice_age[car] < best_age) { best_age = voice_age[car]; best = p; }
        }
        uint32_t mod_v = best * 2u, car_v = mod_v + 1u;
        voice_note[mod_v] = (int8_t)note;
        voice_note[car_v] = (int8_t)note;
        voice_age[mod_v] = voice_age[car_v] = ++age_counter;

        int32_t mod_note = clamp((int32_t)note + (int32_t)m->fm_ratio, 0, 127);
        uint16_t mp = (uint16_t)((uint32_t)mod_note << 8);
        uint16_t cp = (uint16_t)((uint32_t)note << 8);
        uint16_t mb = (uint16_t)(0x100u + mod_v * 16u);
        uint16_t cb = (uint16_t)(0x100u + car_v * 16u);

        TSC_WRITE_REG(mb + 1u, 1u); /* Active modulator always lives in HW patch slot 1 */
        TSC_WRITE_REG(mb + 2u, (uint8_t)(mp & 0xFFu));
        TSC_WRITE_REG(mb + 3u, (uint8_t)(mp >> 8));
        TSC_WRITE_REG(mb + 4u, 127u);
        TSC_WRITE_REG(mb + 12u, 0u);

        TSC_WRITE_REG(cb + 1u, 0u); /* Active carrier always lives in HW patch slot 0 */
        TSC_WRITE_REG(cb + 2u, (uint8_t)(cp & 0xFFu));
        TSC_WRITE_REG(cb + 3u, (uint8_t)(cp >> 8));
        TSC_WRITE_REG(cb + 4u, vel);
        TSC_WRITE_REG(cb + 12u, 1u); /* LINK: voice n-1 modulates voice n */
        TSC_WRITE_REG(cb + 0u, 0x80u); /* Carrier KEY ON recursively triggers modulator */
    } else {
        uint32_t lim = clamp((int32_t)g_bank.poly_limit, 1, 16);
        uint32_t best = 0u, best_age = 0xFFFFFFFFu;
        for (uint32_t v = 0; v < lim; v++) {
            if (voice_note[v] < 0) { best = v; break; }
            if (voice_age[v] < best_age) { best_age = voice_age[v]; best = v; }
        }
        voice_note[best] = (int8_t)note;
        voice_age[best] = ++age_counter;
        uint16_t pitch = (uint16_t)((uint32_t)note << 8);
        uint16_t base = (uint16_t)(0x100u + best * 16u);
        TSC_WRITE_REG(base + 1u, 0u); /* Active carrier always lives in HW patch slot 0 */
        TSC_WRITE_REG(base + 2u, (uint8_t)(pitch & 0xFFu));
        TSC_WRITE_REG(base + 3u, (uint8_t)(pitch >> 8));
        TSC_WRITE_REG(base + 4u, vel);
        TSC_WRITE_REG(base + 12u, 0u);
        TSC_WRITE_REG(base + 0u, 0x80u);
    }
}

static void synth_note_off(uint8_t note)
{
    for (uint32_t v = 0; v < MAX_VOICES; v++) {
        if (voice_note[v] == (int8_t)note) {
            voice_note[v] = -1;
            TSC_WRITE_REG((uint16_t)(0x100u + v * 16u), 0x00u);
        }
    }
}

/* =========================================================================
 * Audio Render Callback (44.1 kHz, APP_BLOCK = 256 frames)
 * ========================================================================= */
static void poll_midi_in(void)
{
    uint32_t pkt;
    int port;
    while (plat_midi_in(&pkt, &port)) {
        uint8_t st = (uint8_t)((pkt >> 8) & 0xFFu);
        uint8_t d1 = (uint8_t)((pkt >> 16) & 0x7Fu);
        uint8_t d2 = (uint8_t)((pkt >> 24) & 0x7Fu);
        if (fw_safe_mode) continue;
        uint8_t ch = (uint8_t)((st & 0x0Fu) + 1u);
        if (g_bank.midi_ch != 0u && ch != g_bank.midi_ch) continue;
        if ((st & 0xF0u) == 0x90u && d2 > 0u) synth_note_on(d1, d2);
        else if ((st & 0xF0u) == 0x80u || (st & 0xF0u) == 0x90u) synth_note_off(d1);
        else if ((st & 0xF0u) == 0xB0u) {
            if (d1 == 1u) {
                g_ui.perf_mod_whl = d2;
                tsc_apply_perf_offsets();
                g_ui.dirty_screen = 1u;
            } else if (d1 == 120u || d1 == 123u) {
                app_panic();
            }
        } else if ((st & 0xF0u) == 0xC0u) {
            tsc_load_slot_to_edit(d1 & 63u);
            g_ui.dirty_screen = 1u;
        } else if ((st & 0xF0u) == 0xE0u) {
            int32_t pb = ((int32_t)d1 | ((int32_t)d2 << 7)) - 8192;
            midi_bend_q8 = (int16_t)((pb * 512) / 8192); /* +/- 2 semitones */
            tsc_apply_perf_offsets();
        }
    }
}

static PLAT_RAM_CODE void render_audio_ram(int32_t *lr, uint32_t n, int32_t gain)
{
    int16_t ol[32], or_[32], om[32];
    uint32_t done = 0u, sc_i = 0u;
    while (done < n) {
        uint32_t chunk = (n - done >= 32u) ? 32u : (n - done);
        tsc_render_block(TSC_CTX, ol, or_, om);
        for (uint32_t i = 0; i < chunk; i++) {
            lr[(done + i) * 2u] = ((int32_t)ol[i] * gain) >> 4;
            lr[(done + i) * 2u + 1u] = ((int32_t)or_[i] * gain) >> 4;
            if (sc_i < 256u) scope_buf[sc_i++] = om[i];
        }
        done += chunk;
    }
}

void app_render(int32_t *lr, uint32_t n, uint32_t master_q12)
{
    poll_midi_in();
    if (fw_safe_mode || msc_active) {
        for (uint32_t i = 0; i < n * 2u; i++) lr[i] = 0;
        return;
    }

    PLAT_FAR(render_audio_ram)(lr, n, (int32_t)master_q12);
    uint8_t cnt = 0u;
    for (uint32_t v = 0; v < MAX_VOICES; v++) if (voice_note[v] >= 0) cnt++;
    active_voice_count = cnt;
    scope_ready = 1u;
}

void app_panic(void)
{
    if (fw_safe_mode) return;
    for (uint32_t v = 0; v < MAX_VOICES; v++) {
        voice_note[v] = -1;
        TSC_WRITE_REG((uint16_t)(0x100u + v * 16u), 0x00u);
    }
}

/* =========================================================================
 * Boot Initialization (Checks [SAVE] BEFORE touching Aun!)
 * ========================================================================= */
void app_init(void)
{
    for (uint32_t v = 0; v < MAX_VOICES; v++) voice_note[v] = -1;
    tsc_zero(&g_ui, sizeof g_ui);
    g_ui.perf_rev_snd = 36u;

    /* Pure-C Safe Mode: hold [SAVE] at boot -> NEVER call Aun */
    if (plat_buttons() & (1u << B_SAVE)) {
        fw_safe_mode = 1u;
        return;
    }
    fw_safe_mode = 0u;

    aun_state_init(TSC_CTX);
    tsc_reset(TSC_CTX);
    TSC_WRITE_REG(0x040u, 127u); /* MASTER_VOL */

    tsc_bank_init_defaults();
    if (!tsc_try_load_bank_from_flash()) {
        tsc_load_preset(0u, 1u); /* Boot on Built-in B01 FM BASS */
    }
    tsc_apply_reverb_regs();
    tsc_apply_perf_offsets();
}

/* =========================================================================
 * Safe Mode Screen & Main Input / UI Controller
 * ========================================================================= */
static uint32_t prev_keys, prev_btns;

void app_say(const char *a, const char *b) { (void)a; (void)b; }

static void draw_safe_mode_screen(void)
{
    lcd_fill(0, 0, 240, 240, C_BLACK);
    cv_begin(240, 72, C_BLACK);
    cv_rect(8, 8, 224, 56, RGB(180, 40, 36));
    cv_text(22, 18, &FONT_B, "TSC-16 SAFE MODE", C_WHITE);
    cv_text(22, 40, &FONT_XS, "PURE-C USB-MIDI OTA ONLY", C_WHITE);
    cv_blit(0, 16);

    cv_begin(240, 72, C_BLACK);
    cv_text(14, 8, &FONT_S, "AUN ENGINE: BYPASSED", C_AMBER);
    cv_text(14, 30, &FONT_XS, "READY FOR SYSEX FW UPDATE", C_HI);
    cv_text(14, 50, &FONT_XS, "POWER CYCLE TO EXIT", C_GRAY);
    cv_blit(0, 108);
    plat_leds(1u << B_SAVE, 0u);
}

static void msc_set_active(int on)
{
    if (on && !msc_active) {
        app_panic();
        msc_disk_init();
        msc_active = 1u;
        msc_state_last = PLAT_DISK_WAITING;
        plat_disk_mode(&tsc_msc_disk);
        g_ui.dirty_screen = 1u;
    } else if (!on && msc_active) {
        plat_disk_mode(0);
        msc_active = 0u;
        if (msc_wrote_any) {
            tsc_try_load_bank_from_flash();
            tsc_apply_reverb_regs();
        }
        g_ui.dirty_screen = 1u;
    }
}

void app_ui_init(void)
{
    palette_set(g_bank.theme);
    if (fw_safe_mode) {
        draw_safe_mode_screen();
        return;
    }
    lcd_fill(0, 0, 240, 240, C_BG_DARK);
    g_ui.dirty_screen = 1u;
}

void app_input_only(void)
{
    if (fw_safe_mode || msc_active) return;
    uint32_t keys = plat_keys();
    uint32_t diff = keys ^ prev_keys;
    if (diff) {
        for (uint32_t k = 0; k < NKEYS; k++) {
            if (!(diff & (1u << k))) continue;
            int32_t note = 53 + (int32_t)k + (int32_t)octave_shift * 12;
            if (note < 0 || note > 127) continue;
            if (keys & (1u << k)) synth_note_on((uint8_t)note, 110u);
            else synth_note_off((uint8_t)note);
        }
        prev_keys = keys;
        plat_leds(ui_active_btn_led(), keys);
    }
}

static void handle_knob(int ki, int32_t d)
{
    uint8_t *p = tsc_active_patch_buf();
    g_ui.last_knob = (uint8_t)ki;
    g_ui.dirty_screen = 1u;

    switch (g_ui.page) {
    case PG_HOME:
        if (g_ui.bank_home == 0u) {
            if (ki == 0) g_ui.perf_cut_ofs = (int8_t)clamp(g_ui.perf_cut_ofs + d * 2, -64, 63);
            if (ki == 1) g_ui.perf_mod_whl = (uint8_t)clamp((int32_t)g_ui.perf_mod_whl + d * 4, 0, 127);
            if (ki == 2) g_ui.perf_lfo_spd = (int8_t)clamp(g_ui.perf_lfo_spd + d * 2, -64, 63);
            if (ki == 3) g_ui.perf_rev_snd = (uint8_t)clamp((int32_t)g_ui.perf_rev_snd + d * 4, 0, 127);
        } else {
            if (ki == 0) g_ui.perf_pan_ofs = (int8_t)clamp(g_ui.perf_pan_ofs + d * 2, -64, 63);
            if (ki == 1) g_ui.perf_bend_st = (int8_t)clamp(g_ui.perf_bend_st + d, -12, 12);
        }
        tsc_apply_perf_offsets();
        break;

    case PG_EDIT:
        if (g_ui.sub_edit == 0u) {
            if (g_ui.bank_osc == 0u) {
                if (ki == 0) p[0] = (uint8_t)clamp((int32_t)p[0] + d, 0, 255);
                if (ki == 1) p[1] = (uint8_t)clamp((int32_t)p[1] + d * 2, 0, 127);
                if (ki == 2) p[7] = (uint8_t)(int8_t)clamp((int8_t)p[7] + d * 2, -64, 63);
                if (ki == 3) p[8] = (uint8_t)clamp((int32_t)p[8] + d * 2, 0, 127);
            } else {
                if (ki == 0) p[9] = (uint8_t)clamp((int32_t)p[9] + d * 2, 0, 127);
                if (ki == 1) p[10] = (uint8_t)(d > 0 ? 1u : 0u);
            }
            tsc_commit_edit_live();
        } else if (g_ui.sub_edit == 1u) {
            if (ki == 0) p[4] = (uint8_t)clamp((int32_t)p[4] + d, 0, 4);
            if (ki == 1) {
                int32_t c = (int32_t)((uint16_t)p[2] | ((uint16_t)p[3] << 8)) + d * 256;
                c = clamp(c, 0, 32767);
                p[2] = (uint8_t)(c & 0xFF); p[3] = (uint8_t)(c >> 8);
            }
            if (ki == 2) p[6] = (uint8_t)clamp((int32_t)p[6] + d * 2, 0, 127);
            if (ki == 3) p[5] = (uint8_t)(int8_t)clamp((int8_t)p[5] + d * 4, -128, 127);
            tsc_commit_edit_live();
        } else {
            tsc_patch_meta_t *m = tsc_cur_meta();
            if (ki == 0) { m->fm_link = (uint8_t)(d > 0 ? 1u : 0u); if (!m->fm_link) g_bank.edit_mod = 0u; }
            if (ki == 1 && m->fm_link) g_bank.edit_mod = (uint8_t)(d > 0 ? 1u : 0u);
            if (ki == 2) m->fm_ratio = (int8_t)clamp(m->fm_ratio + d, -24, 24);
            if (ki == 3) g_bank.mod[1] = (uint8_t)clamp((int32_t)g_bank.mod[1] + d * 2, 0, 127);
            tsc_commit_edit_live();
        }
        break;

    case PG_ENV: {
        uint8_t *eg = p + 16u + (uint32_t)g_ui.sub_env * 11u;
        if (g_ui.bank_env == 0u) eg[ki] = (uint8_t)clamp((int32_t)eg[ki] + d * 2, 0, 127);
        else if (g_ui.bank_env == 1u) {
            static const uint8_t M[4] = {6u, 7u, 8u, 5u};
            eg[M[ki]] = (uint8_t)clamp((int32_t)eg[M[ki]] + d * 2, 0, 127);
        } else {
            if (ki == 0) eg[4] = (uint8_t)clamp((int32_t)eg[4] + d * 2, 0, 127);
            if (ki == 1) eg[9] = (uint8_t)clamp((int32_t)eg[9] + d * 2, 0, 127);
            if (ki == 2) eg[10] = (uint8_t)clamp((int32_t)eg[10] + d * 2, 0, 127);
        }
        tsc_commit_edit_live();
        break;
    }

    case PG_LFO:
        if (g_ui.sub_lfo == 0u) {
            if (g_ui.bank_lfo == 0u) {
                if (ki == 0) p[11] = (uint8_t)clamp((int32_t)p[11] + d, 0, 5);
                if (ki == 1) p[12] = (uint8_t)clamp((int32_t)p[12] + d * 2, 0, 127);
                if (ki == 2) p[13] = (uint8_t)clamp((int32_t)p[13] + d * 2, 0, 127);
                if (ki == 3) p[14] = (uint8_t)clamp((int32_t)p[14] + d * 2, 0, 127);
            } else {
                if (ki == 0) p[15] = (uint8_t)clamp((int32_t)p[15] + d * 2, 0, 127);
            }
        } else {
            uint8_t *sp = p + 49u + (uint32_t)g_ui.mod_slot_sel * 2u;
            uint8_t eg = (sp[0] >> 6) & 3u, dst = sp[0] & 0x3Fu;
            if (ki == 0) g_ui.mod_slot_sel = (uint8_t)clamp((int32_t)g_ui.mod_slot_sel + d, 0, 7);
            if (ki == 1) { eg = (uint8_t)clamp((int32_t)eg + d, 0, 2); sp[0] = (uint8_t)((eg << 6) | dst); }
            if (ki == 2) { dst = (uint8_t)clamp((int32_t)dst + d, 0, 8); sp[0] = (uint8_t)((eg << 6) | dst); }
            if (ki == 3) sp[1] = (uint8_t)(int8_t)clamp((int8_t)sp[1] + d * 2, -128, 127);
        }
        tsc_commit_edit_live();
        break;

    case PG_FX:
        if (ki == 0) g_bank.rev_level = (uint8_t)clamp((int32_t)g_bank.rev_level + d * 2, 0, 127);
        if (ki == 1) g_bank.rev_time  = (uint8_t)clamp((int32_t)g_bank.rev_time  + d * 2, 0, 127);
        if (ki == 2) g_bank.rev_damp  = (uint8_t)clamp((int32_t)g_bank.rev_damp  + d * 2, 0, 127);
        if (ki == 3) g_bank.rev_predly = (uint8_t)clamp((int32_t)g_bank.rev_predly + d * 2, 0, 100);
        tsc_apply_reverb_regs();
        break;

    case PG_PATCH_LIST:
        if (ki == 0) tsc_step_preset(d);
        break;

    case PG_SAVE: {
        int32_t max_t = (int32_t)tsc_save_target_count() - 1;
        if (ki == 0) g_ui.save_slot = (uint8_t)clamp((int32_t)g_ui.save_slot + d, 0, max_t);
        if (ki == 1) g_ui.save_pos = (uint8_t)clamp((int32_t)g_ui.save_pos + d, 0, 10);
        if (ki == 2) {
            static const char ALPHA[] = " ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_+#*";
            const int n_alpha = (int)(sizeof(ALPHA) - 1u);
            char *nm = tsc_save_target_meta(g_ui.save_slot, NULL, NULL)->name;
            uint8_t pos = g_ui.save_pos;
            if (pos > 10u) pos = 10u;
            for (uint8_t j = 0; j < pos; j++) if (nm[j] == 0) nm[j] = ' ';
            char cur = nm[pos] ? nm[pos] : ' ';
            int idx = 0;
            for (int j = 0; j < n_alpha; j++) if (ALPHA[j] == cur) { idx = j; break; }
            idx = (idx + d) % n_alpha;
            if (idx < 0) idx += n_alpha;
            nm[pos] = ALPHA[idx];
            nm[11] = 0;
        }
        if (ki == 3 && d > 0) { tsc_revert_edit(); g_ui.page = PG_HOME; }
        break;
    }

    case PG_GLO:
        if (g_ui.sub_glo == 0u) {
            if (ki == 0) g_bank.midi_ch = (uint8_t)clamp((int32_t)g_bank.midi_ch + d, 0, 16);
            if (ki == 1) g_bank.poly_limit = (uint8_t)clamp((int32_t)g_bank.poly_limit + d, 1, 16);
            if (ki == 2) g_bank.velo_curve = (uint8_t)clamp((int32_t)g_bank.velo_curve + d, 0, 2);
            if (ki == 3) { g_bank.theme = (uint8_t)clamp((int32_t)g_bank.theme + d, 0, (int32_t)NPALETTES - 1); palette_set(g_bank.theme); }
        } else if (g_ui.sub_glo == 1u) {
            if (ki == 0) { g_bank.theme = (uint8_t)clamp((int32_t)g_bank.theme + d, 0, (int32_t)NPALETTES - 1); palette_set(g_bank.theme); }
        } else if (g_ui.sub_glo == 2u) {
            if (ki == 0) msc_set_active(d > 0);
        } else {
            if (ki == 0) g_ui.bank_help = (uint8_t)clamp((int32_t)g_ui.bank_help + d, 0, 1);
        }
        break;
    }
}

static int32_t wrap_idx(int32_t v, int32_t n)
{
    int32_t r = v % n;
    return r < 0 ? r + n : r;
}

static void step_edit_sub(int32_t delta)
{
    if (tsc_cur_meta()->fm_link) {
        /* 4-step cycle: 0=OSC(CAR), 1=OSC(MOD), 2=FILTER, 3=FM LINK */
        int32_t cur = (g_ui.sub_edit == 0u) ? (g_bank.edit_mod ? 1 : 0) : ((int32_t)g_ui.sub_edit + 1);
        int32_t nxt = wrap_idx(cur + delta, 4);
        if (nxt == 0) {
            g_ui.sub_edit = 0u;
            g_bank.edit_mod = 0u;
        } else if (nxt == 1) {
            g_ui.sub_edit = 0u;
            g_bank.edit_mod = 1u;
        } else {
            g_ui.sub_edit = (uint8_t)(nxt - 1);
        }
    } else {
        g_bank.edit_mod = 0u;
        g_ui.sub_edit = (uint8_t)wrap_idx((int32_t)g_ui.sub_edit + delta, 3);
    }
}

static void step_env_sub(int32_t delta)
{
    if (tsc_cur_meta()->fm_link) {
        /* 6-step cycle: 0..2 = CAR EG1..3, 3..5 = MOD EG1..3 */
        int32_t cur = (g_bank.edit_mod ? 3 : 0) + (int32_t)g_ui.sub_env;
        int32_t nxt = wrap_idx(cur + delta, 6);
        g_bank.edit_mod = (uint8_t)(nxt >= 3 ? 1u : 0u);
        g_ui.sub_env = (uint8_t)(nxt % 3);
    } else {
        g_bank.edit_mod = 0u;
        g_ui.sub_env = (uint8_t)wrap_idx((int32_t)g_ui.sub_env + delta, 3);
    }
}

void app_frame(void)
{
    if (fw_safe_mode) return;
    app_input_only();

    uint32_t now = plat_ms();
    uint32_t btns = plat_buttons();
    uint32_t rise = btns & ~prev_btns;
    prev_btns = btns;

    /* Hold [HOME] >= 600ms -> Jump directly to HELP page */
    if (rise & (1u << B_HOME)) {
        g_ui.home_down_ms = now;
        if (msc_active) msc_set_active(0);
        g_ui.page = PG_HOME;
        g_ui.dirty_screen = 1u;
    } else if ((btns & (1u << B_HOME)) && g_ui.home_down_ms && (now - g_ui.home_down_ms >= 600u)) {
        g_ui.home_down_ms = 0u;
        g_ui.page = PG_GLO;
        g_ui.sub_glo = 3u; /* HELP */
        g_ui.dirty_screen = 1u;
    } else if (!(btns & (1u << B_HOME))) {
        g_ui.home_down_ms = 0u;
    }

    if (rise & (1u << B_EDIT)) {
        if (g_ui.page == PG_EDIT) step_edit_sub(1);
        else g_ui.page = PG_EDIT;
        g_ui.dirty_screen = 1u;
    }
    if (rise & (1u << B_ENV)) {
        if (g_ui.page == PG_ENV) step_env_sub(1);
        else g_ui.page = PG_ENV;
        g_ui.dirty_screen = 1u;
    }
    if (rise & (1u << B_LFO)) {
        if (g_ui.page == PG_LFO) g_ui.sub_lfo = (uint8_t)wrap_idx((int32_t)g_ui.sub_lfo + 1, 2);
        else g_ui.page = PG_LFO;
        g_ui.dirty_screen = 1u;
    }
    if (rise & (1u << B_FX))  { g_ui.page = PG_FX; g_ui.dirty_screen = 1u; }
    if (rise & (1u << B_SEL)) { g_ui.page = PG_PATCH_LIST; g_ui.dirty_screen = 1u; }
    if (rise & (1u << B_GLO)) {
        if (g_ui.page == PG_GLO) g_ui.sub_glo = (uint8_t)wrap_idx((int32_t)g_ui.sub_glo + 1, 4);
        else g_ui.page = PG_GLO;
        g_ui.dirty_screen = 1u;
    }
    if (rise & (1u << B_SAVE)) {
        if (g_ui.page == PG_SAVE) {
            tsc_save_edit_to_slot(g_ui.save_slot);
            g_ui.page = PG_HOME;
        } else {
            /* B00..B05 are read-only -> default to B06..B15 or current writable slot */
            g_ui.save_slot = tsc_default_save_target();
            tsc_patch_meta_t *dm = tsc_save_target_meta(g_ui.save_slot, NULL, NULL);
            if (dm->flags & 0x10u)
                tsc_set_name(dm->name, tsc_cur_meta()->name);
            g_ui.save_pos = 0u;
            g_ui.page = PG_SAVE;
        }
        g_ui.dirty_screen = 1u;
    }
    if (rise & (1u << B_OCTDN)) { octave_shift = (int8_t)clamp(octave_shift - 1, -2, 2); g_ui.dirty_screen = 1u; }
    if (rise & (1u << B_OCTUP)) { octave_shift = (int8_t)clamp(octave_shift + 1, -2, 2); g_ui.dirty_screen = 1u; }

    /* PRESET encoder: seamlessly rotate Built-in (B00..B05) <-> User/USB (U00..U_N) */
    int32_t dp = plat_enc(EN_PRESET);
    if (dp != 0) {
        tsc_step_preset(dp);
        g_ui.dirty_screen = 1u;
    }

    /* SELECT encoder (upper knob): switch top-pane sub-pages (wrapping CAR/MOD), or patch list */
    int32_t ds = plat_enc(EN_SELECT);
    if (ds != 0) {
        if (g_ui.page == PG_EDIT) step_edit_sub(ds);
        else if (g_ui.page == PG_ENV) step_env_sub(ds);
        else if (g_ui.page == PG_LFO) g_ui.sub_lfo = (uint8_t)wrap_idx((int32_t)g_ui.sub_lfo + ds, 2);
        else if (g_ui.page == PG_GLO) g_ui.sub_glo = (uint8_t)wrap_idx((int32_t)g_ui.sub_glo + ds, 4);
        else if (g_ui.page == PG_PATCH_LIST) tsc_step_preset(ds);
        g_ui.dirty_screen = 1u;
    }

    /* ALGO encoder (lower knob): switch bottom-pane K1-K4 banks or slot/help selection */
    int32_t da = plat_enc(EN_ALGO);
    if (da != 0) {
        if (g_ui.page == PG_HOME) g_ui.bank_home = (uint8_t)clamp((int32_t)g_ui.bank_home + da, 0, 1);
        else if (g_ui.page == PG_EDIT && g_ui.sub_edit == 0u) g_ui.bank_osc = (uint8_t)clamp((int32_t)g_ui.bank_osc + da, 0, 1);
        else if (g_ui.page == PG_ENV) g_ui.bank_env = (uint8_t)clamp((int32_t)g_ui.bank_env + da, 0, 2);
        else if (g_ui.page == PG_LFO && g_ui.sub_lfo == 0u) g_ui.bank_lfo = (uint8_t)clamp((int32_t)g_ui.bank_lfo + da, 0, 1);
        else if (g_ui.page == PG_LFO && g_ui.sub_lfo == 1u) g_ui.mod_slot_sel = (uint8_t)clamp((int32_t)g_ui.mod_slot_sel + da, 0, 7);
        else if (g_ui.page == PG_GLO && g_ui.sub_glo == 3u) g_ui.bank_help = (uint8_t)clamp((int32_t)g_ui.bank_help + da, 0, 1);
        g_ui.dirty_screen = 1u;
    }

    /* K1-K4 encoders */
    for (int i = 0; i < 4; i++) {
        int32_t dk = plat_enc(EN_K1 + i);
        if (dk != 0) handle_knob(i, dk);
    }

    int want_scope = (g_ui.page == PG_HOME && scope_ready && (now - last_scope_ms >= 33u));
    int want_glo_refresh = (g_ui.page == PG_GLO && (g_ui.sub_glo <= 1u || (g_ui.sub_glo == 2u && msc_active)) && (now - last_scope_ms >= 250u));
    if (g_ui.dirty_screen || want_scope || want_glo_refresh) {
        g_ui.dirty_screen = 0u;
        if (want_scope) { scope_ready = 0u; last_scope_ms = now; }
        else if (want_glo_refresh) { last_scope_ms = now; }
        ui_draw_current_page();
        plat_leds(ui_active_btn_led(), prev_keys);
    }
}

void app_loop(void)
{
    if (fw_safe_mode || !msc_active) return;
    int st = plat_disk_poll();
    if (st != msc_state_last) {
        msc_state_last = st;
        g_ui.dirty_screen = 1u;
    }
    if (st == PLAT_DISK_EJECTED)
        msc_set_active(0);
}

#ifdef PLAT_HOST
int app_expect(const char *what, int *got)
{
    if (!strcmp(what, "safe")) *got = fw_safe_mode;
    else if (!strcmp(what, "page")) *got = g_ui.page;
    else if (!strcmp(what, "patch")) *got = g_bank.cur_slot;
    else if (!strcmp(what, "dirty")) *got = g_bank.dirty;
    else if (!strcmp(what, "mod")) *got = g_bank.edit_mod;
    else if (!strcmp(what, "octave")) *got = octave_shift;
    else return 0;
    return 1;
}
#endif
