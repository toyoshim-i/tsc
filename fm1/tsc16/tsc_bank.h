/* TSC-16 Bank, Edit Buffer, Flash Storage, and USB Mass Storage (FAT12) Virtual Disk
 *
 * Packed bank binary format ("TSC16.BNK", max ~272 KiB, stored in Flash at PLAT_DATA_LO):
 *   Offset 0x0000 (  64 B): Header (magic "TSCB", ver=1, pcm_len, rev[4], routing[16], crc32)
 *   Offset 0x0040 (1024 B): 64 x 16 B Patch Meta (name[12], fm_link, fm_ratio, fm_mod_slot, flags)
 *   Offset 0x0440 (4160 B): 64 x 65 B Hardware Patch Table
 *   Offset 0x1480 (4096 B): 256 x 16 B Sample Table
 *   Offset 0x2480 (..256K): Packed PCM Data
 */
#pragma once
#include <stdint.h>

#define TSC_BANK_MAGIC   0x42435354u /* "TSCB" */
#define TSC_BANK_VER     1u
#define TSC_NPATCH       64u
#define TSC_PATCH_BYTES  65u
#define TSC_META_OFF     0x0040u
#define TSC_PTBL_OFF     0x0440u
#define TSC_STBL_OFF     0x1480u
#define TSC_PCM_OFF      0x2480u
#define TSC_BANK_FLASH   PLAT_DATA_LO /* 0x97000 .. 0xDBFFF (276 KiB) */
#define TSC_BANK_MAX_SZ  (0xDC000u - PLAT_DATA_LO)

typedef struct {
    char name[12];
    uint8_t fm_link;      /* 0 = 1-op, 1 = FM LINK enabled */
    int8_t fm_ratio;      /* pitch offset in semitones for modulator (0, +12, +19, +24, -12...) */
    uint8_t mod_slot;     /* hardware patch table index for modulator (0..63) */
    uint8_t flags;        /* bit0=ROM, bit1=PCM, bit2=PSG, bit3=NOISE */
} tsc_patch_meta_t;

typedef struct {
    uint8_t cur_slot;                  /* 0..63 */
    uint8_t dirty;                     /* 1 = Edit Buffer differs from saved patch */
    uint8_t edit_mod;                  /* 0 = editing CAR, 1 = editing MOD */
    uint8_t car[TSC_PATCH_BYTES];      /* Active Edit Buffer: Carrier (65 B) */
    uint8_t mod[TSC_PATCH_BYTES];      /* Active Edit Buffer: Modulator (65 B) */
    uint8_t saved_car[TSC_PATCH_BYTES];
    uint8_t saved_mod[TSC_PATCH_BYTES];
    tsc_patch_meta_t meta[TSC_NPATCH];
    uint8_t bank_patches[TSC_NPATCH][TSC_PATCH_BYTES];
    /* Global FDN reverb & routing */
    uint8_t rev_level, rev_time, rev_damp, rev_predly;
    uint8_t midi_ch;                   /* 0 = OMNI, 1..16 */
    uint8_t poly_limit;                /* 1..16 */
    uint8_t velo_curve;                /* 0=SOFT, 1=NORM, 2=HARD */
    uint8_t theme;                     /* 0..4 (PALETTES index) */
    uint32_t pcm_used_bytes;
} tsc_bank_state_t;

PLAT_SPARE static tsc_bank_state_t g_bank;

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
    p[11] = 1u; p[12] = 48u; p[13] = 96u; p[14] = 18u; p[15] = 0u;
    /* Mod slots: Slot0 EG1->Vol, Slot1 EG2->Cutoff */
    p[49] = (uint8_t)((0u << 6) | 1u); p[50] = 100u;
    if (fmode != 0u) {
        p[51] = (uint8_t)((1u << 6) | 3u); p[52] = 54u;
    }
}

static void tsc_bank_init_defaults(void)
{
    tsc_zero(&g_bank, sizeof g_bank);
    g_bank.rev_level = 46u;
    g_bank.rev_time = 72u;
    g_bank.rev_damp = 40u;
    g_bank.rev_predly = 18u;
    g_bank.midi_ch = 1u;
    g_bank.poly_limit = 8u;
    g_bank.velo_curve = 1u;
    g_bank.theme = 2u; /* CYAN */

    for (uint32_t i = 0; i < TSC_NPATCH; i++) {
        tsc_set_name(g_bank.meta[i].name, "INIT SINE");
        g_bank.meta[i].mod_slot = (uint8_t)((i + 32u) & 63u);
        g_bank.meta[i].flags = 1u; /* ROM */
        tsc_make_patch(g_bank.bank_patches[i], 240u, 0u, 0u, 26000u, 0u, 4u, 32u, 58u, 38u, 64u);
    }

    /* Curated built-in patches using ROM waveforms 240..255 */
    tsc_set_name(g_bank.meta[0].name, "INIT SINE");
    tsc_make_patch(g_bank.bank_patches[0], 240u, 0u, 0u, 28000u, 0u, 4u, 24u, 48u, 36u, 96u);

    /* 01: FM BASS (FM LINK) */
    tsc_set_name(g_bank.meta[1].name, "FM BASS");
    g_bank.meta[1].fm_link = 1u;
    g_bank.meta[1].fm_ratio = 12; /* +1 oct (x2.0) */
    g_bank.meta[1].mod_slot = 33u;
    tsc_make_patch(g_bank.bank_patches[1], 240u, 0u, 1u, 21200u, 42u, 4u, 32u, 58u, 38u, 64u);
    tsc_make_patch(g_bank.bank_patches[33], 241u, 64u, 0u, 28000u, 0u, 2u, 24u, 46u, 28u, 20u);

    /* 02: BRASS SAW */
    tsc_set_name(g_bank.meta[2].name, "BRASS SAW");
    g_bank.meta[2].flags = 4u; /* PSG */
    tsc_make_patch(g_bank.bank_patches[2], 251u, 0u, 1u, 19800u, 36u, 18u, 42u, 60u, 44u, 88u);

    /* 03: CHIP LEAD */
    tsc_set_name(g_bank.meta[3].name, "CHIP LEAD");
    g_bank.meta[3].flags = 4u;
    tsc_make_patch(g_bank.bank_patches[3], 248u, 0u, 1u, 24000u, 20u, 2u, 20u, 40u, 24u, 90u);

    /* 04: CRYSTAL BELL (FM LINK) */
    tsc_set_name(g_bank.meta[4].name, "CRYSTAL BELL");
    g_bank.meta[4].fm_link = 1u;
    g_bank.meta[4].fm_ratio = 19; /* +19 st (~x3.0) */
    g_bank.meta[4].mod_slot = 36u;
    tsc_make_patch(g_bank.bank_patches[4], 240u, 0u, 0u, 28000u, 0u, 1u, 48u, 72u, 68u, 12u);
    tsc_make_patch(g_bank.bank_patches[36], 240u, 48u, 0u, 28000u, 0u, 1u, 36u, 60u, 52u, 8u);

    /* 05: NOISE SNARE */
    tsc_set_name(g_bank.meta[5].name, "NOISE SNARE");
    g_bank.meta[5].flags = 8u; /* NOISE */
    tsc_make_patch(g_bank.bank_patches[5], 255u, 0u, 2u, 18500u, 32u, 1u, 18u, 28u, 22u, 0u);
}

/* Push a 65-byte patch into hardware Patch Table slot via DATA_PORT target 2 */
static void tsc_upload_hw_patch(uint8_t hw_slot, const uint8_t p[65]);

static void tsc_upload_all_patches(void)
{
    for (uint8_t s = 0; s < TSC_NPATCH; s++)
        tsc_upload_hw_patch(s, g_bank.bank_patches[s]);
}

/* Load slot into Edit Buffer (discards any unsaved changes!) */
static void tsc_load_slot_to_edit(uint8_t slot)
{
    slot &= 63u;
    g_bank.cur_slot = slot;
    uint8_t ms = g_bank.meta[slot].mod_slot & 63u;
    tsc_copy(g_bank.car, g_bank.bank_patches[slot], TSC_PATCH_BYTES);
    tsc_copy(g_bank.mod, g_bank.bank_patches[ms], TSC_PATCH_BYTES);
    tsc_copy(g_bank.saved_car, g_bank.car, TSC_PATCH_BYTES);
    tsc_copy(g_bank.saved_mod, g_bank.mod, TSC_PATCH_BYTES);
    g_bank.dirty = 0u;
    if (!g_bank.meta[slot].fm_link)
        g_bank.edit_mod = 0u;
    tsc_upload_hw_patch(slot, g_bank.car);
    if (g_bank.meta[slot].fm_link)
        tsc_upload_hw_patch(ms, g_bank.mod);
}

static uint8_t *tsc_active_patch_buf(void)
{
    return (g_bank.edit_mod && g_bank.meta[g_bank.cur_slot].fm_link) ? g_bank.mod : g_bank.car;
}

static void tsc_commit_edit_live(void)
{
    uint8_t s = g_bank.cur_slot;
    uint8_t ms = g_bank.meta[s].mod_slot & 63u;
    g_bank.dirty = (uint8_t)(!tsc_memeq(g_bank.car, g_bank.saved_car, TSC_PATCH_BYTES) ||
                             !tsc_memeq(g_bank.mod, g_bank.saved_mod, TSC_PATCH_BYTES));
    tsc_upload_hw_patch(s, g_bank.car);
    if (g_bank.meta[s].fm_link)
        tsc_upload_hw_patch(ms, g_bank.mod);
}

static void tsc_save_edit_to_slot(uint8_t dst_slot)
{
    dst_slot &= 63u;
    uint8_t ms = g_bank.meta[dst_slot].mod_slot & 63u;
    tsc_copy(g_bank.bank_patches[dst_slot], g_bank.car, TSC_PATCH_BYTES);
    tsc_copy(g_bank.bank_patches[ms], g_bank.mod, TSC_PATCH_BYTES);
    tsc_copy(g_bank.saved_car, g_bank.car, TSC_PATCH_BYTES);
    tsc_copy(g_bank.saved_mod, g_bank.mod, TSC_PATCH_BYTES);
    g_bank.cur_slot = dst_slot;
    g_bank.dirty = 0u;
    tsc_upload_hw_patch(dst_slot, g_bank.car);
    if (g_bank.meta[dst_slot].fm_link)
        tsc_upload_hw_patch(ms, g_bank.mod);
}

static void tsc_revert_edit(void)
{
    tsc_load_slot_to_edit(g_bank.cur_slot);
}

/* =========================================================================
 * USB Mass Storage (FAT12 Virtual Drive "TSC-16" for TSC16.BNK import/export)
 * ========================================================================= */
#define MSC_TOTAL_SECTORS 576u   /* 288 KiB virtual FAT12 drive */
#define MSC_FAT_SECTORS   2u
#define MSC_ROOT_SECTORS  2u
#define MSC_DATA_LBA      (1u + MSC_FAT_SECTORS + MSC_ROOT_SECTORS) /* LBA 5 */
#define MSC_BANK_SECTORS  532u   /* 266 KiB file area for TSC16.BNK */

static uint8_t msc_sec_buf[512];
static uint8_t msc_active;
static uint8_t msc_wrote_any;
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

static const uint8_t *msc_read_cb(uint32_t lba)
{
    tsc_zero(msc_sec_buf, 512u);
    if (lba == 0u) {
        msc_build_boot_sector(msc_sec_buf);
        return msc_sec_buf;
    }
    if (lba >= 1u && lba < 1u + MSC_FAT_SECTORS) {
        static uint8_t fat_tmp[1024];
        tsc_zero(fat_tmp, sizeof fat_tmp);
        fat_tmp[0] = 0xF8u; fat_tmp[1] = 0xFFu; fat_tmp[2] = 0xFFu;
        for (uint32_t i = 0; i < MSC_BANK_SECTORS; i++) {
            uint32_t cl = 2u + i;
            uint16_t nxt = (i + 1u < MSC_BANK_SECTORS) ? (uint16_t)(cl + 1u) : 0xFFFu;
            msc_set_fat12(fat_tmp, cl, nxt);
        }
        tsc_copy(msc_sec_buf, fat_tmp + (lba - 1u) * 512u, 512u);
        return msc_sec_buf;
    }
    if (lba == 1u + MSC_FAT_SECTORS) {
        /* Volume label + TSC16.BNK entry */
        tsc_copy(msc_sec_buf + 0, "TSC-16     ", 11u);
        msc_sec_buf[11] = 0x08u; /* Volume ID */
        tsc_copy(msc_sec_buf + 32, "TSC16   BNK", 11u);
        msc_sec_buf[32 + 11] = 0x20u; /* Archive */
        msc_sec_buf[32 + 26] = 2u;    /* First cluster = 2 */
        uint32_t fsz = MSC_BANK_SECTORS * 512u;
        msc_sec_buf[32 + 28] = (uint8_t)(fsz & 0xFFu);
        msc_sec_buf[32 + 29] = (uint8_t)((fsz >> 8) & 0xFFu);
        msc_sec_buf[32 + 30] = (uint8_t)((fsz >> 16) & 0xFFu);
        msc_sec_buf[32 + 31] = (uint8_t)((fsz >> 24) & 0xFFu);
        return msc_sec_buf;
    }
    if (lba >= MSC_DATA_LBA && lba < MSC_DATA_LBA + MSC_BANK_SECTORS) {
        uint32_t off = (lba - MSC_DATA_LBA) * 512u;
        if (off + 512u <= TSC_BANK_MAX_SZ) {
            const uint8_t *fl = plat_data(TSC_BANK_FLASH + off);
            if (fl) tsc_copy(msc_sec_buf, fl, 512u);
        }
        return msc_sec_buf;
    }
    return msc_sec_buf;
}

static int msc_write_cb(uint32_t lba, const uint8_t *b)
{
    if (lba >= MSC_DATA_LBA && lba < MSC_DATA_LBA + MSC_BANK_SECTORS) {
        uint32_t off = (lba - MSC_DATA_LBA) * 512u;
        if (off + 512u <= TSC_BANK_MAX_SZ) {
            uint32_t addr = TSC_BANK_FLASH + off;
            if ((addr & 0xFFFu) == 0u)
                plat_data_erase(addr);
            plat_data_write(addr, b, 512u);
            msc_wrote_any = 1u;
        }
    }
    return 0;
}

static void msc_flush_cb(void) {}

static const plat_disk_t tsc_msc_disk = {
    .blocks = MSC_TOTAL_SECTORS,
    .read = msc_read_cb,
    .write = msc_write_cb,
    .flush = msc_flush_cb,
    .vendor = "TOYOSHIM",
    .product = "TSC-16 BANK     ",
};

/* Validate and load packed TSC16.BNK from Flash into RAM + Aun Sound Chip */
static int tsc_try_load_bank_from_flash(void)
{
    const uint8_t *base = plat_data(TSC_BANK_FLASH);
    if (!base) return 0;
    uint32_t magic = (uint32_t)base[0] | ((uint32_t)base[1] << 8) |
                     ((uint32_t)base[2] << 16) | ((uint32_t)base[3] << 24);
    if (magic != TSC_BANK_MAGIC) return 0;
    uint32_t pcm_len = (uint32_t)base[8] | ((uint32_t)base[9] << 8) |
                       ((uint32_t)base[10] << 16) | ((uint32_t)base[11] << 24);
    if (pcm_len > 262144u || TSC_PCM_OFF + pcm_len > TSC_BANK_MAX_SZ) return 0;

    /* Copy metadata & 64 patches */
    tsc_copy(g_bank.meta, base + TSC_META_OFF, sizeof(g_bank.meta));
    tsc_copy(g_bank.bank_patches, base + TSC_PTBL_OFF, sizeof(g_bank.bank_patches));
    g_bank.rev_level = base[12];
    g_bank.rev_time = base[13];
    g_bank.rev_damp = base[14];
    g_bank.rev_predly = base[15];
    g_bank.pcm_used_bytes = pcm_len;

    /* Upload Sample Table (target 1) */
    TSC_WRITE_REG(0x050u, 0u); TSC_WRITE_REG(0x051u, 0u); TSC_WRITE_REG(0x052u, 0u);
    TSC_WRITE_REG(0x053u, 1u);
    for (uint32_t i = 0; i < 4096u; i++)
        TSC_WRITE_REG(0x054u, base[TSC_STBL_OFF + i]);

    /* Upload PCM (target 0) */
    TSC_WRITE_REG(0x050u, 0u); TSC_WRITE_REG(0x051u, 0u); TSC_WRITE_REG(0x052u, 0u);
    TSC_WRITE_REG(0x053u, 0u);
    for (uint32_t i = 0; i < pcm_len; i++)
        TSC_WRITE_REG(0x054u, base[TSC_PCM_OFF + i]);

    tsc_upload_all_patches();
    tsc_load_slot_to_edit(0u);
    return 1;
}
