//! Bit-exact differential parity tests comparing the Aun-compiled WebAssembly
//! (`synth-aun/wasm32.aun` executed in Node.js V8) against the Rust reference
//! implementation (`tsc_synth::SoundChip`).

use std::path::PathBuf;
use std::sync::LazyLock;
use tsc_synth::BlockOutput;

mod aun_build;
mod scenarios;
mod wasm_chip;

use scenarios::AunChip;
use wasm_chip::WasmChip;

static WASM: LazyLock<PathBuf> = LazyLock::new(|| {
    let source = aun_build::repo_root().join("synth-aun/wasm32.aun");
    aun_build::aun_build(&source, "aun-wasm", &["--format", "wasm"]).join("wasm32.wasm")
});

impl AunChip for WasmChip {
    fn new() -> Self {
        WasmChip::load(&WASM)
    }

    fn write_reg(&mut self, offset: u16, value: u8) {
        self.write_reg(offset, value);
    }

    fn read_reg(&mut self, offset: u16) -> u8 {
        self.read_reg(offset)
    }

    fn is_voice_active(&mut self, voice: usize) -> bool {
        self.is_voice_active(voice)
    }

    fn render_block(&mut self) -> BlockOutput {
        self.render_block()
    }
}

parity_tests!(WasmChip);
