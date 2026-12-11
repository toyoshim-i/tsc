/* TSC-16 on M-VAVE FM-1 — Platform contract (fm1-base) */
#pragma once
#include <stdint.h>
#include "plat.h"

#define APP_NAME "TSC-16"
#define APP_SPLASH                         /* app_splash(): TSC-16 cartridge icon */
#define APP_BLOCK 256u                     /* 256 frames = 8 x 32-sample TSC-16 blocks (~5.8 ms @ 44.1 kHz) */
#define APP_CANVAS_PX (240u * 76u)         /* ~36.5 KiB strip buffer (fits comfortably alongside 343 KiB AunState) */
#define APP_LOOP                           /* app_loop() polled every main-loop pass (USB Disk Mode) */
#define APP_SYSEX                          /* app_sysex(): GS Voice Reserve (per-MIDI-channel voice pools) */

/* Flash store objects */
enum { OBJ_SETTINGS, OBJ_PANEL, OBJ_NOBJ };
#define APP_STORE_MAP {0xDC000u, 0xDE000u}

/* Platform callbacks */
void app_splash(void);
void app_init(void);
void app_render(int32_t *lr, uint32_t n, uint32_t master_q12);
void app_panic(void);
void app_ui_init(void);
void app_frame(void);
void app_input_only(void);
void app_loop(void);
void app_say(const char *a, const char *b);
int app_sysex(const uint8_t *p, uint32_t n);

#define APP_HOST_EXPECT
int app_expect(const char *what, int *got);
