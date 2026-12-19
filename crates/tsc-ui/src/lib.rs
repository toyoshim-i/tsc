//! Platform-independent TSC-16 UI, patch/bank data model, SRAM packer,
//! and WAV utilities shared by `tsc-vst` and `tsc-web`.

pub mod bank;
pub mod gui;
pub mod presets;
pub mod wav;

/// Virtual program number used when auditioning a `USER 1..N` library patch.
pub const AUDITION_PROGRAM: u8 = 64;

use tsc_synth::SoundChip;

/// Minimal hardware-register sink so `PackedBank` can upload ROM tables to
/// either an in-process chip or a remote AudioWorklet Wasm instance.
pub trait ChipSink {
    fn write_reg(&mut self, offset: u16, value: u8);
    fn is_voice_active(&self, voice: usize) -> bool;
}

impl ChipSink for SoundChip {
    #[inline]
    fn write_reg(&mut self, offset: u16, value: u8) {
        SoundChip::write_reg(self, offset, value);
    }

    #[inline]
    fn is_voice_active(&self, voice: usize) -> bool {
        SoundChip::is_voice_active(self, voice)
    }
}
