//! Bit-exact differential parity tests comparing the Aun-compiled AArch64 sound core
//! (`AunSoundChip`) against the Rust reference implementation (`tsc_synth::SoundChip`).
//! The core links natively, so these run on macOS Apple Silicon only.
#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

use tsc_synth::BlockOutput;
use tsc_synth_aun::AunSoundChip;

mod scenarios;

use scenarios::AunChip;

impl AunChip for AunSoundChip {
    fn new() -> Self {
        AunSoundChip::new()
    }

    fn write_reg(&mut self, offset: u16, value: u8) {
        AunSoundChip::write_reg(self, offset, value);
    }

    fn read_reg(&mut self, offset: u16) -> u8 {
        AunSoundChip::read_reg(self, offset)
    }

    fn is_voice_active(&mut self, voice: usize) -> bool {
        AunSoundChip::is_voice_active(self, voice)
    }

    fn render_block(&mut self) -> BlockOutput {
        AunSoundChip::render_block(self)
    }
}

parity_tests!(AunSoundChip);
