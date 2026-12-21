#!/usr/bin/env python3
"""
Python ctypes libretro harness for the modified blueMSX TSC-16 core
(`tools/bluemsx-tsc/bluemsx_tsc_libretro.so`).

Provides headless MSX2 booting, keyboard input injection, RGB565->PNG screenshots,
stereo WAV audio capture, and live TSC-16 synth/sequencer telemetry inspection.
"""

from __future__ import annotations

import array
import ctypes
import math
import os
import pathlib
import struct
import wave
from typing import Any, Dict, List, Optional, Tuple

from PIL import Image

REPO_ROOT = pathlib.Path(__file__).resolve().parents[2]
DEFAULT_CORE = REPO_ROOT / "tools" / "bluemsx-tsc" / "bluemsx_tsc_libretro.so"
DEFAULT_SYS_DIR = REPO_ROOT / "tools" / "bluemsx-tsc" / "system" / "bluemsx"
DEFAULT_SHARED_ROMS = pathlib.Path.home() / "czx" / "roms" / "bluemsx" / "Machines" / "Shared Roms"

# Libretro constants
RETRO_ENVIRONMENT_SET_PIXEL_FORMAT = 10
RETRO_ENVIRONMENT_SET_KEYBOARD_CALLBACK = 12
RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY = 9
RETRO_ENVIRONMENT_GET_VARIABLE = 15
RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE = 17
RETRO_ENVIRONMENT_SET_VARIABLES = 16
RETRO_ENVIRONMENT_SET_CORE_OPTIONS = 53
RETRO_ENVIRONMENT_SET_CORE_OPTIONS_INTL = 54
RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY = 31
RETRO_ENVIRONMENT_GET_LOG_INTERFACE = 27
RETRO_ENVIRONMENT_GET_INPUT_BITMASKS = 51 | 0x10000

RETRO_DEVICE_JOYPAD = 1
RETRO_DEVICE_KEYBOARD = 3

RETRO_DEVICE_ID_JOYPAD_B = 0
RETRO_DEVICE_ID_JOYPAD_Y = 1
RETRO_DEVICE_ID_JOYPAD_SELECT = 2
RETRO_DEVICE_ID_JOYPAD_START = 3
RETRO_DEVICE_ID_JOYPAD_UP = 4
RETRO_DEVICE_ID_JOYPAD_DOWN = 5
RETRO_DEVICE_ID_JOYPAD_LEFT = 6
RETRO_DEVICE_ID_JOYPAD_RIGHT = 7
RETRO_DEVICE_ID_JOYPAD_A = 8

# Libretro RETROK_* keycodes
KEY_MAP: Dict[str, int] = {
    "backspace": 8,
    "tab": 9,
    "enter": 13,
    "return": 13,
    "esc": 27,
    "escape": 27,
    "space": 32,
    "up": 273,
    "down": 274,
    "right": 275,
    "left": 276,
    "insert": 277,
    "home": 278,
    "end": 279,
    "pageup": 280,
    "pagedown": 281,
    "f1": 282,
    "f2": 283,
    "f3": 284,
    "f4": 285,
    "f5": 286,
    "delete": 127,
    "+": 43,
    "-": 45,
    "=": 61,
    "[": 91,
    "]": 93,
}
for _c in "abcdefghijklmnopqrstuvwxyz0123456789":
    KEY_MAP[_c] = ord(_c)


class RetroVariable(ctypes.Structure):
    _fields_ = [("key", ctypes.c_char_p), ("value", ctypes.c_char_p)]


class RetroGameInfo(ctypes.Structure):
    _fields_ = [
        ("path", ctypes.c_char_p),
        ("data", ctypes.c_void_p),
        ("size", ctypes.c_size_t),
        ("meta", ctypes.c_char_p),
    ]


class RetroSystemAvInfo(ctypes.Structure):
    _fields_ = [
        ("base_width", ctypes.c_uint),
        ("base_height", ctypes.c_uint),
        ("max_width", ctypes.c_uint),
        ("max_height", ctypes.c_uint),
        ("aspect_ratio", ctypes.c_float),
        ("fps", ctypes.c_double),
        ("sample_rate", ctypes.c_double),
    ]


KEYBOARD_CB_T = ctypes.CFUNCTYPE(
    None, ctypes.c_bool, ctypes.c_uint, ctypes.c_uint32, ctypes.c_uint16
)


class RetroKeyboardCallback(ctypes.Structure):
    _fields_ = [("callback", KEYBOARD_CB_T)]


ENV_CB_T = ctypes.CFUNCTYPE(ctypes.c_bool, ctypes.c_uint, ctypes.c_void_p)
VIDEO_CB_T = ctypes.CFUNCTYPE(
    None, ctypes.c_void_p, ctypes.c_uint, ctypes.c_uint, ctypes.c_size_t
)
AUDIO_SAMPLE_CB_T = ctypes.CFUNCTYPE(None, ctypes.c_int16, ctypes.c_int16)
AUDIO_BATCH_CB_T = ctypes.CFUNCTYPE(
    ctypes.c_size_t, ctypes.POINTER(ctypes.c_int16), ctypes.c_size_t
)
INPUT_POLL_CB_T = ctypes.CFUNCTYPE(None)
INPUT_STATE_CB_T = ctypes.CFUNCTYPE(
    ctypes.c_int16, ctypes.c_uint, ctypes.c_uint, ctypes.c_uint, ctypes.c_uint
)


def ensure_system_dir(sys_dir: pathlib.Path = DEFAULT_SYS_DIR) -> pathlib.Path:
    shared_dst = sys_dir / "Machines" / "Shared Roms"
    if not shared_dst.exists() and DEFAULT_SHARED_ROMS.exists():
        shared_dst.symlink_to(DEFAULT_SHARED_ROMS)
    return sys_dir


class MsxHarness:
    """Headless blueMSX-TSC16 libretro driver."""

    def __init__(
        self,
        rom_path: str | os.PathLike[str],
        machine: str = "MSX2",
        core_path: pathlib.Path = DEFAULT_CORE,
        sys_dir: pathlib.Path = DEFAULT_SYS_DIR,
    ) -> None:
        self.core_path = pathlib.Path(core_path)
        self.sys_dir = ensure_system_dir(pathlib.Path(sys_dir))
        self.rom_path = pathlib.Path(rom_path).resolve()
        self.machine = machine

        self._sys_dir_bytes = str(self.sys_dir).encode("utf-8")
        self._save_dir_bytes = str(self.sys_dir).encode("utf-8")
        self._core_vars: Dict[bytes, bytes] = {
            b"bluemsx_msxtype": machine.encode("utf-8"),
            b"bluemsx_overscan": b"disabled",
            b"bluemsx_vdp_synctype": b"Auto",
            b"bluemsx_nospritelimits": b"OFF",
            b"bluemsx_ym2413_enable": b"disabled",
            b"bluemsx_cartmapper": b"Auto",
            b"bluemsx_auto_rewind_cas": b"ON",
        }

        self.width = 0
        self.height = 0
        self.pitch = 0
        self.pixel_format = 2  # RGB565
        self.last_frame = bytearray()
        self.sample_rate = 44100
        self.fps = 60.0
        self.recording_audio = False
        self.audio_samples = array.array("h")
        self.joypad_state: Dict[int, int] = {}
        self.held_keys: set[int] = set()
        self._kbd_cb: Optional[Any] = None
        self._rom_buf: Optional[ctypes.Array[ctypes.c_char]] = None
        self.frame_count = 0

        self.lib = ctypes.CDLL(str(self.core_path))
        self._bind_api()

        # Keep callback references alive on self
        self._cb_env = ENV_CB_T(self._on_env)
        self._cb_video = VIDEO_CB_T(self._on_video)
        self._cb_audio_sample = AUDIO_SAMPLE_CB_T(self._on_audio_sample)
        self._cb_audio_batch = AUDIO_BATCH_CB_T(self._on_audio_batch)
        self._cb_input_poll = INPUT_POLL_CB_T(self._on_input_poll)
        self._cb_input_state = INPUT_STATE_CB_T(self._on_input_state)

        self.lib.retro_set_environment(self._cb_env)
        self.lib.retro_init()
        self.lib.retro_set_video_refresh(self._cb_video)
        self.lib.retro_set_audio_sample(self._cb_audio_sample)
        self.lib.retro_set_audio_sample_batch(self._cb_audio_batch)
        self.lib.retro_set_input_poll(self._cb_input_poll)
        self.lib.retro_set_input_state(self._cb_input_state)

        # Configure port 0 as RetroKeyboard + Joypad
        self.lib.retro_set_controller_port_device(0, RETRO_DEVICE_KEYBOARD)

        raw = self.rom_path.read_bytes()
        self._rom_buf = ctypes.create_string_buffer(raw, len(raw))
        gi = RetroGameInfo()
        gi.path = str(self.rom_path).encode("utf-8")
        gi.data = ctypes.cast(self._rom_buf, ctypes.c_void_p)
        gi.size = len(raw)
        gi.meta = None

        ok = self.lib.retro_load_game(ctypes.byref(gi))
        if not ok:
            raise RuntimeError(f"blueMSX failed to load ROM: {self.rom_path}")

        av = RetroSystemAvInfo()
        self.lib.retro_get_system_av_info(ctypes.byref(av))
        if av.sample_rate > 0:
            self.sample_rate = int(round(av.sample_rate))
        if av.fps > 0:
            self.fps = av.fps

    def _bind_api(self) -> None:
        L = self.lib
        L.retro_set_environment.argtypes = [ENV_CB_T]
        L.retro_set_video_refresh.argtypes = [VIDEO_CB_T]
        L.retro_set_audio_sample.argtypes = [AUDIO_SAMPLE_CB_T]
        L.retro_set_audio_sample_batch.argtypes = [AUDIO_BATCH_CB_T]
        L.retro_set_input_poll.argtypes = [INPUT_POLL_CB_T]
        L.retro_set_input_state.argtypes = [INPUT_STATE_CB_T]
        L.retro_init.argtypes = []
        L.retro_deinit.argtypes = []
        L.retro_reset.argtypes = []
        L.retro_run.argtypes = []
        L.retro_set_controller_port_device.argtypes = [ctypes.c_uint, ctypes.c_uint]
        L.retro_load_game.argtypes = [ctypes.POINTER(RetroGameInfo)]
        L.retro_load_game.restype = ctypes.c_bool
        L.retro_unload_game.argtypes = []
        L.retro_get_system_av_info.argtypes = [ctypes.POINTER(RetroSystemAvInfo)]

        # Custom TSC-16 debug exports
        L.tscdbg_is_present.argtypes = []
        L.tscdbg_is_present.restype = ctypes.c_uint8
        L.tscdbg_is_unlocked.argtypes = []
        L.tscdbg_is_unlocked.restype = ctypes.c_uint8
        L.tscdbg_get_page_bank.argtypes = [ctypes.c_uint8]
        L.tscdbg_get_page_bank.restype = ctypes.c_uint32
        L.tscdbg_read_sound_reg.argtypes = [ctypes.c_uint16]
        L.tscdbg_read_sound_reg.restype = ctypes.c_uint8

    def _on_env(self, cmd: int, data: int) -> bool:
        if cmd == RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY:
            ptr = ctypes.cast(data, ctypes.POINTER(ctypes.c_char_p))
            ptr[0] = self._sys_dir_bytes
            return True
        if cmd == RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY:
            ptr = ctypes.cast(data, ctypes.POINTER(ctypes.c_char_p))
            ptr[0] = self._save_dir_bytes
            return True
        if cmd == RETRO_ENVIRONMENT_SET_PIXEL_FORMAT:
            fmt = ctypes.cast(data, ctypes.POINTER(ctypes.c_uint))[0]
            self.pixel_format = int(fmt)
            return True
        if cmd == RETRO_ENVIRONMENT_GET_VARIABLE:
            var = ctypes.cast(data, ctypes.POINTER(RetroVariable)).contents
            if var.key in self._core_vars:
                var.value = self._core_vars[var.key]
                return True
            return False
        if cmd == RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE:
            ctypes.cast(data, ctypes.POINTER(ctypes.c_bool))[0] = False
            return True
        if cmd == RETRO_ENVIRONMENT_SET_KEYBOARD_CALLBACK:
            cb_struct = ctypes.cast(data, ctypes.POINTER(RetroKeyboardCallback)).contents
            self._kbd_cb = cb_struct.callback
            return True
        if cmd in (
            RETRO_ENVIRONMENT_SET_VARIABLES,
            RETRO_ENVIRONMENT_SET_CORE_OPTIONS,
            RETRO_ENVIRONMENT_SET_CORE_OPTIONS_INTL,
        ):
            return True
        return False

    def _on_video(self, data: int, width: int, height: int, pitch: int) -> None:
        if not data or width == 0 or height == 0:
            return
        self.width = int(width)
        self.height = int(height)
        self.pitch = int(pitch)
        total = self.pitch * self.height
        self.last_frame = bytearray(ctypes.string_at(data, total))

    def _on_audio_sample(self, left: int, right: int) -> None:
        if self.recording_audio:
            self.audio_samples.append(left)
            self.audio_samples.append(right)

    def _on_audio_batch(self, data: Any, frames: int) -> int:
        if self.recording_audio and frames > 0:
            n = frames * 2
            raw = ctypes.string_at(data, n * 2)
            chunk = array.array("h")
            chunk.frombytes(raw)
            self.audio_samples.extend(chunk)
        return frames

    def _on_input_poll(self) -> None:
        pass

    def _on_input_state(self, port: int, device: int, index: int, id_: int) -> int:
        if port == 0 and device == RETRO_DEVICE_JOYPAD:
            return self.joypad_state.get(id_, 0)
        if device == RETRO_DEVICE_KEYBOARD:
            return 1 if id_ in self.held_keys else 0
        return 0

    def step(self, frames: int = 1, record_audio: bool = False) -> None:
        prev = self.recording_audio
        if record_audio:
            self.recording_audio = True
        try:
            for _ in range(frames):
                self.lib.retro_run()
                self.frame_count += 1
        finally:
            self.recording_audio = prev

    def clear_audio(self) -> None:
        self.audio_samples = array.array("h")

    def reset(self) -> None:
        self.lib.retro_reset()
        self.frame_count = 0

    def set_key(self, key_name: str, down: bool) -> None:
        k = key_name.lower()
        if k not in KEY_MAP:
            raise ValueError(f"Unknown key {key_name!r}; known: {sorted(KEY_MAP)}")
        code = KEY_MAP[k]
        if down:
            self.held_keys.add(code)
        else:
            self.held_keys.discard(code)
        if self._kbd_cb is not None:
            ch = code if 32 <= code <= 126 else 0
            self._kbd_cb(down, code, ch, 0)
        # Also mirror arrow/space to joypad for BIOS/joystick-friendly reads
        joy_map = {
            "up": RETRO_DEVICE_ID_JOYPAD_UP,
            "down": RETRO_DEVICE_ID_JOYPAD_DOWN,
            "left": RETRO_DEVICE_ID_JOYPAD_LEFT,
            "right": RETRO_DEVICE_ID_JOYPAD_RIGHT,
            "space": RETRO_DEVICE_ID_JOYPAD_A,
            "enter": RETRO_DEVICE_ID_JOYPAD_B,
        }
        if k in joy_map:
            self.joypad_state[joy_map[k]] = 1 if down else 0

    def press_key(
        self, key_name: str, hold_frames: int = 4, wait_frames: int = 6, record_audio: bool = False
    ) -> None:
        self.set_key(key_name, True)
        self.step(hold_frames, record_audio=record_audio)
        self.set_key(key_name, False)
        self.step(wait_frames, record_audio=record_audio)

    def get_image(self) -> Image.Image:
        if not self.last_frame or self.width == 0 or self.height == 0:
            raise RuntimeError("No video frame captured yet; call step() first.")
        rgb = bytearray(self.width * self.height * 3)
        out_i = 0
        for y in range(self.height):
            row_off = y * self.pitch
            row = self.last_frame[row_off : row_off + self.width * 2]
            for x in range(0, self.width * 2, 2):
                px = row[x] | (row[x + 1] << 8)
                r = (px >> 11) & 0x1F
                g = (px >> 5) & 0x3F
                b = px & 0x1F
                rgb[out_i] = (r << 3) | (r >> 2)
                rgb[out_i + 1] = (g << 2) | (g >> 4)
                rgb[out_i + 2] = (b << 3) | (b >> 2)
                out_i += 3
        return Image.frombytes("RGB", (self.width, self.height), bytes(rgb))

    def save_png(self, path: str | os.PathLike[str]) -> pathlib.Path:
        out = pathlib.Path(path)
        out.parent.mkdir(parents=True, exist_ok=True)
        self.get_image().save(out)
        return out

    def audio_stats(self) -> Dict[str, Any]:
        n_frames = len(self.audio_samples) // 2
        if n_frames == 0:
            return {"frames": 0, "duration_sec": 0.0, "peak": 0, "rms": 0.0}
        peak = 0
        sq_sum = 0.0
        for s in self.audio_samples:
            a = -s if s < 0 else s
            if a > peak:
                peak = a
            sq_sum += float(s) * float(s)
        rms = math.sqrt(sq_sum / len(self.audio_samples))
        return {
            "frames": n_frames,
            "sample_rate": self.sample_rate,
            "duration_sec": round(n_frames / self.sample_rate, 3),
            "peak": peak,
            "rms": round(rms, 1),
        }

    def save_wav(self, path: str | os.PathLike[str]) -> pathlib.Path:
        out = pathlib.Path(path)
        out.parent.mkdir(parents=True, exist_ok=True)
        with wave.open(str(out), "wb") as wf:
            wf.setnchannels(2)
            wf.setsampwidth(2)
            wf.setframerate(self.sample_rate)
            wf.writeframes(self.audio_samples.tobytes())
        return out

    def tsc_read_reg(self, off: int) -> int:
        return int(self.lib.tscdbg_read_sound_reg(off & 0x1FF))

    def tsc_status(self) -> Dict[str, Any]:
        present = bool(self.lib.tscdbg_is_present())
        if not present:
            return {"present": False}
        r = self.tsc_read_reg
        active_mask = r(0x002) | (r(0x003) << 8)
        seq_type = r(0x060)
        seq_state = r(0x061)
        seq_bpm = r(0x062) | (r(0x063) << 8)
        seq_loop = r(0x064)
        seq_elapsed = r(0x065) | (r(0x066) << 8) | (r(0x067) << 16)
        seq_voice_ch = [r(0x070 + v) for v in range(16)]
        voice_meter = [
            {"active": bool(m & 0x80), "level": m & 0x7F}
            for m in (r(0x080 + v) for v in range(16))
        ]
        voice_trig = [r(0x090 + v) for v in range(16)]
        scope_raw = [r(0x0C0 + i) for i in range(64)]
        scope = [b - 256 if b >= 128 else b for b in scope_raw]
        voices = []
        for v in range(16):
            base = 0x100 + v * 16
            pitch = r(base + 2) | (r(base + 3) << 8)
            voices.append(
                {
                    "v": v,
                    "key": r(base + 0),
                    "patch": r(base + 1),
                    "note": pitch >> 8,
                    "pitch": pitch,
                    "vol": r(base + 4),
                    "pan": r(base + 5) - 256 if r(base + 5) >= 128 else r(base + 5),
                    "link": r(base + 12),
                }
            )
        return {
            "present": True,
            "unlocked": bool(self.lib.tscdbg_is_unlocked()),
            "frame": self.frame_count,
            "page_banks": [int(self.lib.tscdbg_get_page_bank(i)) for i in range(4)],
            "snd_status": r(0x000),
            "voice_active_mask": active_mask,
            "master_peak": {"l": r(0x004), "r": r(0x005), "m": r(0x006)},
            "scope_seq": r(0x007),
            "scope_min_max": [min(scope), max(scope)],
            "seq": {
                "type": seq_type,
                "state": seq_state,
                "bpm": seq_bpm,
                "loop_cnt": seq_loop,
                "elapsed_cs": seq_elapsed,
                "voice_ch": seq_voice_ch,
            },
            "voice_meter": voice_meter,
            "voice_trig_seq": voice_trig,
            "voices": voices,
        }

    def close(self) -> None:
        if self.lib is not None:
            self.lib.retro_unload_game()
            self.lib.retro_deinit()
            self.lib = None
