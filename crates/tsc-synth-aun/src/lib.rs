//! Safe Rust FFI wrapper around the Aun-compiled AArch64 TSC-16 sound core.
//! The core links natively on macOS Apple Silicon only; elsewhere this crate is empty and just
//! hosts the Wasm and pi32v2 parity tests.
#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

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
}

/// Multi-instance, thread-safe virtual sound chip powered by the Aun-compiled AArch64 core.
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
}

impl Drop for AunSoundChip {
    fn drop(&mut self) {
        unsafe {
            dealloc(self.ptr, self.layout);
        }
    }
}
