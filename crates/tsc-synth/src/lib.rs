//! Virtual Cartridge Expansion Sound Chip (bit-exact Rust implementation).
//!
//! Exposes the sound block register interface (`write_reg` / `read_reg`, including direct
//! byte-wise writes to PCM, sample table, patch table, and sequencer SRAM via `DATA_ADDR`,
//! `DATA_TGT`, and `DATA`) and 32-sample block rendering at 48kHz (`render_block`).

pub mod chip;
pub mod registers;
pub mod reverb;
pub mod tables;
pub mod voice;

pub use chip::{BlockOutput, SoundChip};
pub use registers::{
    BLOCK_SIZE, BUILTIN_PCM_SIZE, BUILTIN_SAMPLE_START, DataTarget, EgParams, LfoParams,
    NOISE_SAMPLE, NUM_SLOTS, NUM_VOICES, PATCH_COUNT, PATCH_SIZE, PATCH_TABLE_SIZE, PCM_SIZE,
    PCM_TOTAL_SIZE, Patch, SAMPLE_ENTRY_SIZE, SAMPLE_RATE, SAMPLE_TABLE_ENTRIES, SAMPLE_TABLE_SIZE,
    SEQ_SIZE, SampleEntry, builtin_sample_entry, builtin_sample_name, fill_builtin_pcm, reg, sat16,
};
