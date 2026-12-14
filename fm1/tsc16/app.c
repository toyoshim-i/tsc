/* TSC-16 Virtual Cartridge Expansion Sound Chip on M-VAVE FM-1
 *
 * Safety-first architecture:
 *   - Holding [SAVE] at power-on enters Pure-C Firmware Update Mode (`fw_safe_mode = 1`),
 *     which NEVER calls any Aun-generated code and keeps USB-MIDI SysEx OTA alive.
 *   - Combined with fm1-base's automatic 2-crash bootguard -> safe_main(), an Aun bug
 *     cannot lock out firmware updates.
 */
#ifdef PLAT_HOST
#include <stdlib.h>
#include <string.h>
#endif
#include "fastmath.h"
#include "tsc_splash.h"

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
static uint32_t midi_ev_count;

static inline void tsc_write_reg_locked(uint16_t off, uint8_t val)
{
    uint32_t f = plat_lock();
    PLAT_FAR(tsc_write_reg)(TSC_CTX, off, val);
    plat_unlock(f);
    midi_ev_count++;
}
static inline void tsc_write_data_locked(uint8_t tgt, uint32_t addr, const uint8_t *data, uint32_t len)
{
    do {
        uint16_t chunk = (len > 256u) ? 256u : (uint16_t)len;
        uint32_t f = plat_lock();
        PLAT_FAR(tsc_write_data)(TSC_CTX, tgt, addr, data, chunk);
        plat_unlock(f);
        midi_ev_count += 4u + (uint32_t)chunk;
        addr += chunk;
        data += chunk;
        len -= chunk;
    } while (len > 0u);
}
#define TSC_WRITE_REG(off, val) tsc_write_reg_locked((off), (val))
#define TSC_WRITE_DATA(tgt, addr, data, len) tsc_write_data_locked((tgt), (addr), (data), (len))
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
static void tsc_write_data(void *ctx, uint8_t tgt, uint32_t addr, const uint8_t *data, uint32_t len)
{
    tsc_write_reg(ctx, 0x050u, (uint8_t)(addr & 0xFFu));
    tsc_write_reg(ctx, 0x051u, (uint8_t)((addr >> 8) & 0xFFu));
    tsc_write_reg(ctx, 0x052u, (uint8_t)((addr >> 16) & 0xFFu));
    tsc_write_reg(ctx, 0x053u, tgt);
    for (uint32_t i = 0; i < len; i++)
        tsc_write_reg(ctx, 0x054u, data[i]);
}
static void *const tsc_ctx_ptr = &tsc_host;
#define TSC_CTX (tsc_ctx_ptr)
#define TSC_WRITE_REG(off, val) tsc_write_reg(TSC_CTX, (off), (val))
#define TSC_WRITE_DATA(tgt, addr, data, len) tsc_write_data(TSC_CTX, (tgt), (addr), (data), (len))
#endif

/* =========================================================================
 * Global Runtime State
 * ========================================================================= */
static volatile uint8_t fw_safe_mode;

#define MAX_VOICES 16u
#define NMIDI 16u
static int8_t voice_note[MAX_VOICES];
static uint32_t voice_age[MAX_VOICES];

/* Multi-timbral state (volatile: reset to defaults at every boot).
 * Each MIDI channel c owns a contiguous run of ch_reserve[c] physical voices starting at ch_base[c]
 * (GS Voice Reserve / GLOBAL POLY) and the HW Patch Table slots 2c (carrier) and 2c + 1 (modulator).
 * The panel keyboard plays MIDI channel kbd_ch, whose patch is the Edit Buffer. */
static uint8_t kbd_ch = 15u;                  /* 0-based (default CH16) */
static uint8_t ch_reserve[NMIDI];
static uint8_t ch_base[NMIDI];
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
    TSC_WRITE_DATA(2u, addr, p, 65u); /* Patch Table */
}

static void tsc_apply_reverb_regs(void)
{
    TSC_WRITE_REG(0x041u, g_bank.rev_level);
    TSC_WRITE_REG(0x042u, g_bank.rev_time);
    TSC_WRITE_REG(0x043u, g_bank.rev_damp);
    TSC_WRITE_REG(0x044u, g_bank.rev_predly);
}

/* =========================================================================
 * Multi-timbral MIDI channels (GS-style Voice Reserve)
 * ========================================================================= */
static uint8_t ch_prog_bank[NMIDI];           /* 0 = Built-in (B), 1 = USB (U) */
static uint8_t ch_prog_slot[NMIDI];
static uint8_t ch_bank_sel[NMIDI];            /* CC0 Bank Select: 0 = U (default), 1 = B */
static uint8_t ch_fm_link[NMIDI];             /* non-keyboard channels (keyboard: g_bank.cur_meta) */
static int8_t ch_fm_ratio[NMIDI];
static uint8_t ch_vol[NMIDI];                 /* CC7 */
static uint8_t ch_expr[NMIDI];                /* CC11 */
static uint8_t ch_pan[NMIDI];                 /* CC10 */
static int8_t ch_cut_ofs[NMIDI];              /* CC74 */
static int8_t ch_lfo_spd[NMIDI];              /* CC76 */
static uint8_t ch_rev_snd[NMIDI];             /* CC91 and HOME REV SND */
static uint8_t ch_modw[NMIDI];                /* CC1 (keyboard channel: g_ui.perf_mod_whl) */
static int16_t ch_bend[NMIDI];                /* Signed 14-bit MIDI wheel */
static uint8_t ch_bend_semitones[NMIDI];
static uint8_t ch_bend_cents[NMIDI];
static uint8_t ch_rpn_msb[NMIDI], ch_rpn_lsb[NMIDI];

static uint8_t voice_ch[MAX_VOICES];          /* owning MIDI channel */
static int8_t voice_pair[MAX_VOICES];         /* FM LINK partner voice, -1 = none */
static uint8_t voice_is_mod[MAX_VOICES];
static uint8_t voice_vel[MAX_VOICES];

/* Pending reserve change from SysEx (main loop) or GLOBAL POLY, applied in the audio context */
static volatile uint8_t mt_pending;
static volatile uint8_t mt_pending_res[NMIDI];

static int ch_is_fm(uint8_t c)
{
    return (c == kbd_ch) ? (int)g_bank.cur_meta.fm_link : (int)ch_fm_link[c];
}

static int8_t ch_ratio(uint8_t c)
{
    return (c == kbd_ch) ? g_bank.cur_meta.fm_ratio : ch_fm_ratio[c];
}

static int16_t ch_current_bend(uint8_t c)
{
    int32_t range_q8 = (int32_t)ch_bend_semitones[c] * 256
                     + ((int32_t)ch_bend_cents[c] * 256 + 50) / 100;
    int32_t scaled = (int32_t)ch_bend[c] * range_q8;
    int32_t b = (scaled + (scaled < 0 ? -4096 : 4096)) / 8192
              + (c == kbd_ch ? (int32_t)g_ui.perf_bend_st * 256 : 0);
    return (int16_t)clamp(b, -32768, 32767);
}

static void voice_write_bend(uint16_t base, int16_t bend)
{
    TSC_WRITE_REG(base + 8u, (uint8_t)((uint16_t)bend & 0xFFu));
    TSC_WRITE_REG(base + 9u, (uint8_t)((uint16_t)bend >> 8));
}

static void ch_apply_bend(uint8_t c)
{
    int16_t bend = ch_current_bend(c);
    for (uint32_t v = 0; v < MAX_VOICES; v++)
        if (voice_ch[v] == c) voice_write_bend((uint16_t)(0x100u + v * 16u), bend);
}

/* Performance registers of voice v from its channel; the HOME performance knobs belong to the keyboard channel */
static void voice_apply_ch(uint32_t v)
{
    uint8_t c = voice_ch[v];
    int32_t pan = (int32_t)ch_pan[c] - 64 + (c == kbd_ch ? (int32_t)g_ui.perf_pan_ofs : 0);
    uint16_t base = (uint16_t)(0x100u + v * 16u);
    int carrier = !voice_is_mod[v];
    TSC_WRITE_REG(base + 5u, carrier ? (uint8_t)(int8_t)clamp(pan, -64, 63) : 0u);
    TSC_WRITE_REG(base + 6u, carrier ? (uint8_t)ch_cut_ofs[c] : 0u);
    TSC_WRITE_REG(base + 7u, carrier ? ch_rev_snd[c] : 0u);
    voice_write_bend(base, ch_current_bend(c));
    TSC_WRITE_REG(base + 10u, carrier ? ch_modw[c] : 0u);
    TSC_WRITE_REG(base + 11u, carrier ? (uint8_t)ch_lfo_spd[c] : 0u);
}

static void tsc_apply_perf_offsets(void)
{
    for (uint32_t v = 0; v < MAX_VOICES; v++) voice_apply_ch(v);
}

static void ch_apply_perf(uint8_t c)
{
    for (uint32_t v = 0; v < MAX_VOICES; v++)
        if (voice_ch[v] == c) voice_apply_ch(v);
}

static uint8_t ch_scaled_vel(uint8_t c, uint8_t vel)
{
    return (uint8_t)(((uint32_t)vel * ch_vol[c] * ch_expr[c]) / (127u * 127u));
}

static void ch_apply_volume(uint8_t c)
{
    for (uint32_t v = 0; v < MAX_VOICES; v++)
        if (voice_ch[v] == c && !voice_is_mod[v])
            TSC_WRITE_REG((uint16_t)(0x100u + v * 16u + 4u), ch_scaled_vel(c, voice_vel[v]));
}

/* Load a program into MIDI channel c (bank 0 = B00..B15, 1 = U00..U63); the keyboard channel loads the Edit Buffer */
static void ch_load_program(uint8_t c, uint8_t bank, uint8_t slot)
{
    const tsc_patch_meta_t *m;
    const uint8_t *car, *mod;
    if (bank == 0u) {
        if (slot >= TSC_NBUILTIN) return;
        m = &g_builtin_meta[slot];
        car = g_builtin_car[slot];
        mod = g_builtin_mod[slot];
    } else {
        if (!g_bank.has_usb_bank) return; /* no USB bank: U programs are ignored */
        slot &= 63u;
        m = &g_bank.meta[slot];
        car = g_bank.bank_patches[slot];
        mod = g_bank.bank_patches[m->mod_slot & 63u];
    }
    ch_prog_bank[c] = bank;
    ch_prog_slot[c] = slot;
    if (c == kbd_ch) {
        tsc_load_preset(bank, slot);
        g_ui.dirty_screen = 1u;
        return;
    }
    ch_fm_link[c] = m->fm_link;
    ch_fm_ratio[c] = m->fm_ratio;
    tsc_upload_hw_patch((uint8_t)(c * 2u), car);
    if (m->fm_link) tsc_upload_hw_patch((uint8_t)(c * 2u + 1u), mod);
}

/* Every channel back to program 0 of its default bank (U00 with a USB bank, else B00); the keyboard keeps its preset */
static void mt_reset_programs(void)
{
    for (uint8_t c = 0; c < NMIDI; c++) {
        ch_bank_sel[c] = 0u;
        if (c == kbd_ch) {
            ch_prog_bank[c] = g_bank.cur_bank;
            ch_prog_slot[c] = g_bank.cur_slot;
            continue;
        }
        ch_load_program(c, g_bank.has_usb_bank ? 1u : 0u, 0u);
    }
}

/* Switch the panel keyboard to MIDI channel c: the Edit Buffer follows that channel's program */
static void mt_set_kbd_ch(uint8_t c)
{
    if (c >= NMIDI || c == kbd_ch) return;
    uint8_t old = kbd_ch;
    ch_prog_bank[old] = g_bank.cur_bank;
    ch_prog_slot[old] = g_bank.cur_slot;
    ch_fm_link[old] = g_bank.cur_meta.fm_link;
    ch_fm_ratio[old] = g_bank.cur_meta.fm_ratio;
    kbd_ch = c;
    g_ui.perf_mod_whl = ch_modw[c];
    g_ui.perf_cut_ofs = ch_cut_ofs[c];
    g_ui.perf_lfo_spd = ch_lfo_spd[c];
    g_ui.perf_rev_snd = ch_rev_snd[c];
    tsc_load_preset(ch_prog_bank[c], ch_prog_slot[c]);
    tsc_apply_perf_offsets();
}

static void voice_key_off(uint32_t v)
{
    voice_note[v] = -1;
    TSC_WRITE_REG((uint16_t)(0x100u + v * 16u), 0x00u);
}

/* Free voice v for reuse: break a (possibly releasing) FM LINK pair it belongs to */
static void voice_unlink(uint32_t v)
{
    int8_t p = voice_pair[v];
    if (p >= 0) {
        voice_key_off((uint32_t)p);
        if (!voice_is_mod[p]) TSC_WRITE_REG((uint16_t)(0x100u + (uint32_t)p * 16u + 12u), 0u);
        voice_pair[p] = -1;
        voice_is_mod[p] = 0u;
    }
    voice_pair[v] = -1;
    voice_is_mod[v] = 0u;
}

static void mt_all_voices_off(void)
{
    for (uint32_t v = 0; v < MAX_VOICES; v++) {
        voice_key_off(v);
        voice_pair[v] = -1;
        voice_is_mod[v] = 0u;
        TSC_WRITE_REG((uint16_t)(0x100u + v * 16u + 12u), 0u);
    }
}

/* Apply a reserve table: 0..16 voices per channel, packed in channel order; whatever overflows 16 in total
 * is cut from the later channels */
static void mt_apply_reserve(const volatile uint8_t *r)
{
    uint32_t used = 0u;
    mt_all_voices_off();
    for (uint32_t c = 0; c < NMIDI; c++) {
        uint32_t n = r[c] > MAX_VOICES ? MAX_VOICES : r[c];
        if (used + n > MAX_VOICES) n = MAX_VOICES - used;
        ch_reserve[c] = (uint8_t)n;
        ch_base[c] = (uint8_t)used;
        used += n;
    }
    for (uint32_t v = 0; v < MAX_VOICES; v++) voice_ch[v] = kbd_ch;
    for (uint32_t c = 0; c < NMIDI; c++)
        for (uint32_t i = 0; i < ch_reserve[c]; i++) voice_ch[ch_base[c] + i] = (uint8_t)c;
    g_ui.dirty_screen = 1u;
}

static void mt_request_reserve(const uint8_t *r)
{
    for (uint32_t c = 0; c < NMIDI; c++) mt_pending_res[c] = r[c];
    mt_pending = 1u;
}

/* The loaded bank's ROUTING as the reserve, as VST/Web allocate it; applied like GS Voice Reserve (next MIDI poll) */
static void mt_reserve_from_bank(void)
{
    if (g_bank.has_usb_bank && g_bank.has_routing) mt_request_reserve(g_bank.routing);
}

/* Default reserve: CH1..8 one voice each, CH9..15 none, CH16 eight */
static void mt_init(void)
{
    static const uint8_t DEF[NMIDI] = {1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 8};
    for (uint32_t c = 0; c < NMIDI; c++) {
        ch_vol[c] = 127u;
        ch_expr[c] = 127u;
        ch_pan[c] = 64u;
        ch_cut_ofs[c] = 0;
        ch_lfo_spd[c] = 0;
        ch_rev_snd[c] = g_ui.perf_rev_snd;
        ch_modw[c] = 0u;
        ch_bend[c] = 0;
        ch_bend_semitones[c] = 2u;
        ch_bend_cents[c] = 0u;
        ch_rpn_msb[c] = ch_rpn_lsb[c] = 127u;
        ch_bank_sel[c] = 0u;
    }
    for (uint32_t c = 0; c < NMIDI; c++) mt_pending_res[c] = DEF[c];
    mt_apply_reserve(mt_pending_res);
}

/* =========================================================================
 * Voice Allocator (per-channel voice pools; FM LINK takes adjacent pairs n-1 -> n)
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

static void synth_note_on_ch(uint8_t c, uint8_t note, uint8_t vel)
{
    uint32_t r = ch_reserve[c], b0 = ch_base[c];
    uint8_t car_slot = (uint8_t)(c * 2u), mod_slot = (uint8_t)(c * 2u + 1u);
    if (c == kbd_ch) {
        g_ui.last_note = note;
        g_ui.last_vel = vel;
    }

    if (ch_is_fm(c)) {
        /* FM LINK: one note takes two voices, so a channel plays reserve / 2 notes (none below 2) */
        uint32_t pairs = r / 2u;
        if (pairs == 0u) return;
        uint32_t best = 0u, best_age = 0xFFFFFFFFu;
        for (uint32_t p = 0; p < pairs; p++) {
            uint32_t mv = b0 + p * 2u, cv = mv + 1u;
            if (voice_note[mv] < 0 && voice_note[cv] < 0) { best = p; break; }
            if (voice_age[cv] < best_age) { best_age = voice_age[cv]; best = p; }
        }
        uint32_t mod_v = b0 + best * 2u, car_v = mod_v + 1u;
        voice_unlink(mod_v);
        voice_unlink(car_v);
        voice_note[mod_v] = voice_note[car_v] = (int8_t)note;
        voice_age[mod_v] = voice_age[car_v] = ++age_counter;
        voice_ch[mod_v] = voice_ch[car_v] = c;
        voice_pair[mod_v] = (int8_t)car_v;
        voice_pair[car_v] = (int8_t)mod_v;
        voice_is_mod[mod_v] = 1u;
        voice_vel[car_v] = vel;
        voice_apply_ch(mod_v);
        voice_apply_ch(car_v);

        int32_t mod_note = clamp((int32_t)note + (int32_t)ch_ratio(c), 0, 127);
        uint16_t mp = (uint16_t)((uint32_t)mod_note << 8);
        uint16_t cp = (uint16_t)((uint32_t)note << 8);
        uint16_t mb = (uint16_t)(0x100u + mod_v * 16u);
        uint16_t cb = (uint16_t)(0x100u + car_v * 16u);

        TSC_WRITE_REG(mb + 1u, mod_slot);
        TSC_WRITE_REG(mb + 2u, (uint8_t)(mp & 0xFFu));
        TSC_WRITE_REG(mb + 3u, (uint8_t)(mp >> 8));
        TSC_WRITE_REG(mb + 4u, 127u);
        TSC_WRITE_REG(mb + 12u, 0u);

        TSC_WRITE_REG(cb + 1u, car_slot);
        TSC_WRITE_REG(cb + 2u, (uint8_t)(cp & 0xFFu));
        TSC_WRITE_REG(cb + 3u, (uint8_t)(cp >> 8));
        TSC_WRITE_REG(cb + 4u, ch_scaled_vel(c, vel));
        TSC_WRITE_REG(cb + 12u, 1u);    /* LINK: voice n-1 modulates voice n */
        TSC_WRITE_REG(cb + 0u, 0x80u);  /* Carrier KEY ON recursively triggers modulator */
    } else {
        if (r == 0u) return;
        uint32_t best = b0, best_age = 0xFFFFFFFFu;
        for (uint32_t v = b0; v < b0 + r; v++) {
            if (voice_note[v] < 0) { best = v; break; }
            if (voice_age[v] < best_age) { best_age = voice_age[v]; best = v; }
        }
        voice_unlink(best);
        voice_note[best] = (int8_t)note;
        voice_age[best] = ++age_counter;
        voice_ch[best] = c;
        voice_vel[best] = vel;
        voice_apply_ch(best);
        uint16_t pitch = (uint16_t)((uint32_t)note << 8);
        uint16_t base = (uint16_t)(0x100u + best * 16u);
        TSC_WRITE_REG(base + 1u, car_slot);
        TSC_WRITE_REG(base + 2u, (uint8_t)(pitch & 0xFFu));
        TSC_WRITE_REG(base + 3u, (uint8_t)(pitch >> 8));
        TSC_WRITE_REG(base + 4u, ch_scaled_vel(c, vel));
        TSC_WRITE_REG(base + 12u, 0u);
        TSC_WRITE_REG(base + 0u, 0x80u);
    }
}

/* Key LEDs for MIDI IN: which channels hold each note (bit c = MIDI channel c), written by poll_midi_in in the
 * audio context and read by the UI; midi_led_gen bumps on every change so the UI relights only when needed */
static volatile uint16_t midi_held[128];
static volatile uint32_t midi_led_gen;

static void midi_led_set(uint8_t c, uint8_t note, int on)
{
    uint16_t m = midi_held[note], n = on ? (uint16_t)(m | (1u << c)) : (uint16_t)(m & ~(1u << c));
    if (n != m) { midi_held[note] = n; midi_led_gen++; }
}

static void midi_led_ch_clear(uint8_t c)
{
    for (uint32_t n = 0; n < 128u; n++) midi_led_set(c, (uint8_t)n, 0);
}

static void synth_note_off_ch(uint8_t c, uint8_t note)
{
    for (uint32_t v = 0; v < MAX_VOICES; v++)
        if (voice_note[v] == (int8_t)note && voice_ch[v] == c) voice_key_off(v);
}

static void synth_ch_notes_off(uint8_t c)
{
    for (uint32_t v = 0; v < MAX_VOICES; v++)
        if (voice_note[v] >= 0 && voice_ch[v] == c) voice_key_off(v);
}

/* Panel keyboard: plays the keyboard channel */
static void synth_note_on(uint8_t note, uint8_t vel)
{
    synth_note_on_ch(kbd_ch, note, apply_velo_curve(vel));
}
static void synth_note_off(uint8_t note) { synth_note_off_ch(kbd_ch, note); }

/* =========================================================================
 * MIDI IN (all 16 channels) + GS Voice Reserve SysEx
 * ========================================================================= */
/* Adaptive per-interrupt MIDI receive budget (5,804 us audio deadline @ 44.1 kHz / 256 frames).
 * Cost accounts for both wall time in poll_midi_in() and deferred apply_event() work queued into
 * the core (~1 us per queued register/DATA event). Unprocessed messages stay in fm1-base's
 * 64-slot ring; once fewer than EP1_ROOM (24) slots remain, ep1_take() leaves the USB EP1 OUT
 * packet pending so the SIE NAKs the host while keeping 8 slots reserved for TRS MIDI (31250
 * baud, <= ~6 msgs/interrupt). */
#define MIDI_TARGET_TICKS     (5300u * PLAT_TICKS_PER_US)  /* 5,804 us deadline minus ~500 us headroom */
#define MIDI_BUDGET_MIN_TICKS (200u * PLAT_TICKS_PER_US)   /* floor: covers TRS max rate + forward progress */
#define MIDI_BUDGET_MAX_TICKS (1900u * PLAT_TICKS_PER_US)  /* ceiling (wall + apply): fits P5 in 1 IRQ */

static uint32_t last_render_ticks;

#ifndef PLAT_HOST
static uint32_t midi_budget_ticks(void)
{
    uint32_t avail = (last_render_ticks < MIDI_TARGET_TICKS)
        ? (MIDI_TARGET_TICKS - last_render_ticks) : 0u;
    if (avail < MIDI_BUDGET_MIN_TICKS) return MIDI_BUDGET_MIN_TICKS;
    if (avail > MIDI_BUDGET_MAX_TICKS) return MIDI_BUDGET_MAX_TICKS;
    return avail;
}
#endif

static void poll_midi_in(void)
{
    uint32_t pkt;
    int port;
    int muted = fw_safe_mode || msc_active || syx_rx_active;
    if (mt_pending && !muted) {
        mt_pending = 0u;
        mt_apply_reserve(mt_pending_res);
    }
#ifndef PLAT_HOST
    uint32_t t0 = plat_ticks24();
    uint32_t budget = midi_budget_ticks();
    midi_ev_count = 0u;
#endif
    while (plat_midi_in(&pkt, &port)) {
        uint8_t st = (uint8_t)((pkt >> 8) & 0xFFu);
        uint8_t d1 = (uint8_t)((pkt >> 16) & 0x7Fu);
        uint8_t d2 = (uint8_t)((pkt >> 24) & 0x7Fu);
        if (muted) continue;
        uint8_t c = (uint8_t)(st & 0x0Fu);
        uint8_t kind = (uint8_t)(st & 0xF0u);
        if (kind == 0x90u && d2 > 0u) { synth_note_on_ch(c, d1, d2); midi_led_set(c, d1, 1); }
        else if (kind == 0x80u || kind == 0x90u) { synth_note_off_ch(c, d1); midi_led_set(c, d1, 0); }
        else if (kind == 0xB0u) {
            if (d1 == 0u) {
                if (d2 <= 1u) ch_bank_sel[c] = d2; /* 0 = U (default), 1 = B */
            } else if (d1 == 1u) {
                ch_modw[c] = d2;
                if (c == kbd_ch) { g_ui.perf_mod_whl = d2; g_ui.dirty_screen = 1u; }
                ch_apply_perf(c);
            } else if (d1 == 7u) {
                ch_vol[c] = d2;
                ch_apply_volume(c);
            } else if (d1 == 10u) {
                ch_pan[c] = d2;
                ch_apply_perf(c);
            } else if (d1 == 11u) {
                ch_expr[c] = d2;
                ch_apply_volume(c);
            } else if (d1 == 74u) {
                ch_cut_ofs[c] = (int8_t)((int32_t)d2 - 64);
                if (c == kbd_ch) { g_ui.perf_cut_ofs = ch_cut_ofs[c]; g_ui.dirty_screen = 1u; }
                ch_apply_perf(c);
            } else if (d1 == 76u) {
                ch_lfo_spd[c] = (int8_t)((int32_t)d2 - 64);
                if (c == kbd_ch) { g_ui.perf_lfo_spd = ch_lfo_spd[c]; g_ui.dirty_screen = 1u; }
                ch_apply_perf(c);
            } else if (d1 == 91u) {
                ch_rev_snd[c] = d2;
                if (c == kbd_ch) {
                    g_ui.perf_rev_snd = d2;
                    g_ui.dirty_screen = 1u;
                }
                ch_apply_perf(c);
            } else if (d1 == 101u) {
                ch_rpn_msb[c] = d2;
            } else if (d1 == 100u) {
                ch_rpn_lsb[c] = d2;
            } else if (d1 == 98u || d1 == 99u) {
                ch_rpn_msb[c] = ch_rpn_lsb[c] = 127u;
            } else if ((d1 == 6u || d1 == 38u) && ch_rpn_msb[c] == 0u && ch_rpn_lsb[c] == 0u) {
                if (d1 == 6u) ch_bend_semitones[c] = d2;
                else ch_bend_cents[c] = (uint8_t)clamp(d2, 0, 99);
                ch_apply_bend(c);
            } else if (d1 == 120u || d1 == 123u) {
                synth_ch_notes_off(c);
                midi_led_ch_clear(c);
            }
        } else if (kind == 0xC0u) {
            ch_load_program(c, ch_bank_sel[c] ? 0u : 1u, d1);
        } else if (kind == 0xE0u) {
            ch_bend[c] = (int16_t)(((int32_t)d1 | ((int32_t)d2 << 7)) - 8192);
            ch_apply_bend(c);
        }
#ifndef PLAT_HOST
        uint32_t cost = (uint32_t)(plat_ticks24() - t0) + midi_ev_count * PLAT_TICKS_PER_US;
        if (cost >= budget) break;
#endif
    }
}

/* GS Voice Reserve + TSC-16 SysEx Bank Transfer (F0 7D 54 53 ...) */
int app_sysex(const uint8_t *p, uint32_t n)
{
    static const uint8_t GS_PART_CH[NMIDI] = {9, 0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 14, 15};
    if (fw_safe_mode) return 0;

    /* TSC-16 Bank Transfer SysEx: F0 7D 54 53 <cmd> ... F7 */
    if (n >= 4u && p[0] == 0x7Du && p[1] == 0x54u && p[2] == 0x53u) {
        if (p[3] == 0x01u) app_panic();
        uint8_t reloaded = 0u;
        tsc_syx_handle(p, n, &reloaded);
        if (reloaded) {
            tsc_upload_all_patches();
            mt_reserve_from_bank();
            mt_reset_programs();
            tsc_apply_reverb_regs();
            g_ui.dirty_screen = 1u;
        }
        return 1;
    }

    if (n != 24u || p[0] != 0x41u || p[2] != 0x42u || p[3] != 0x12u) return 0;
    if (!((p[1] >= 0x10u && p[1] <= 0x1Fu) || p[1] == 0x7Fu)) return 0;
    if (p[4] != 0x40u || p[5] != 0x01u || p[6] != 0x10u) return 0;
    uint32_t sum = 0u;
    for (uint32_t i = 4u; i < 24u; i++) sum += p[i];
    if ((sum & 0x7Fu) != 0u) return 1; /* bad checksum: ours, ignored */
    uint8_t r[NMIDI];
    for (uint32_t i = 0; i < NMIDI; i++) r[GS_PART_CH[i]] = p[7u + i];
    mt_request_reserve(r);
    return 1;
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
    if (fw_safe_mode || msc_active || syx_rx_active) {
        last_render_ticks = 0u;
        for (uint32_t i = 0; i < n * 2u; i++) lr[i] = 0;
        return;
    }

    uint32_t r0 = plat_ticks24();
    PLAT_FAR(render_audio_ram)(lr, n, (int32_t)master_q12);
    last_render_ticks = plat_ticks24() - r0;
    uint8_t cnt = 0u;
    for (uint32_t v = 0; v < MAX_VOICES; v++) if (voice_note[v] >= 0) cnt++;
    active_voice_count = cnt;
    scope_ready = 1u;
}

void app_panic(void)
{
    if (fw_safe_mode) return;
    for (uint32_t c = 0; c < NMIDI; c++) midi_led_ch_clear((uint8_t)c);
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
    g_ui.perf_rev_snd = 127u;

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
    mt_init();
    mt_reserve_from_bank();
    mt_reset_programs();
    tsc_apply_reverb_regs();
    tsc_apply_perf_offsets();
}

/* =========================================================================
 * Safe Mode Screen & Main Input / UI Controller
 * ========================================================================= */
static uint32_t prev_keys, prev_btns;
static uint32_t lit_midi_gen;
static int8_t lit_octave;

/* The keys to light: the panel's pressed keys plus every note held over MIDI IN (any channel) that falls on the
 * keyboard at the current octave */
static uint32_t key_leds(void)
{
    uint32_t k = prev_keys;
    int32_t lo = 53 + (int32_t)octave_shift * 12;
    for (uint32_t i = 0; i < NKEYS; i++) {
        int32_t note = lo + (int32_t)i;
        if (note >= 0 && note <= 127 && midi_held[note]) k |= 1u << i;
    }
    return k;
}

void app_say(const char *a, const char *b) { (void)a; (void)b; }

void app_splash(void)
{
    const uint32_t size = TSC_SPLASH_SIZE;
    const uint32_t margin = (240u - size) / 2u;
    const uint32_t strip_rows = APP_CANVAS_PX / size;

    lcd_fill(0, 0, 240, 240, TSC_SPLASH_BACKGROUND);
    for (uint32_t y = 0; y < size; y += strip_rows) {
        uint32_t rows = (size - y < strip_rows) ? size - y : strip_rows;
        const uint8_t *pixels = tsc_splash_pixels + y * size;
        cv_begin(size, rows, TSC_SPLASH_BACKGROUND);
        for (uint32_t i = 0; i < rows * size; i++)
            cv_px[i] = swap16(tsc_splash_palette[pixels[i]]);
        cv_blit(margin, margin + y);
    }
}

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
            if (msc_finalize()) {
                if (tsc_try_load_bank_from_flash()) mt_reserve_from_bank();
            } else {
                msc_load_status = 5u;
            }
            mt_reset_programs();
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
    if (fw_safe_mode || msc_active || syx_rx_active) return;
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
    }
    uint32_t gen = midi_led_gen;
    if (diff || gen != lit_midi_gen || octave_shift != lit_octave) {
        lit_midi_gen = gen;
        lit_octave = octave_shift;
        plat_leds(ui_active_btn_led(), key_leds());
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
            if (ki == 0) {
                g_ui.perf_cut_ofs = (int8_t)clamp(g_ui.perf_cut_ofs + d * 2, -64, 63);
                ch_cut_ofs[kbd_ch] = g_ui.perf_cut_ofs;
            }
            if (ki == 1) {
                g_ui.perf_mod_whl = (uint8_t)clamp((int32_t)g_ui.perf_mod_whl + d * 4, 0, 127);
                ch_modw[kbd_ch] = g_ui.perf_mod_whl;
            }
            if (ki == 2) {
                g_ui.perf_lfo_spd = (int8_t)clamp(g_ui.perf_lfo_spd + d * 2, -64, 63);
                ch_lfo_spd[kbd_ch] = g_ui.perf_lfo_spd;
            }
            if (ki == 3) {
                g_ui.perf_rev_snd = (uint8_t)clamp((int32_t)g_ui.perf_rev_snd + d * 4, 0, 127);
                ch_rev_snd[kbd_ch] = g_ui.perf_rev_snd;
            }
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
                if (ki == 0) {
                    uint8_t wf = (uint8_t)clamp((int32_t)(p[11] & 7u) + d, 0, 5);
                    p[11] = (uint8_t)((p[11] & ~7u) | wf);
                }
                if (ki == 1) p[12] = (uint8_t)clamp((int32_t)p[12] + d * 2, 0, 127);
                if (ki == 2) p[13] = (uint8_t)clamp((int32_t)p[13] + d * 2, 0, 127);
                if (ki == 3) p[14] = (uint8_t)clamp((int32_t)p[14] + d * 2, 0, 127);
            } else {
                if (ki == 0) p[15] = (uint8_t)clamp((int32_t)p[15] + d * 2, 0, 127);
                if (ki == 1) p[11] = (uint8_t)((p[11] & ~8u) | (d > 0 ? 8u : 0u));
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
            if (ki == 0) mt_set_kbd_ch((uint8_t)clamp((int32_t)kbd_ch + d, 0, (int32_t)NMIDI - 1));
            if (ki == 1) {
                /* POLY = the keyboard channel's reserve, capped by what the other channels leave */
                uint8_t r[NMIDI];
                uint32_t others = 0u;
                for (uint32_t c = 0; c < NMIDI; c++) {
                    r[c] = ch_reserve[c];
                    if (c != kbd_ch) others += ch_reserve[c];
                }
                r[kbd_ch] = (uint8_t)clamp((int32_t)ch_reserve[kbd_ch] + d, 0, (int32_t)(MAX_VOICES - others));
                if (r[kbd_ch] != ch_reserve[kbd_ch]) mt_request_reserve(r);
            }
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
        plat_leds(ui_active_btn_led(), key_leds());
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
    else if (!strcmp(what, "kbdch")) *got = (int)kbd_ch + 1;
    else if (!strcmp(what, "revsnd")) *got = g_ui.perf_rev_snd;
    else if (!strcmp(what, "keyleds")) *got = (int)key_leds();
    else if (!strncmp(what, "res", 3) && what[3]) {
        int c = atoi(what + 3);
        if (c < 1 || c > (int)NMIDI) return 0;
        *got = ch_reserve[c - 1];
    } else if (!strncmp(what, "vch", 3) && what[3]) {
        /* owning MIDI channel (1..16) of a sounding voice, 0 = idle */
        int v = atoi(what + 3);
        if (v < 0 || v >= (int)MAX_VOICES) return 0;
        *got = voice_note[v] >= 0 ? (int)voice_ch[v] + 1 : 0;
    } else if (!strncmp(what, "vbend", 5) && what[5]) {
        int v = atoi(what + 5);
        if (v < 0 || v >= (int)MAX_VOICES) return 0;
        uint32_t off = 0x108u + (uint32_t)v * 16u;
        *got = (int16_t)(tsc_host.regs[off] | ((uint16_t)tsc_host.regs[off + 1u] << 8));
    } else if (!strncmp(what, "vvol", 4) && what[4]) {
        int v = atoi(what + 4);
        if (v < 0 || v >= (int)MAX_VOICES) return 0;
        *got = tsc_host.voice_vol[v];
    } else if (what[0] == 'v' && (!strncmp(what + 1, "cut", 3) ||
               !strncmp(what + 1, "rate", 4) || !strncmp(what + 1, "send", 4))) {
        int cutoff = what[1] == 'c';
        int send = what[1] == 's';
        int v = atoi(what + (cutoff ? 4 : 5));
        if (v < 0 || v >= (int)MAX_VOICES) return 0;
        uint32_t off = (cutoff ? 0x106u : send ? 0x107u : 0x10Bu) + (uint32_t)v * 16u;
        *got = (int8_t)tsc_host.regs[off];
    } else if (!strncmp(what, "vpitch", 6) && what[6]) {
        int v = atoi(what + 6);
        if (v < 0 || v >= (int)MAX_VOICES) return 0;
        *got = tsc_host.voice_pitch[v] >> 8;
    } else if (!strcmp(what, "sounding")) {
        int n = 0;
        for (uint32_t v = 0; v < MAX_VOICES; v++) if (voice_note[v] >= 0) n++;
        *got = n;
    } else if (!strncmp(what, "prog", 4) && what[4]) {
        /* current program of a MIDI channel: bank * 100 + slot (B = 0, U = 1) */
        int c = atoi(what + 4);
        if (c < 1 || c > (int)NMIDI) return 0;
        *got = (c - 1 == (int)kbd_ch) ? (int)g_bank.cur_bank * 100 + g_bank.cur_slot
                                      : (int)ch_prog_bank[c - 1] * 100 + ch_prog_slot[c - 1];
    }
    else return 0;
    return 1;
}
#endif
