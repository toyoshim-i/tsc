#include "romMapperTsc16.h"
#include "MediaDb.h"
#include "SlotManager.h"
#include "DeviceManager.h"
#include "Board.h"
#include "AudioMixer.h"
#include "tsc_msx_emu.h"
#include <stdlib.h>
#include <string.h>

#if defined(__GNUC__) || defined(__clang__)
#define TSCDBG_EXPORT __attribute__((visibility("default")))
#else
#define TSCDBG_EXPORT
#endif

typedef struct {
    int deviceHandle;
    int slot;
    int sslot;
    int startPage;
    TscMsxCart* cart;
    Mixer* mixer;
    Int32 mixerHandle;
    UInt32 sampleRate;
    Int32 audioBuf[AUDIO_STEREO_BUFFER_SIZE];
} RomMapperTsc16;

static TscMsxCart* g_active_tsc_cart = NULL;
static Mixer* g_active_tsc_mixer = NULL;

static Int32* tscAudioSync(void* ref, UInt32 count)
{
    RomMapperTsc16* rm = (RomMapperTsc16*)ref;
    UInt32 i;
    if (count > AUDIO_MONO_BUFFER_SIZE) {
        count = AUDIO_MONO_BUFFER_SIZE;
    }
    if (count == 0 || rm->cart == NULL) {
        return rm->audioBuf;
    }
    tsc_msx_render_audio(rm->cart, rm->audioBuf, count, rm->sampleRate);
    /* blueMSX AudioMixer multiplies by volume (~1024) and divides by 4096. */
    for (i = 0; i < count * 2; i++) {
        rm->audioBuf[i] <<= 2;
    }
    return rm->audioBuf;
}

static void tscSetSampleRate(void* ref, UInt32 rate)
{
    RomMapperTsc16* rm = (RomMapperTsc16*)ref;
    rm->sampleRate = rate ? rate : 44100;
}

static UInt8 readMem(void* ref, UInt16 address)
{
    RomMapperTsc16* rm = (RomMapperTsc16*)ref;
    UInt16 fullAddr = address + (UInt16)(rm->startPage * 0x2000);
    if (fullAddr >= 0x5100 && fullAddr <= 0x52FF && tsc_msx_is_unlocked(rm->cart)) {
        mixerSync(rm->mixer);
    }
    return tsc_msx_read(rm->cart, fullAddr);
}

static UInt8 peekMem(void* ref, UInt16 address)
{
    RomMapperTsc16* rm = (RomMapperTsc16*)ref;
    UInt16 fullAddr = address + (UInt16)(rm->startPage * 0x2000);
    return tsc_msx_peek(rm->cart, fullAddr);
}

static void writeMem(void* ref, UInt16 address, UInt8 value)
{
    RomMapperTsc16* rm = (RomMapperTsc16*)ref;
    UInt16 fullAddr = address + (UInt16)(rm->startPage * 0x2000);
    if (fullAddr >= 0x5100 && fullAddr <= 0x52FF && tsc_msx_is_unlocked(rm->cart)) {
        mixerSync(rm->mixer);
    }
    tsc_msx_write(rm->cart, fullAddr, value);
}

static void resetCart(void* ref)
{
    RomMapperTsc16* rm = (RomMapperTsc16*)ref;
    if (rm->cart != NULL) {
        mixerSync(rm->mixer);
        tsc_msx_reset(rm->cart);
    }
}

static void destroyCart(void* ref)
{
    RomMapperTsc16* rm = (RomMapperTsc16*)ref;
    if (g_active_tsc_cart == rm->cart) {
        g_active_tsc_cart = NULL;
        g_active_tsc_mixer = NULL;
    }
    slotUnregister(rm->slot, rm->sslot, rm->startPage);
    deviceManagerUnregister(rm->deviceHandle);
    if (rm->mixer != NULL && rm->mixerHandle >= 0) {
        mixerUnregisterChannel(rm->mixer, rm->mixerHandle);
    }
    if (rm->cart != NULL) {
        tsc_msx_destroy(rm->cart);
    }
    free(rm);
}

int romMapperTsc16Create(const char* filename, UInt8* romData,
                         int size, int slot, int sslot, int startPage)
{
    DeviceCallbacks callbacks = { destroyCart, resetCart, NULL, NULL };
    RomMapperTsc16* rm;
    int i;
    (void)filename;

    if (size <= 0 || romData == NULL) {
        return 0;
    }

    rm = (RomMapperTsc16*)calloc(1, sizeof(RomMapperTsc16));
    if (rm == NULL) {
        return 0;
    }

    rm->slot = slot;
    rm->sslot = sslot;
    rm->startPage = startPage;
    rm->cart = tsc_msx_create(romData, (uint32_t)size);
    if (rm->cart == NULL) {
        free(rm);
        return 0;
    }

    rm->mixer = boardGetMixer();
    rm->sampleRate = mixerGetSampleRate(rm->mixer);
    if (rm->sampleRate == 0) {
        rm->sampleRate = 44100;
    }
    rm->mixerHandle = mixerRegisterChannel(
        rm->mixer,
        MIXER_CHANNEL_MOONSOUND,
        1,
        tscAudioSync,
        tscSetSampleRate,
        rm
    );

    rm->deviceHandle = deviceManagerRegister(ROM_TSC16, &callbacks, rm);
    slotRegister(slot, sslot, startPage, 4, readMem, peekMem, writeMem, destroyCart, rm);
    for (i = 0; i < 4; i++) {
        slotMapPage(slot, sslot, startPage + i, NULL, 0, 0);
    }

    g_active_tsc_cart = rm->cart;
    g_active_tsc_mixer = rm->mixer;
    return 1;
}

/* Debug / MCP inspection exports */
TSCDBG_EXPORT uint8_t tscdbg_is_present(void)
{
    return g_active_tsc_cart != NULL ? 1 : 0;
}

TSCDBG_EXPORT uint8_t tscdbg_is_unlocked(void)
{
    return g_active_tsc_cart != NULL ? tsc_msx_is_unlocked(g_active_tsc_cart) : 0;
}

TSCDBG_EXPORT uint32_t tscdbg_get_page_bank(uint8_t page_idx)
{
    return g_active_tsc_cart != NULL ? tsc_msx_get_page_bank(g_active_tsc_cart, page_idx) : 0;
}

TSCDBG_EXPORT uint8_t tscdbg_read_sound_reg(uint16_t off)
{
    if (g_active_tsc_cart == NULL) {
        return 0;
    }
    if (g_active_tsc_mixer != NULL) {
        mixerSync(g_active_tsc_mixer);
    }
    return tsc_msx_read_sound_reg(g_active_tsc_cart, off);
}
