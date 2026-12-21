#!/usr/bin/env python3
"""
Stdio MCP (Model Context Protocol, JSON-RPC 2.0) server for controlling and
inspecting the modified blueMSX-TSC16 emulator.

Tools exposed:
  - msx_boot: Load a TSC-16 MSX ROM image and boot for N frames
  - msx_step: Advance emulation by N frames (optionally recording audio)
  - msx_key: Press & release an MSX key (up/down/left/right/space/enter/a-z/0-9/f1-f5)
  - msx_screenshot: Save the current V9938 framebuffer to a PNG file
  - msx_save_wav: Save captured stereo PCM audio to a WAV file and report RMS/peak
  - msx_tsc_regs: Read TSC-16 synth core + sequencer telemetry and voice mirrors
  - msx_reset: Reset the emulated MSX2 machine
"""

from __future__ import annotations

import json
import sys
import traceback
from typing import Any, Dict, Optional

from msx_harness import MsxHarness

_harness: Optional[MsxHarness] = None

TOOLS = [
    {
        "name": "msx_boot",
        "description": "Boot a TSC-16 MSX2 ROM / Flash image in the modified blueMSX core.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "rom_path": {"type": "string", "description": "Path to .rom/.bin Flash image"},
                "machine": {"type": "string", "default": "MSX2", "description": "MSX2 or MSX2+"},
                "frames": {"type": "integer", "default": 120, "description": "Initial frames to run"},
                "record_audio": {"type": "boolean", "default": False},
            },
            "required": ["rom_path"],
        },
    },
    {
        "name": "msx_step",
        "description": "Advance MSX2 emulation by N frames (60 Hz).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "frames": {"type": "integer", "default": 60},
                "record_audio": {"type": "boolean", "default": False},
                "clear_audio": {"type": "boolean", "default": False},
            },
        },
    },
    {
        "name": "msx_key",
        "description": "Press and release an MSX keyboard key.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "key": {"type": "string", "description": "Key name (up, down, left, right, space, enter, a-z, 0-9, f1-f5, etc.)"},
                "hold_frames": {"type": "integer", "default": 4},
                "wait_frames": {"type": "integer", "default": 8},
                "record_audio": {"type": "boolean", "default": False},
            },
            "required": ["key"],
        },
    },
    {
        "name": "msx_screenshot",
        "description": "Save the current MSX2 V9938 video frame as a PNG image.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "output_path": {"type": "string", "description": "Destination PNG file path"},
            },
            "required": ["output_path"],
        },
    },
    {
        "name": "msx_save_wav",
        "description": "Save recorded stereo PCM audio to a WAV file and return RMS/peak stats.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "output_path": {"type": "string", "description": "Destination WAV file path"},
            },
            "required": ["output_path"],
        },
    },
    {
        "name": "msx_tsc_regs",
        "description": "Inspect live TSC-16 synth core telemetry, sequencer telemetry, and 16 voice mirrors.",
        "inputSchema": {"type": "object", "properties": {}},
    },
    {
        "name": "msx_reset",
        "description": "Hard reset the MSX2 machine and TSC-16 cartridge.",
        "inputSchema": {"type": "object", "properties": {}},
    },
]


def _require_harness() -> MsxHarness:
    if _harness is None:
        raise RuntimeError("No ROM booted yet; call msx_boot first.")
    return _harness


def _call_tool(name: str, args: Dict[str, Any]) -> Any:
    global _harness
    if name == "msx_boot":
        if _harness is not None:
            _harness.close()
            _harness = None
        _harness = MsxHarness(
            rom_path=args["rom_path"],
            machine=args.get("machine", "MSX2"),
        )
        frames = int(args.get("frames", 120))
        if frames > 0:
            _harness.step(frames, record_audio=bool(args.get("record_audio", False)))
        return {
            "booted": True,
            "frame": _harness.frame_count,
            "resolution": [_harness.width, _harness.height],
            "sample_rate": _harness.sample_rate,
            "tsc_present": bool(_harness.lib.tscdbg_is_present()),
            "tsc_unlocked": bool(_harness.lib.tscdbg_is_unlocked()),
        }
    h = _require_harness()
    if name == "msx_step":
        if args.get("clear_audio", False):
            h.clear_audio()
        h.step(int(args.get("frames", 60)), record_audio=bool(args.get("record_audio", False)))
        return {"frame": h.frame_count, "audio": h.audio_stats()}
    if name == "msx_key":
        h.press_key(
            args["key"],
            hold_frames=int(args.get("hold_frames", 4)),
            wait_frames=int(args.get("wait_frames", 8)),
            record_audio=bool(args.get("record_audio", False)),
        )
        return {"frame": h.frame_count, "key": args["key"]}
    if name == "msx_screenshot":
        p = h.save_png(args["output_path"])
        return {"path": str(p), "width": h.width, "height": h.height, "frame": h.frame_count}
    if name == "msx_save_wav":
        p = h.save_wav(args["output_path"])
        return {"path": str(p), "audio": h.audio_stats()}
    if name == "msx_tsc_regs":
        return h.tsc_status()
    if name == "msx_reset":
        h.reset()
        return {"reset": True, "frame": h.frame_count}
    raise ValueError(f"Unknown tool: {name}")


def _send(obj: Dict[str, Any]) -> None:
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


def main() -> None:
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        req_id = None
        try:
            req = json.loads(line)
            req_id = req.get("id")
            method = req.get("method", "")
            params = req.get("params") or {}
            if method == "initialize":
                _send(
                    {
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "protocolVersion": "2024-11-05",
                            "capabilities": {"tools": {}},
                            "serverInfo": {"name": "bluemsx-tsc16-mcp", "version": "0.1.0"},
                        },
                    }
                )
            elif method == "notifications/initialized":
                pass
            elif method == "tools/list":
                _send({"jsonrpc": "2.0", "id": req_id, "result": {"tools": TOOLS}})
            elif method == "tools/call":
                res = _call_tool(params["name"], params.get("arguments") or {})
                _send(
                    {
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "content": [{"type": "text", "text": json.dumps(res, indent=2)}],
                            "isError": False,
                        },
                    }
                )
            elif req_id is not None:
                _send(
                    {
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": {"code": -32601, "message": f"Method not found: {method}"},
                    }
                )
        except Exception as e:
            if req_id is not None:
                _send(
                    {
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "content": [{"type": "text", "text": f"ERROR: {e}\n{traceback.format_exc()}"}],
                            "isError": True,
                        },
                    }
                )


if __name__ == "__main__":
    main()
