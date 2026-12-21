#ifndef TSC_MSX_EMU_H
#define TSC_MSX_EMU_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct TscMsxCart TscMsxCart;

/* Create a TSC-16 MSX cartridge backed by a copy of the given Flash image. */
TscMsxCart* tsc_msx_create(const uint8_t* flash_data, uint32_t flash_size);
void tsc_msx_destroy(TscMsxCart* cart);
void tsc_msx_reset(TscMsxCart* cart);

/* CPU memory access in slot space ($4000..=$BFFF). */
uint8_t tsc_msx_read(TscMsxCart* cart, uint16_t addr);
uint8_t tsc_msx_peek(const TscMsxCart* cart, uint16_t addr);
void tsc_msx_write(TscMsxCart* cart, uint16_t addr, uint8_t val);

/* Render `frames` stereo samples (interleaved L, R as Int32 in blueMSX AudioMixer scale)
 * at `sample_rate` Hz (internally synthesized at 48,000 Hz in 32-sample blocks). */
void tsc_msx_render_audio(TscMsxCart* cart, int32_t* out_stereo, uint32_t frames, uint32_t sample_rate);

/* Debugger / MCP inspection helpers (zero side effects). */
uint8_t tsc_msx_read_sound_reg(const TscMsxCart* cart, uint16_t off);
uint32_t tsc_msx_get_page_bank(const TscMsxCart* cart, uint8_t page_idx);
uint8_t tsc_msx_is_unlocked(const TscMsxCart* cart);

#ifdef __cplusplus
}
#endif

#endif /* TSC_MSX_EMU_H */
