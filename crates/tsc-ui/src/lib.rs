//! Platform-independent TSC-16 UI, patch/bank data model, SRAM packer,
//! WAV utilities, and 16-channel MIDI router shared by `tsc-vst` and `tsc-web`.

pub mod bank;
pub mod gui;
pub mod presets;
pub mod router;
pub mod wav;

use tsc_synth::SoundChip;

/// Minimal hardware-register sink so `PackedBank` and `MidiRouter` can drive
/// either an in-process `tsc_synth::SoundChip` (VST) or a remote AudioWorklet
/// Wasm instance (Web).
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
