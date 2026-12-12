/* TSC-16 Bank, Edit Buffer, Flash Storage, and USB Mass Storage (FAT12) Virtual Disk
 *
 * Packed bank binary format ("TSC16.BNK", max ~272 KiB, stored in Flash at PLAT_DATA_LO):
 *   Offset 0x0000 (  64 B): Header (magic "TSCB", ver=1, pcm_len, rev[4], routing[16], crc32)
 *                           routing[c] = voices reserved for MIDI channel c (0..16, total <= 16), the
 *                           VST/Web ROUTING; all zero = none (the reserve in effect stays)
 *   Offset 0x0040 (1024 B): 64 x 16 B Patch Meta (name[12], fm_link, fm_ratio, fm_mod_slot, flags)
 *   Offset 0x0440 (4160 B): 64 x 65 B Hardware Patch Table
 *   Offset 0x1480 (4096 B): 256 x 16 B Sample Table
 *   Offset 0x2480 (..256K): Packed PCM Data
 */
#pragma once
#include <stdint.h>

#define TSC_BANK_MAGIC   0x42435354u /* "TSCB" */
#define TSC_BUILTIN_MAGIC 0x49425354u /* "TSBI" (B06..B15 user slots in PLAT_XDATA0) */
#define TSC_BANK_VER     1u
#define TSC_NPATCH       64u
#define TSC_NBUILTIN     16u
#define TSC_NBUILTIN_RO  6u
#define TSC_PATCH_BYTES  65u
#define TSC_META_OFF     0x0040u
#define TSC_PTBL_OFF     0x0440u
#define TSC_STBL_OFF     0x1480u
#define TSC_PCM_OFF      0x2480u
#define TSC_BUILTIN_FLASH PLAT_XDATA0_LO /* 0x93000 (4 KiB sector for B06..B15) */
#define TSC_BANK_FLASH   PLAT_DATA_LO    /* 0x97000 .. 0xDBFFF (276 KiB for USB TSC16.BNK) */
#define TSC_BANK_MAX_SZ  (0xDC000u - PLAT_DATA_LO)

typedef struct {
    char name[12];
    uint8_t fm_link;      /* 0 = 1-op, 1 = FM LINK enabled */
    int8_t fm_ratio;      /* pitch offset in semitones for modulator (0, +12, +19, +24, -12...) */
    uint8_t mod_slot;     /* hardware patch table index for modulator (0..63) */
    uint8_t flags;        /* bit0=ROM, bit1=PCM, bit2=PSG, bit3=NOISE, bit4=EMPTY_INIT */
} tsc_patch_meta_t;

typedef struct {
    uint8_t cur_bank;                  /* 0 = Built-in (B00..B15), 1 = USB Bank (U00..U63) */
    uint8_t cur_slot;                  /* 0..15 (Built-in) or 0..63 (USB) */
    uint8_t has_usb_bank;              /* 1 = valid USB TSC16.BNK loaded -> U00..U63 active */
    uint8_t dirty;                     /* 1 = Edit Buffer differs from saved patch */
    uint8_t edit_mod;                  /* 0 = editing CAR, 1 = editing MOD */
    tsc_patch_meta_t cur_meta;         /* Live editable copy of current preset metadata */
    uint8_t car[TSC_PATCH_BYTES];      /* Active Edit Buffer: Carrier (65 B) */
    uint8_t mod[TSC_PATCH_BYTES];      /* Active Edit Buffer: Modulator (65 B) */
    uint8_t saved_car[TSC_PATCH_BYTES];
    uint8_t saved_mod[TSC_PATCH_BYTES];
    tsc_patch_meta_t meta[TSC_NPATCH]; /* USB bank metadata (64 slots, unmodified) */
    uint8_t bank_patches[TSC_NPATCH][TSC_PATCH_BYTES];
    /* Global FDN reverb & routing */
    uint8_t rev_level, rev_time, rev_damp, rev_predly;
    uint8_t velo_curve;                /* 0=SOFT, 1=NORM, 2=HARD */
    uint8_t theme;                     /* 0..4 (PALETTES index) */
    uint32_t pcm_used_bytes;
    uint8_t routing[16];               /* voice reserve per MIDI channel from the loaded bank */
    uint8_t has_routing;               /* 1 = routing[] is valid and should become the reserve */
} tsc_bank_state_t;

PLAT_SPARE static tsc_bank_state_t g_bank;
PLAT_SPARE static tsc_patch_meta_t g_builtin_meta[TSC_NBUILTIN];
PLAT_SPARE static uint8_t g_builtin_car[TSC_NBUILTIN][TSC_PATCH_BYTES];
PLAT_SPARE static uint8_t g_builtin_mod[TSC_NBUILTIN][TSC_PATCH_BYTES];

static inline tsc_patch_meta_t *tsc_cur_meta(void) { return &g_bank.cur_meta; }

static void tsc_copy(void *dst, const void *src, uint32_t n)
{
    uint8_t *d = (uint8_t *)dst;
    const uint8_t *s = (const uint8_t *)src;
    for (uint32_t i = 0; i < n; i++) d[i] = s[i];
}

static int tsc_memeq(const void *a, const void *b, uint32_t n)
{
    const uint8_t *pa = (const uint8_t *)a, *pb = (const uint8_t *)b;
    for (uint32_t i = 0; i < n; i++)
        if (pa[i] != pb[i]) return 0;
    return 1;
}

static void tsc_set_name(char dst[12], const char *src)
{
    uint32_t i = 0;
    for (; i < 11u && src[i]; i++) dst[i] = src[i];
    for (; i < 12u; i++) dst[i] = 0;
}

static void tsc_make_patch(uint8_t p[65], uint8_t smp, uint8_t lvl, uint8_t fmode,
                           uint16_t cutoff, uint8_t reso, uint8_t atk, uint8_t dcy1,
                           uint8_t dcy2, uint8_t rel, uint8_t sus)
{
    tsc_zero(p, 65u);
    p[0] = smp;
    p[1] = lvl;
    p[2] = (uint8_t)(cutoff & 0xFFu);
    p[3] = (uint8_t)(cutoff >> 8);
    p[4] = fmode;
    p[5] = 64u; /* keytrack +100% */
    p[6] = reso;
    p[7] = 0u;  /* pan center */
    p[8] = 36u; /* reverb send */
    /* EG1 (Vol/FM): 5-stage Time/Level */
    p[16] = atk;  p[17] = dcy1; p[18] = dcy2; p[19] = 0u;  p[20] = rel;
    p[21] = 0u;   p[22] = 127u; p[23] = (uint8_t)((127u + sus) >> 1); p[24] = sus; p[25] = 0u;
    p[26] = 24u;  /* KS */
    /* EG2 (Filter): snappy pluck */
    p[27] = 2u;   p[28] = 28u;  p[29] = 44u;  p[30] = 0u;  p[31] = 32u;
    p[32] = 0u;   p[33] = 127u; p[34] = 48u;  p[35] = 24u; p[36] = 0u;
    p[37] = 16u;
    /* LFO: Triangle, gentle */
    p[11] = 1u; p[12] = 48u; p[13] = 14u; p[14] = 0u; p[15] = 0u;
    /* Mod slots: Slot0 EG1->Vol, Slot1 EG2->Cutoff */
    p[49] = (uint8_t)((0u << 6) | 1u); p[50] = 100u;
    if (fmode != 0u) {
        p[51] = (uint8_t)((1u << 6) | 3u); p[52] = 54u;
    }
}

static void tsc_load_builtin_user_from_flash(void);
static void tsc_persist_builtin_user_to_flash(void);
static void tsc_persist_bank_to_flash(void);

static void tsc_bank_init_defaults(void)
{
    tsc_zero(&g_bank, sizeof g_bank);
    tsc_zero(g_builtin_meta, sizeof g_builtin_meta);
    tsc_zero(g_builtin_car, sizeof g_builtin_car);
    tsc_zero(g_builtin_mod, sizeof g_builtin_mod);

    g_bank.rev_level = 46u;
    g_bank.rev_time = 72u;
    g_bank.rev_damp = 40u;
    g_bank.rev_predly = 18u;
    g_bank.velo_curve = 1u;
    g_bank.theme = 2u; /* CYAN */

    /* Built-in bank: B00..B05 read-only factory presets, B06..B15 free user slots */
    for (uint32_t i = 0; i < TSC_NBUILTIN; i++) {
        g_builtin_meta[i].flags = (i < TSC_NBUILTIN_RO) ? 1u : 0x11u;
        if (i >= TSC_NBUILTIN_RO) {
            char nm[12];
            nm[0] = 'I'; nm[1] = 'N'; nm[2] = 'I'; nm[3] = 'T'; nm[4] = ' ';
            nm[5] = (char)('0' + (i / 10u));
            nm[6] = (char)('0' + (i % 10u));
            nm[7] = 0;
            tsc_set_name(g_builtin_meta[i].name, nm);
            tsc_make_patch(g_builtin_car[i], 240u, 0u, 0u, 28000u, 0u, 4u, 24u, 48u, 36u, 96u);
        }
        tsc_make_patch(g_builtin_mod[i], 240u, 48u, 0u, 28000u, 0u, 2u, 24u, 46u, 28u, 20u);
    }

    tsc_set_name(g_builtin_meta[0].name, "INIT SINE");
    tsc_make_patch(g_builtin_car[0], 240u, 0u, 0u, 28000u, 0u, 4u, 24u, 48u, 36u, 96u);

    tsc_set_name(g_builtin_meta[1].name, "FM BASS");
    g_builtin_meta[1].fm_link = 1u;
    g_builtin_meta[1].fm_ratio = 12; /* +1 oct (x2.0) */
    tsc_make_patch(g_builtin_car[1], 240u, 0u, 1u, 21200u, 42u, 4u, 32u, 58u, 38u, 64u);
    tsc_make_patch(g_builtin_mod[1], 241u, 64u, 0u, 28000u, 0u, 2u, 24u, 46u, 28u, 20u);

    tsc_set_name(g_builtin_meta[2].name, "BRASS SAW");
    g_builtin_meta[2].flags = 4u; /* PSG */
    tsc_make_patch(g_builtin_car[2], 251u, 0u, 1u, 19800u, 36u, 18u, 42u, 60u, 44u, 88u);

    tsc_set_name(g_builtin_meta[3].name, "CHIP LEAD");
    g_builtin_meta[3].flags = 4u;
    tsc_make_patch(g_builtin_car[3], 248u, 0u, 1u, 24000u, 20u, 2u, 20u, 40u, 24u, 90u);

    tsc_set_name(g_builtin_meta[4].name, "CRYSTAL BELL");
    g_builtin_meta[4].fm_link = 1u;
    g_builtin_meta[4].fm_ratio = 19; /* +19 st (~x3.0) */
    tsc_make_patch(g_builtin_car[4], 240u, 0u, 0u, 28000u, 0u, 1u, 48u, 72u, 68u, 12u);
    tsc_make_patch(g_builtin_mod[4], 240u, 48u, 0u, 28000u, 0u, 1u, 36u, 60u, 52u, 8u);

    tsc_set_name(g_builtin_meta[5].name, "NOISE SNARE");
    g_builtin_meta[5].flags = 8u; /* NOISE */
    tsc_make_patch(g_builtin_car[5], 255u, 0u, 2u, 18500u, 32u, 1u, 18u, 28u, 22u, 0u);

    /* Restore persisted B06..B15 user slots from PLAT_XDATA0 if present */
    tsc_load_builtin_user_from_flash();

    /* USB bank starts unpopulated until a valid TSC16.BNK is loaded from Flash */
    for (uint32_t i = 0; i < TSC_NPATCH; i++) {
        tsc_set_name(g_bank.meta[i].name, "---");
        g_bank.meta[i].mod_slot = (uint8_t)((i + 32u) & 63u);
        g_bank.meta[i].flags = 1u;
        tsc_make_patch(g_bank.bank_patches[i], 240u, 0u, 0u, 28000u, 0u, 4u, 24u, 48u, 36u, 96u);
    }
}

/* Push a 65-byte patch into hardware Patch Table slot via DATA_PORT target 2 */
static void tsc_upload_hw_patch(uint8_t hw_slot, const uint8_t p[65]);

/* The Edit Buffer lives in the keyboard channel's HW Patch Table slots (2 * kbd_ch, 2 * kbd_ch + 1) */
#define TSC_KBD_CAR_SLOT ((uint8_t)(kbd_ch * 2u))
#define TSC_KBD_MOD_SLOT ((uint8_t)(kbd_ch * 2u + 1u))

static void tsc_upload_all_patches(void)
{
    tsc_upload_hw_patch(TSC_KBD_CAR_SLOT, g_bank.car);
    tsc_upload_hw_patch(TSC_KBD_MOD_SLOT, g_bank.mod);
}

/* Load Built-in (bank=0, slot 0..15) or USB (bank=1, slot 0..63) into Edit Buffer */
static void tsc_load_preset(uint8_t bank, uint8_t slot)
{
    if (bank == 0u) {
        if (slot >= TSC_NBUILTIN) slot = 0u;
        g_bank.cur_bank = 0u;
        g_bank.cur_slot = slot;
        g_bank.cur_meta = g_builtin_meta[slot];
        tsc_copy(g_bank.car, g_builtin_car[slot], TSC_PATCH_BYTES);
        tsc_copy(g_bank.mod, g_builtin_mod[slot], TSC_PATCH_BYTES);
    } else {
        slot &= 63u;
        g_bank.cur_bank = 1u;
        g_bank.cur_slot = slot;
        g_bank.cur_meta = g_bank.meta[slot];
        uint8_t ms = g_bank.meta[slot].mod_slot & 63u;
        tsc_copy(g_bank.car, g_bank.bank_patches[slot], TSC_PATCH_BYTES);
        tsc_copy(g_bank.mod, g_bank.bank_patches[ms], TSC_PATCH_BYTES);
    }
    tsc_copy(g_bank.saved_car, g_bank.car, TSC_PATCH_BYTES);
    tsc_copy(g_bank.saved_mod, g_bank.mod, TSC_PATCH_BYTES);
    g_bank.dirty = 0u;
    if (!g_bank.cur_meta.fm_link)
        g_bank.edit_mod = 0u;
    tsc_upload_all_patches();
}

/* Unified rotation: B00..B15 (16) + U00..U63 (all 64 when USB bank present) */
static uint32_t tsc_rot_total(void)
{
    return (uint32_t)TSC_NBUILTIN + (g_bank.has_usb_bank ? (uint32_t)TSC_NPATCH : 0u);
}

static uint32_t tsc_rot_pos(void)
{
    if (g_bank.cur_bank == 0u) return (uint32_t)g_bank.cur_slot;
    return (uint32_t)TSC_NBUILTIN + (uint32_t)g_bank.cur_slot;
}

static void tsc_step_preset(int32_t delta)
{
    int32_t tot = (int32_t)tsc_rot_total();
    int32_t cur = (int32_t)tsc_rot_pos();
    if (cur >= tot) cur = tot - 1;
    int32_t nxt = (cur + delta) % tot;
    if (nxt < 0) nxt += tot;
    if (nxt < (int32_t)TSC_NBUILTIN)
        tsc_load_preset(0u, (uint8_t)nxt);
    else
        tsc_load_preset(1u, (uint8_t)(nxt - (int32_t)TSC_NBUILTIN));
}

/* Writable SAVE target index: 0..9 -> B06..B15, 10..73 -> U00..U63 (when USB bank present) */
static uint32_t tsc_save_target_count(void)
{
    return (uint32_t)(TSC_NBUILTIN - TSC_NBUILTIN_RO) + (g_bank.has_usb_bank ? (uint32_t)TSC_NPATCH : 0u);
}

static tsc_patch_meta_t *tsc_save_target_meta(uint8_t target_idx, uint8_t *out_bank, uint8_t *out_slot)
{
    uint32_t n_bi = (uint32_t)(TSC_NBUILTIN - TSC_NBUILTIN_RO);
    if ((uint32_t)target_idx < n_bi) {
        uint8_t sl = (uint8_t)(TSC_NBUILTIN_RO + target_idx);
        if (out_bank) *out_bank = 0u;
        if (out_slot) *out_slot = sl;
        return &g_builtin_meta[sl];
    }
    uint8_t sl = (uint8_t)(((uint32_t)target_idx - n_bi) & 63u);
    if (out_bank) *out_bank = 1u;
    if (out_slot) *out_slot = sl;
    return &g_bank.meta[sl];
}

static uint8_t tsc_default_save_target(void)
{
    if (g_bank.cur_bank == 1u && g_bank.has_usb_bank)
        return (uint8_t)((TSC_NBUILTIN - TSC_NBUILTIN_RO) + g_bank.cur_slot);
    if (g_bank.cur_bank == 0u && g_bank.cur_slot >= TSC_NBUILTIN_RO)
        return (uint8_t)(g_bank.cur_slot - TSC_NBUILTIN_RO);
    /* Built-in RO (B00..B05): pick first empty B06..B15 slot */
    for (uint8_t s = TSC_NBUILTIN_RO; s < TSC_NBUILTIN; s++) {
        if (g_builtin_meta[s].flags & 0x10u) return (uint8_t)(s - TSC_NBUILTIN_RO);
    }
    return 0u; /* B06 */
}

static uint8_t *tsc_active_patch_buf(void)
{
    return (g_bank.edit_mod && g_bank.cur_meta.fm_link) ? g_bank.mod : g_bank.car;
}

static void tsc_commit_edit_live(void)
{
    g_bank.dirty = (uint8_t)(!tsc_memeq(g_bank.car, g_bank.saved_car, TSC_PATCH_BYTES) ||
                             !tsc_memeq(g_bank.mod, g_bank.saved_mod, TSC_PATCH_BYTES));
    tsc_upload_all_patches();
}

/* Save Edit Buffer to writable target (B06..B15 or U00..U63; B00..B05 are strictly read-only) */
static void tsc_save_edit_to_slot(uint8_t target_idx)
{
    uint8_t bank = 0u, sl = TSC_NBUILTIN_RO;
    tsc_patch_meta_t *dm = tsc_save_target_meta(target_idx, &bank, &sl);
    dm->fm_link = g_bank.cur_meta.fm_link;
    dm->fm_ratio = g_bank.cur_meta.fm_ratio;
    dm->flags = (uint8_t)(g_bank.cur_meta.flags & (uint8_t)~0x10u);
    if (dm->flags == 0u) dm->flags = 1u;

    if (bank == 0u) {
        if (sl < TSC_NBUILTIN_RO) sl = TSC_NBUILTIN_RO;
        tsc_copy(g_builtin_car[sl], g_bank.car, TSC_PATCH_BYTES);
        tsc_copy(g_builtin_mod[sl], g_bank.mod, TSC_PATCH_BYTES);
        g_bank.cur_bank = 0u;
        g_bank.cur_slot = sl;
        g_bank.cur_meta = g_builtin_meta[sl];
        tsc_persist_builtin_user_to_flash();
    } else {
        uint8_t ms = g_bank.meta[sl].mod_slot & 63u;
        tsc_copy(g_bank.bank_patches[sl], g_bank.car, TSC_PATCH_BYTES);
        tsc_copy(g_bank.bank_patches[ms], g_bank.mod, TSC_PATCH_BYTES);
        g_bank.cur_bank = 1u;
        g_bank.cur_slot = sl;
        g_bank.cur_meta = g_bank.meta[sl];
        tsc_persist_bank_to_flash();
    }
    tsc_copy(g_bank.saved_car, g_bank.car, TSC_PATCH_BYTES);
    tsc_copy(g_bank.saved_mod, g_bank.mod, TSC_PATCH_BYTES);
    g_bank.dirty = 0u;
    tsc_upload_all_patches();
}

static void tsc_revert_edit(void)
{
    tsc_load_preset(g_bank.cur_bank, g_bank.cur_slot);
}

/* =========================================================================
 * USB Mass Storage (FAT12 Virtual Drive "TSC-16" for TSC16.BNK import/export)
 * ========================================================================= */
/* Virtual FAT12 drive. The data area maps 1:1 onto the bank Flash: cluster c (LBA MSC_DATA_LBA + c - 2) lives at
 * TSC_BANK_FLASH + (c - 2) * 512, whatever file the computer puts there. Files never share clusters, so whatever else
 * the computer writes (macOS: ._TSC16.BNK, .fseventsd, .Spotlight-V100; Linux: a new file starting at cluster 3) lands
 * in its own clusters and never over the bank. On eject msc_finalize() reads the computer's FAT and root directory,
 * finds the file that starts with a TSCB header and moves its clusters down to offset 0, where the loader reads it. */
#define MSC_FAT_SECTORS   2u
#define MSC_ROOT_SECTORS  2u
#define MSC_DATA_LBA      (1u + MSC_FAT_SECTORS + MSC_ROOT_SECTORS) /* LBA 5 */
#define MSC_DATA_SECTORS  (TSC_BANK_MAX_SZ / 512u)                  /* 552: all of the bank Flash */
#define MSC_TOTAL_SECTORS (MSC_DATA_LBA + MSC_DATA_SECTORS)

static uint8_t msc_sec_buf[512];
PLAT_SPARE static uint8_t msc_fat[1024];
PLAT_SPARE static uint8_t msc_root[1024];
PLAT_SPARE static uint8_t msc_rmw[4096];       /* scratch sector; in disk mode the write-back cache */
#define msc_cache msc_rmw
static int32_t msc_cache_blk = -1;            /* the cached sector's index (offset >> 12), -1: none */
static uint8_t msc_cache_dirty;
static uint8_t msc_active;
static uint8_t msc_wrote_any;
static uint16_t msc_write_secs;
static uint8_t msc_load_status; /* 0=default, 1=loaded, 2=bad magic, 3=bad size, 4=bad crc, 5=no bank file */
static int msc_state_last;

static uint32_t msc_crc32(const uint8_t *p, uint32_t n)
{
    uint32_t c = 0xFFFFFFFFu;
    for (uint32_t i = 0; i < n; i++) {
        c ^= p[i];
        for (uint32_t b = 0; b < 8u; b++)
            c = (c >> 1) ^ (0xEDB88320u & (uint32_t)-(int32_t)(c & 1u));
    }
    return ~c;
}

static void msc_build_boot_sector(uint8_t b[512])
{
    tsc_zero(b, 512u);
    b[0] = 0xEBu; b[1] = 0x3Cu; b[2] = 0x90u;
    tsc_copy(b + 3, "TSC16FM1", 8u);
    b[11] = 0x00u; b[12] = 0x02u; /* 512 bytes/sector */
    b[13] = 1u;                   /* 1 sector/cluster */
    b[14] = 1u; b[15] = 0u;       /* 1 reserved sector */
    b[16] = 1u;                   /* 1 FAT */
    b[17] = 32u; b[18] = 0u;      /* 32 root dir entries (2 sectors) */
    b[19] = (uint8_t)(MSC_TOTAL_SECTORS & 0xFFu);
    b[20] = (uint8_t)(MSC_TOTAL_SECTORS >> 8);
    b[21] = 0xF8u;
    b[22] = MSC_FAT_SECTORS; b[23] = 0u;
    b[24] = 18u; b[26] = 2u;
    b[38] = 0x29u;
    b[39] = 0x16u; b[40] = 0x54u; b[41] = 0x53u; b[42] = 0x43u;
    tsc_copy(b + 43, "TSC-16     ", 11u);
    tsc_copy(b + 54, "FAT12   ", 8u);
    b[510] = 0x55u; b[511] = 0xAAu;
}

static void msc_set_fat12(uint8_t *fat, uint32_t cl, uint16_t val)
{
    uint32_t o = cl + (cl >> 1);
    if (cl & 1u) {
        fat[o] = (uint8_t)((fat[o] & 0x0Fu) | ((val & 0x0Fu) << 4));
        fat[o + 1u] = (uint8_t)((val >> 4) & 0xFFu);
    } else {
        fat[o] = (uint8_t)(val & 0xFFu);
        fat[o + 1u] = (uint8_t)((fat[o + 1u] & 0xF0u) | ((val >> 8) & 0x0Fu));
    }
}

static uint16_t msc_get_fat12(const uint8_t *fat, uint32_t cl)
{
    uint32_t o = cl + (cl >> 1);
    uint16_t v = (uint16_t)(fat[o] | ((uint16_t)fat[o + 1u] << 8));
    return (cl & 1u) ? (uint16_t)(v >> 4) : (uint16_t)(v & 0xFFFu);
}

static uint32_t msc_rd32(const uint8_t *p)
{
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) | ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

/* the bank Flash holds a TSCB header at offset `off` */
static int msc_flash_has_bank_at(uint32_t off)
{
    const uint8_t *fl = plat_data(TSC_BANK_FLASH + off);
    return fl && msc_rd32(fl) == TSC_BANK_MAGIC && msc_rd32(fl + 4) == TSC_BANK_VER;
}

static void msc_disk_init(void)
{
    tsc_zero(msc_fat, sizeof msc_fat);
    tsc_zero(msc_root, sizeof msc_root);
    msc_cache_blk = -1;
    msc_cache_dirty = 0u;
    msc_wrote_any = 0u;
    msc_write_secs = 0u;

    msc_fat[0] = 0xF8u; msc_fat[1] = 0xFFu; msc_fat[2] = 0xFFu;
    tsc_copy(msc_root + 0, "TSC-16     ", 11u);
    msc_root[11] = 0x08u; /* Volume ID */

    /* The current bank (if any) as TSC16.BNK at its real size in clusters 2.. */
    if (!msc_flash_has_bank_at(0u)) return;
    uint32_t pcm_len = msc_rd32(plat_data(TSC_BANK_FLASH) + 8);
    if (pcm_len > 262144u || TSC_PCM_OFF + pcm_len > TSC_BANK_MAX_SZ) return;
    uint32_t fsz = TSC_PCM_OFF + pcm_len;
    uint32_t n = (fsz + 511u) / 512u;
    for (uint32_t i = 0; i < n; i++) {
        uint32_t cl = 2u + i;
        msc_set_fat12(msc_fat, cl, (i + 1u < n) ? (uint16_t)(cl + 1u) : 0xFFFu);
    }
    tsc_copy(msc_root + 32, "TSC16   BNK", 11u);
    msc_root[32 + 11] = 0x20u; /* Archive */
    msc_root[32 + 26] = 2u;    /* First cluster = 2 */
    msc_root[32 + 28] = (uint8_t)(fsz & 0xFFu);
    msc_root[32 + 29] = (uint8_t)((fsz >> 8) & 0xFFu);
    msc_root[32 + 30] = (uint8_t)((fsz >> 16) & 0xFFu);
    msc_root[32 + 31] = (uint8_t)((fsz >> 24) & 0xFFu);
}

/* write the cached 4 KiB sector back (only if it changed) */
static void msc_cache_flush(void)
{
    if (msc_cache_blk < 0 || !msc_cache_dirty) return;
    uint32_t addr = TSC_BANK_FLASH + ((uint32_t)msc_cache_blk << 12);
    const uint8_t *cur = plat_data(addr);
    if (!cur || !tsc_memeq(cur, msc_cache, 4096u)) {
        plat_data_erase(addr);
        plat_data_write(addr, msc_cache, 4096u);
    }
    msc_cache_dirty = 0u;
}

static void msc_cache_load(uint32_t blk)
{
    if (msc_cache_blk == (int32_t)blk) return;
    msc_cache_flush();
    const uint8_t *fl = plat_data(TSC_BANK_FLASH + (blk << 12));
    if (fl) tsc_copy(msc_cache, fl, 4096u);
    else for (uint32_t i = 0; i < 4096u; i++) msc_cache[i] = 0xFFu;
    msc_cache_blk = (int32_t)blk;
    msc_cache_dirty = 0u;
}

static const uint8_t *msc_read_cb(uint32_t lba)
{
    tsc_zero(msc_sec_buf, 512u);
    if (lba == 0u) {
        msc_build_boot_sector(msc_sec_buf);
        return msc_sec_buf;
    }
    if (lba >= 1u && lba < 1u + MSC_FAT_SECTORS) {
        tsc_copy(msc_sec_buf, msc_fat + (lba - 1u) * 512u, 512u);
        return msc_sec_buf;
    }
    if (lba >= 1u + MSC_FAT_SECTORS && lba < MSC_DATA_LBA) {
        tsc_copy(msc_sec_buf, msc_root + (lba - 1u - MSC_FAT_SECTORS) * 512u, 512u);
        return msc_sec_buf;
    }
    if (lba >= MSC_DATA_LBA && lba < MSC_TOTAL_SECTORS) {
        uint32_t off = (lba - MSC_DATA_LBA) * 512u;
        if (msc_cache_blk == (int32_t)(off >> 12)) {
            tsc_copy(msc_sec_buf, msc_cache + (off & 0xFFFu), 512u);
        } else {
            const uint8_t *fl = plat_data(TSC_BANK_FLASH + off);
            if (fl) tsc_copy(msc_sec_buf, fl, 512u);
        }
    }
    return msc_sec_buf;
}

static int msc_write_cb(uint32_t lba, const uint8_t *b)
{
    if (lba >= 1u && lba < 1u + MSC_FAT_SECTORS) {
        tsc_copy(msc_fat + (lba - 1u) * 512u, b, 512u);
        return 0;
    }
    if (lba >= 1u + MSC_FAT_SECTORS && lba < MSC_DATA_LBA) {
        tsc_copy(msc_root + (lba - 1u - MSC_FAT_SECTORS) * 512u, b, 512u);
        return 0;
    }
    if (lba >= MSC_DATA_LBA && lba < MSC_TOTAL_SECTORS) {
        uint32_t off = (lba - MSC_DATA_LBA) * 512u;
        msc_cache_load(off >> 12);
        tsc_copy(msc_cache + (off & 0xFFFu), b, 512u);
        msc_cache_dirty = 1u;
        msc_wrote_any = 1u;
        if (msc_write_secs < 65535u) msc_write_secs++;
    }
    return 0;
}

static void msc_flush_cb(void) { msc_cache_flush(); }

/* After eject: find the bank file the computer wrote (any root file whose first cluster starts with a TSCB header)
 * and move its cluster chain down to Flash offset 0. 1 = a bank is at offset 0 now, 0 = none found / unusable */
static int msc_finalize(void)
{
    msc_cache_flush();
    msc_cache_blk = -1;
    const uint32_t last_cl = 1u + MSC_DATA_SECTORS; /* clusters 2..553 */
    for (uint32_t e = 0; e < (MSC_ROOT_SECTORS * 512u) / 32u; e++) {
        const uint8_t *d = msc_root + e * 32u;
        if (d[0] == 0x00u) break;                       /* end of directory */
        if (d[0] == 0xE5u || d[11] == 0x0Fu || (d[11] & 0x18u)) continue; /* deleted, LFN, volume, directory */
        uint32_t cl0 = (uint32_t)d[26] | ((uint32_t)d[27] << 8);
        uint32_t fsz = msc_rd32(d + 28);
        if (cl0 < 2u || cl0 > last_cl || fsz < TSC_PCM_OFF) continue;
        if (!msc_flash_has_bank_at((cl0 - 2u) * 512u)) continue;
        uint32_t n = (fsz + 511u) / 512u;
        if (n > MSC_DATA_SECTORS) return 0;

        /* The chain must climb (each next cluster above the last): then every source sits at or past its
         * destination, and moving 4 KiB sector by sector from the bottom never overwrites a source still needed */
        uint32_t cl = cl0, prev = 1u, identity = 1u;
        for (uint32_t i = 0; i < n; i++) {
            if (cl < 2u || cl > last_cl || cl <= prev) return 0;
            if (cl != 2u + i) identity = 0u;
            prev = cl;
            cl = msc_get_fat12(msc_fat, cl);
        }
        if (identity) return 1;

        uint32_t blocks = (n * 512u + 4095u) >> 12;
        cl = cl0;
        for (uint32_t k = 0; k < blocks; k++) {
            for (uint32_t j = 0; j < 8u; j++) {
                uint32_t i = k * 8u + j;
                uint8_t *dst = msc_cache + j * 512u;
                if (i < n) {
                    const uint8_t *src = plat_data(TSC_BANK_FLASH + (cl - 2u) * 512u);
                    if (src) tsc_copy(dst, src, 512u);
                    else tsc_zero(dst, 512u);
                    cl = msc_get_fat12(msc_fat, cl);
                } else {
                    for (uint32_t q = 0; q < 512u; q++) dst[q] = 0xFFu;
                }
            }
            uint32_t addr = TSC_BANK_FLASH + (k << 12);
            plat_data_erase(addr);
            plat_data_write(addr, msc_cache, 4096u);
        }
        return 1;
    }
    return 0;
}

static const plat_disk_t tsc_msc_disk = {
    .blocks = MSC_TOTAL_SECTORS,
    .read = msc_read_cb,
    .write = msc_write_cb,
    .flush = msc_flush_cb,
    .vendor = "TOYOSHIM",
    .product = "TSC-16 BANK     ",
};

/* Persist B06..B15 Built-in user slots in a dedicated 4 KiB sector (PLAT_XDATA0 = 0x93000) */
static void tsc_load_builtin_user_from_flash(void)
{
    const uint8_t *base = plat_data(TSC_BUILTIN_FLASH);
    if (!base) return;
    uint32_t magic = (uint32_t)base[0] | ((uint32_t)base[1] << 8) |
                     ((uint32_t)base[2] << 16) | ((uint32_t)base[3] << 24);
    if (magic != TSC_BUILTIN_MAGIC) return;
    const uint32_t n = TSC_NBUILTIN - TSC_NBUILTIN_RO;
    const uint32_t payload_sz = n * (sizeof(tsc_patch_meta_t) + TSC_PATCH_BYTES * 2u);
    uint32_t hdr_crc = (uint32_t)base[4] | ((uint32_t)base[5] << 8) |
                       ((uint32_t)base[6] << 16) | ((uint32_t)base[7] << 24);
    if (msc_crc32(base + 16u, payload_sz) != hdr_crc) return;
    uint32_t off = 16u;
    for (uint32_t i = TSC_NBUILTIN_RO; i < TSC_NBUILTIN; i++) {
        tsc_copy(&g_builtin_meta[i], base + off, sizeof(tsc_patch_meta_t)); off += sizeof(tsc_patch_meta_t);
        tsc_copy(g_builtin_car[i], base + off, TSC_PATCH_BYTES); off += TSC_PATCH_BYTES;
        tsc_copy(g_builtin_mod[i], base + off, TSC_PATCH_BYTES); off += TSC_PATCH_BYTES;
    }
}

static void tsc_persist_builtin_user_to_flash(void)
{
    msc_cache_flush(); /* msc_rmw doubles as the disk cache: write it back first */
    msc_cache_blk = -1;
    const uint32_t n = TSC_NBUILTIN - TSC_NBUILTIN_RO;
    const uint32_t payload_sz = n * (sizeof(tsc_patch_meta_t) + TSC_PATCH_BYTES * 2u);
    tsc_zero(msc_rmw, 4096u);
    msc_rmw[0] = 'T'; msc_rmw[1] = 'S'; msc_rmw[2] = 'B'; msc_rmw[3] = 'I';
    uint32_t off = 16u;
    for (uint32_t i = TSC_NBUILTIN_RO; i < TSC_NBUILTIN; i++) {
        tsc_copy(msc_rmw + off, &g_builtin_meta[i], sizeof(tsc_patch_meta_t)); off += sizeof(tsc_patch_meta_t);
        tsc_copy(msc_rmw + off, g_builtin_car[i], TSC_PATCH_BYTES); off += TSC_PATCH_BYTES;
        tsc_copy(msc_rmw + off, g_builtin_mod[i], TSC_PATCH_BYTES); off += TSC_PATCH_BYTES;
    }
    uint32_t crc = msc_crc32(msc_rmw + 16u, payload_sz);
    msc_rmw[4] = (uint8_t)(crc & 0xFFu);
    msc_rmw[5] = (uint8_t)((crc >> 8) & 0xFFu);
    msc_rmw[6] = (uint8_t)((crc >> 16) & 0xFFu);
    msc_rmw[7] = (uint8_t)((crc >> 24) & 0xFFu);
    plat_data_erase(TSC_BUILTIN_FLASH);
    plat_data_write(TSC_BUILTIN_FLASH, msc_rmw, 4096u);
}

/* Persist header + 64 meta + 64 hardware patches (first 8 KiB) to Flash, preserving Sample Table & PCM */
static void tsc_persist_bank_to_flash(void)
{
    msc_cache_flush(); /* msc_rmw doubles as the disk cache: write it back first */
    msc_cache_blk = -1;
    uint32_t pcm_len = (msc_load_status == 1u) ? g_bank.pcm_used_bytes : 0u;
    /* Sector 0 (0x0000..0x0FFF): 64 B header + 1024 B meta + first 3008 B of bank_patches */
    tsc_zero(msc_rmw, 4096u);
    msc_rmw[0] = 'T'; msc_rmw[1] = 'S'; msc_rmw[2] = 'C'; msc_rmw[3] = 'B';
    msc_rmw[4] = TSC_BANK_VER;
    msc_rmw[8]  = (uint8_t)(pcm_len & 0xFFu);
    msc_rmw[9]  = (uint8_t)((pcm_len >> 8) & 0xFFu);
    msc_rmw[10] = (uint8_t)((pcm_len >> 16) & 0xFFu);
    msc_rmw[11] = (uint8_t)((pcm_len >> 24) & 0xFFu);
    msc_rmw[12] = g_bank.rev_level;
    msc_rmw[13] = g_bank.rev_time;
    msc_rmw[14] = g_bank.rev_damp;
    msc_rmw[15] = g_bank.rev_predly;
    tsc_copy(msc_rmw + TSC_META_OFF, g_bank.meta, sizeof(g_bank.meta));
    const uint8_t *ptbl = (const uint8_t *)g_bank.bank_patches;
    tsc_copy(msc_rmw + TSC_PTBL_OFF, ptbl, 4096u - TSC_PTBL_OFF);
    plat_data_erase(TSC_BANK_FLASH);
    plat_data_write(TSC_BANK_FLASH, msc_rmw, 4096u);

    /* Sector 1 (0x1000..0x1FFF): remaining 1152 B of bank_patches + preserved Sample Table (0x1480..0x1FFF) */
    const uint8_t *sec1 = plat_data(TSC_BANK_FLASH + 4096u);
    if (sec1 && pcm_len > 0u) tsc_copy(msc_rmw, sec1, 4096u);
    else tsc_zero(msc_rmw, 4096u);
    uint32_t rem = sizeof(g_bank.bank_patches) - (4096u - TSC_PTBL_OFF);
    tsc_copy(msc_rmw, ptbl + (4096u - TSC_PTBL_OFF), rem);
    plat_data_erase(TSC_BANK_FLASH + 4096u);
    plat_data_write(TSC_BANK_FLASH + 4096u, msc_rmw, 4096u);

    /* Recompute CRC32 across payload (meta + patches + stbl + pcm) and store in header[60..63] */
    const uint8_t *fl = plat_data(TSC_BANK_FLASH);
    if (fl) {
        uint32_t crc = msc_crc32(fl + TSC_META_OFF, (TSC_PCM_OFF - TSC_META_OFF) + pcm_len);
        tsc_copy(msc_rmw, fl, 4096u);
        msc_rmw[60] = (uint8_t)(crc & 0xFFu);
        msc_rmw[61] = (uint8_t)((crc >> 8) & 0xFFu);
        msc_rmw[62] = (uint8_t)((crc >> 16) & 0xFFu);
        msc_rmw[63] = (uint8_t)((crc >> 24) & 0xFFu);
        plat_data_erase(TSC_BANK_FLASH);
        plat_data_write(TSC_BANK_FLASH, msc_rmw, 4096u);
    }
    msc_load_status = 1u;
}

/* Validate and load packed TSC16.BNK from Flash into RAM + Aun Sound Chip */
static int tsc_try_load_bank_from_flash(void)
{
    const uint8_t *base = plat_data(TSC_BANK_FLASH);
    if (!base) { msc_load_status = 0u; return 0; }
    uint32_t magic = (uint32_t)base[0] | ((uint32_t)base[1] << 8) |
                     ((uint32_t)base[2] << 16) | ((uint32_t)base[3] << 24);
    if (magic != TSC_BANK_MAGIC) { msc_load_status = (magic == 0xFFFFFFFFu) ? 0u : 2u; return 0; }
    uint32_t pcm_len = (uint32_t)base[8] | ((uint32_t)base[9] << 8) |
                       ((uint32_t)base[10] << 16) | ((uint32_t)base[11] << 24);
    if (pcm_len > 262144u || TSC_PCM_OFF + pcm_len > TSC_BANK_MAX_SZ) { msc_load_status = 3u; return 0; }
    uint32_t hdr_crc = (uint32_t)base[60] | ((uint32_t)base[61] << 8) |
                       ((uint32_t)base[62] << 16) | ((uint32_t)base[63] << 24);
    if (hdr_crc != 0u) {
        uint32_t calc = msc_crc32(base + TSC_META_OFF, (TSC_PCM_OFF - TSC_META_OFF) + pcm_len);
        if (calc != hdr_crc) { msc_load_status = 4u; return 0; }
    }
    msc_load_status = 1u;

    /* Copy metadata & 64 patches into User/USB bank (Built-in B00..B05 stay intact!) */
    tsc_copy(g_bank.meta, base + TSC_META_OFF, sizeof(g_bank.meta));
    tsc_copy(g_bank.bank_patches, base + TSC_PTBL_OFF, sizeof(g_bank.bank_patches));
    g_bank.rev_level = base[12];
    g_bank.rev_time = base[13];
    g_bank.rev_damp = base[14];
    g_bank.rev_predly = base[15];
    g_bank.pcm_used_bytes = pcm_len;

    /* Voice reserve (routing[16]): used only when present and not over the 16-voice pool */
    uint32_t total = 0u;
    for (uint32_t c = 0; c < 16u; c++) {
        g_bank.routing[c] = base[16u + c];
        total += base[16u + c];
    }
    g_bank.has_routing = (total > 0u && total <= 16u) ? 1u : 0u;

    if (pcm_len > 0u) {
        /* Upload User Sample Table entries 0..239 (preserving built-in ROM 240..255) */
        TSC_WRITE_REG(0x050u, 0u); TSC_WRITE_REG(0x051u, 0u); TSC_WRITE_REG(0x052u, 0u);
        TSC_WRITE_REG(0x053u, 1u);
        for (uint32_t i = 0; i < 240u * 16u; i++)
            TSC_WRITE_REG(0x054u, base[TSC_STBL_OFF + i]);

        /* Upload PCM (target 0) */
        TSC_WRITE_REG(0x050u, 0u); TSC_WRITE_REG(0x051u, 0u); TSC_WRITE_REG(0x052u, 0u);
        TSC_WRITE_REG(0x053u, 0u);
        for (uint32_t i = 0; i < pcm_len; i++)
            TSC_WRITE_REG(0x054u, base[TSC_PCM_OFF + i]);
    }

    g_bank.has_usb_bank = 1u;
    tsc_load_preset(1u, 0u);
    return 1;
}

/* =========================================================================
 * USB-MIDI SysEx Bank Transfer Receiver (F0 7D 54 53 <cmd> ... F7)
 *   cmd 0x00: PING -> ACK [7F 00 01]
 *   cmd 0x01: BEGIN <total_len as 5x7-bit LE> -> ACK [7F 01 status]
 *   cmd 0x02: DATA  <seq_lo> <seq_hi> <7-bit packed <=512B> -> ACK [7F 02 status seq_lo seq_hi]
 *   cmd 0x03: COMMIT -> flush + tsc_try_load_bank_from_flash() -> ACK [7F 03 status]
 * ========================================================================= */
static uint8_t  syx_rx_active = 0u;
static uint32_t syx_rx_total  = 0u;
static uint32_t syx_rx_off    = 0u;
static int32_t  syx_sec_blk   = -1;

static void tsc_syx_send_ack(uint8_t cmd, uint8_t status, uint8_t has_seq, uint16_t seq)
{
    uint8_t frame[12];
    uint32_t n = 0u;
    frame[n++] = 0xF0u;
    frame[n++] = 0x7Du;
    frame[n++] = 0x54u; /* 'T' */
    frame[n++] = 0x53u; /* 'S' */
    frame[n++] = 0x7Fu; /* ACK */
    frame[n++] = cmd & 0x7Fu;
    frame[n++] = status & 0x7Fu;
    if (has_seq) {
        frame[n++] = (uint8_t)(seq & 0x7Fu);
        frame[n++] = (uint8_t)((seq >> 7) & 0x7Fu);
    }
    frame[n++] = 0xF7u;
    (void)plat_sysex_send(frame, n);
}

static void tsc_syx_flush_sector(void)
{
    if (syx_sec_blk < 0) return;
    uint32_t addr = TSC_BANK_FLASH + ((uint32_t)syx_sec_blk << 12);
    plat_data_erase(addr);
    plat_data_write(addr, msc_rmw, 4096u);
    syx_sec_blk = -1;
}

static int tsc_syx_handle(const uint8_t *p, uint32_t n, uint8_t *out_reloaded)
{
    if (out_reloaded) *out_reloaded = 0u;
    if (n < 4u || p[0] != 0x7Du || p[1] != 0x54u || p[2] != 0x53u) return 0;
    uint8_t cmd = p[3];
    if (cmd == 0x00u) {
        tsc_syx_send_ack(0x00u, 1u, 0u, 0u);
        return 1;
    }
    if (cmd == 0x01u) {
        if (n < 9u) { tsc_syx_send_ack(0x01u, 1u, 0u, 0u); return 1; }
        uint32_t len = (uint32_t)p[4]
                     | ((uint32_t)p[5] << 7)
                     | ((uint32_t)p[6] << 14)
                     | ((uint32_t)p[7] << 21)
                     | ((uint32_t)(p[8] & 0x0Fu) << 28);
        if (len < TSC_PCM_OFF || len > TSC_BANK_MAX_SZ) {
            syx_rx_active = 0u;
            tsc_syx_send_ack(0x01u, 2u, 0u, 0u);
            return 1;
        }
        msc_cache_flush();
        msc_cache_blk = -1;
        syx_rx_active = 1u;
        syx_rx_total  = len;
        syx_rx_off    = 0u;
        syx_sec_blk   = -1;
        tsc_syx_send_ack(0x01u, 0u, 0u, 0u);
        return 1;
    }
    if (cmd == 0x02u) {
        if (n < 6u) { tsc_syx_send_ack(0x02u, 1u, 0u, 0u); return 1; }
        uint16_t seq = (uint16_t)((uint32_t)p[4] | ((uint32_t)p[5] << 7));
        if (!syx_rx_active) {
            tsc_syx_send_ack(0x02u, 2u, 1u, seq);
            return 1;
        }
        uint32_t expect_off = (uint32_t)seq << 9;
        if (expect_off != syx_rx_off || expect_off >= syx_rx_total) {
            tsc_syx_send_ack(0x02u, 3u, 1u, seq);
            return 1;
        }
        /* Decode 7-bit packed bytes (groups of [hi_bits, b0..b6]) directly into 4 KiB sector buffer */
        uint32_t i = 6u;
        while (i < n && syx_rx_off < syx_rx_total) {
            uint8_t hi = p[i++];
            for (uint32_t k = 0u; k < 7u && i < n && syx_rx_off < syx_rx_total; k++) {
                uint8_t raw = (uint8_t)(p[i++] | (((hi >> k) & 1u) << 7));
                int32_t blk = (int32_t)(syx_rx_off >> 12);
                if (blk != syx_sec_blk) {
                    tsc_syx_flush_sector();
                    for (uint32_t q = 0u; q < 4096u; q++) msc_rmw[q] = 0xFFu;
                    syx_sec_blk = blk;
                }
                msc_rmw[syx_rx_off & 4095u] = raw;
                syx_rx_off++;
                if ((syx_rx_off & 4095u) == 0u) {
                    tsc_syx_flush_sector();
                }
            }
        }
        tsc_syx_send_ack(0x02u, 0u, 1u, seq);
        return 1;
    }
    if (cmd == 0x03u) {
        if (!syx_rx_active) {
            tsc_syx_send_ack(0x03u, 1u, 0u, 0u);
            return 1;
        }
        tsc_syx_flush_sector();
        syx_rx_active = 0u;
        int ok = tsc_try_load_bank_from_flash();
        if (ok) {
            if (out_reloaded) *out_reloaded = 1u;
            tsc_syx_send_ack(0x03u, 0u, 0u, 0u);
        } else {
            tsc_syx_send_ack(0x03u, 2u, 0u, 0u);
        }
        return 1;
    }
    return 1;
}
