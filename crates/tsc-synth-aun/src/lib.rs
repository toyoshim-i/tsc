//! Safe Rust FFI wrapper around the Aun-compiled AArch64 TSC-16 sound core and MIDI engine.
//! The core links natively on AArch64 macOS and Linux; elsewhere this crate is empty and hosts
//! the Wasm and pi32v2 parity tests.
#![cfg(all(any(target_os = "macos", target_os = "linux"), target_arch = "aarch64"))]

use std::alloc::{Layout, alloc_zeroed, dealloc};
use std::ffi::c_void;
use tsc_synth::{BLOCK_SIZE, BlockOutput};

include!(concat!(env!("OUT_DIR"), "/aun_state_size.rs"));

unsafe extern "C" {
    fn aun_state_init(ctx: *mut c_void);
    fn tsc_reset(ctx: *mut c_void);
    fn tsc_write_reg(ctx: *mut c_void, offset: u16, value: u8);
    fn tsc_read_reg(ctx: *mut c_void, offset: u16) -> u8;
    fn tsc_is_voice_active(ctx: *mut c_void, voice: u8) -> bool;
    fn tsc_render_block(
        ctx: *mut c_void,
        out_l: *mut i16,
        out_r: *mut i16,
        out_m: *mut i16,
    );
    fn tsc_midi_reset(ctx: *mut c_void, patch: bool);
    fn tsc_midi_packet(ctx: *mut c_void, event: u32);
    fn tsc_midi_smf_event(ctx: *mut c_void, event: u32);
    fn tsc_midi_smf_stop(ctx: *mut c_void);
    fn tsc_midi_set_bank_header_byte(ctx: *mut c_void, i: u32, val: u8);
    fn tsc_midi_set_bank_meta_byte(ctx: *mut c_void, i: u32, val: u8);
    fn tsc_midi_set_bank_loaded(ctx: *mut c_void, loaded: bool);
    fn tsc_midi_apply_bank(ctx: *mut c_void);
    fn tsc_midi_set_channel_program(ctx: *mut c_void, c: u8, prog: u8);
    fn tsc_midi_has_channel_voices(ctx: *mut c_void, c: u8) -> bool;
    fn tsc_midi_trigger_audition(
        ctx: *mut c_void,
        prog: u8,
        note: u8,
        vel: u8,
        key_on: bool,
    );
}

/// Multi-instance, thread-safe virtual sound chip powered by the Aun-compiled AArch64 core
/// (`aun/synth/core.aun` + `aun/synth/midi.aun`).
pub struct AunSoundChip {
    ptr: *mut u8,
    layout: Layout,
}

unsafe impl Send for AunSoundChip {}

impl Default for AunSoundChip {
    fn default() -> Self {
        Self::new()
    }
}

impl AunSoundChip {
    pub fn new() -> Self {
        let layout = Layout::from_size_align(AUN_STATE_SIZE, 16).expect("valid state layout");
        let ptr = unsafe { alloc_zeroed(layout) };
        assert!(!ptr.is_null(), "failed to allocate Aun state buffer");
        unsafe {
            aun_state_init(ptr as *mut c_void);
            tsc_reset(ptr as *mut c_void);
        }
        Self { ptr, layout }
    }

    pub fn reset(&mut self) {
        unsafe { tsc_reset(self.ptr as *mut c_void) }
    }

    pub fn write_reg(&mut self, offset: u16, value: u8) {
        unsafe { tsc_write_reg(self.ptr as *mut c_void, offset, value) }
    }

    pub fn read_reg(&self, offset: u16) -> u8 {
        unsafe { tsc_read_reg(self.ptr as *mut c_void, offset) }
    }

    pub fn is_voice_active(&self, voice: usize) -> bool {
        if voice >= 16 {
            return false;
        }
        unsafe { tsc_is_voice_active(self.ptr as *mut c_void, voice as u8) }
    }

    pub fn render_block(&mut self) -> BlockOutput {
        let mut out = BlockOutput::default();
        self.render_block_into(&mut out.l, &mut out.r, &mut out.m);
        out
    }

    pub fn render_block_into(
        &mut self,
        out_l: &mut [i16; BLOCK_SIZE],
        out_r: &mut [i16; BLOCK_SIZE],
        out_m: &mut [i16; BLOCK_SIZE],
    ) {
        unsafe {
            tsc_render_block(
                self.ptr as *mut c_void,
                out_l.as_mut_ptr(),
                out_r.as_mut_ptr(),
                out_m.as_mut_ptr(),
            );
        }
    }

    pub fn midi_reset(&mut self, patch: bool) {
        unsafe { tsc_midi_reset(self.ptr as *mut c_void, patch) }
    }

    pub fn midi_packet(&mut self, event: u32) {
        unsafe { tsc_midi_packet(self.ptr as *mut c_void, event) }
    }

    pub fn midi_smf_event(&mut self, event: u32) {
        unsafe { tsc_midi_smf_event(self.ptr as *mut c_void, event) }
    }

    pub fn midi_smf_stop(&mut self) {
        unsafe { tsc_midi_smf_stop(self.ptr as *mut c_void) }
    }

    pub fn midi_set_bank_header_byte(&mut self, i: u32, val: u8) {
        unsafe { tsc_midi_set_bank_header_byte(self.ptr as *mut c_void, i, val) }
    }

    pub fn midi_set_bank_meta_byte(&mut self, i: u32, val: u8) {
        unsafe { tsc_midi_set_bank_meta_byte(self.ptr as *mut c_void, i, val) }
    }

    pub fn midi_set_bank_loaded(&mut self, loaded: bool) {
        unsafe { tsc_midi_set_bank_loaded(self.ptr as *mut c_void, loaded) }
    }

    pub fn midi_apply_bank(&mut self) {
        unsafe { tsc_midi_apply_bank(self.ptr as *mut c_void) }
    }

    pub fn midi_set_channel_program(&mut self, c: u8, prog: u8) {
        unsafe { tsc_midi_set_channel_program(self.ptr as *mut c_void, c, prog) }
    }

    pub fn midi_has_channel_voices(&self, c: u8) -> bool {
        unsafe { tsc_midi_has_channel_voices(self.ptr as *mut c_void, c) }
    }

    pub fn midi_trigger_audition(&mut self, prog: u8, note: u8, vel: u8, key_on: bool) {
        unsafe { tsc_midi_trigger_audition(self.ptr as *mut c_void, prog, note, vel, key_on) }
    }

    /// Uploads a `.tscbnk` binary image (same layout as RP2350 and Wasm) into chip SRAM
    /// and configures the `midi.aun` channel allocation, reverb, master volume, and programs.
    pub fn upload_bank_bnk(&mut self, bnk: &[u8], programs: &[u8; 16], master_vol: u8) {
        assert!(bnk.len() >= 9280, "invalid .tscbnk image");
        let pcm_len = u32::from_le_bytes([bnk[8], bnk[9], bnk[10], bnk[11]]) as usize;
        self.write_bulk(0, 0, &bnk[9280..9280 + pcm_len]);
        self.write_bulk(1, 0, &bnk[5184..9280]);
        self.write_bulk(2, 0, &bnk[1088..5184]);
        for (i, &b) in bnk[0..64].iter().enumerate() {
            self.midi_set_bank_header_byte(i as u32, b);
        }
        for (i, &b) in bnk[64..1088].iter().enumerate() {
            self.midi_set_bank_meta_byte(i as u32, b);
        }
        self.midi_set_bank_loaded(true);
        self.midi_apply_bank();
        self.write_reg(0x040, master_vol & 0x7f);
        for (c, &p) in programs.iter().enumerate() {
            self.midi_set_channel_program(c as u8, p.min(63));
        }
    }

    pub fn write_bulk(&mut self, target: u8, addr: u32, bytes: &[u8]) {
        self.write_reg(0x053, target);
        self.write_reg(0x050, (addr & 0xff) as u8);
        self.write_reg(0x051, ((addr >> 8) & 0xff) as u8);
        self.write_reg(0x052, ((addr >> 16) & 0xff) as u8);
        for &b in bytes {
            self.write_reg(0x054, b);
        }
    }
}

impl Drop for AunSoundChip {
    fn drop(&mut self) {
        unsafe {
            dealloc(self.ptr, self.layout);
        }
    }
}
