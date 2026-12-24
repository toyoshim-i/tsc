//! Bit-exact differential parity tests comparing the Aun-compiled pi32v2 core (M-VAVE FM-1,
//! `aun/fm1_pi32v2.aun`, run in Aun's pi32v2 interpreter) against the Rust reference
//! implementation (`tsc_synth::SoundChip`).
//!
//! The FM-1 core runs at 44.1 kHz and the reference at 48 kHz, so the shipped build can never
//! match it. These tests compile a copy with every rate-dependent item switched to 48 kHz: the
//! constants in `core.aun` and also the tables in `tables.aun`. They cover the pi32v2 code
//! generation and the shared DSP code, not the 44.1 kHz table values or FM-1 hardware errata.

use std::fs;
use std::path::Path;
use std::sync::LazyLock;
use tsc_synth::{BLOCK_SIZE, BlockOutput};

mod aun_build;
#[allow(dead_code)]
#[path = "../../../third_party/aun/crates/aun-pi32v2/tests/support/pi32v2_vm.rs"]
mod pi32v2_vm;
mod scenarios;

use pi32v2_vm::Pi32v2Vm;
use scenarios::AunChip;

const PI32V2: &str = "#[cfg(arch = \"pi32v2\")]\n";
const OTHERS: &str = "#[cfg(not(arch = \"pi32v2\"))]\n";

/// Makes pi32v2 take the 48 kHz variant of exactly the `items` in `file`.
fn use_48khz_items(file: &Path, items: &[&str]) {
    let mut source = fs::read_to_string(file).unwrap();
    for item in items {
        for (cfg, replacement) in [(PI32V2, "#[cfg(any())]\n"), (OTHERS, "")] {
            let from = format!("{cfg}{item}");
            assert_eq!(
                source.matches(&from).count(),
                1,
                "expected one `{from}` in {}",
                file.display()
            );
            source = source.replace(&from, &format!("{replacement}{item}"));
        }
    }
    // A pi32v2 variant not listed above may depend on the rate too: classify it here first.
    assert!(
        !source.contains(PI32V2) && !source.contains(OTHERS),
        "{} has a pi32v2 variant this test does not know",
        file.display()
    );
    fs::write(file, source).unwrap();
}

struct Build {
    asm: String,
    state_size: usize,
}

static BUILD: LazyLock<Build> = LazyLock::new(|| {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("aun-48k");
    let synth_dir = dir.join("synth");
    fs::create_dir_all(&synth_dir).unwrap();
    let aun_root = aun_build::repo_root().join("aun");
    fs::copy(aun_root.join("fm1_pi32v2.aun"), dir.join("fm1_pi32v2.aun")).unwrap();
    for name in ["mod.aun", "core.aun", "math.aun", "tables.aun"] {
        fs::copy(aun_root.join("synth").join(name), synth_dir.join(name)).unwrap();
    }
    use_48khz_items(
        &synth_dir.join("core.aun"),
        &["const SYNTH_FS:", "const REV_PD_PER_MS:"],
    );
    use_48khz_items(
        &synth_dir.join("tables.aun"),
        &[
            "pub const REV_AP_M:",
            "pub const REV_FDN_N:",
            "pub const REV_PSI_INC:",
            "pub const GT:",
            "pub const EGT:",
            "pub const LFOINC:",
            "pub const DAMPT:",
        ],
    );

    let out = aun_build::aun_build(&dir.join("fm1_pi32v2.aun"), "aun-fm1-48k", &["--context"]);
    let header = fs::read_to_string(out.join("fm1_pi32v2.h")).unwrap();
    let state_size = header
        .lines()
        .find_map(|l| l.strip_prefix("#define AUN_STATE_SIZE "))
        .and_then(|v| v.trim().trim_end_matches('u').parse().ok())
        .expect("AUN_STATE_SIZE in the generated header");
    Build {
        asm: fs::read_to_string(out.join("fm1_pi32v2.s")).unwrap(),
        state_size,
    }
});

struct Pi32v2Chip {
    vm: Pi32v2Vm,
    ctx: u32,
    out: u32,
    data: u32,
}

impl Pi32v2Chip {
    fn call(&mut self, name: &str, args: &[u32]) -> u32 {
        let args: Vec<u32> = [self.ctx].iter().chain(args).copied().collect();
        self.vm.call(name, &args)
    }
}

impl AunChip for Pi32v2Chip {
    fn new() -> Self {
        let mut vm = Pi32v2Vm::load(&BUILD.asm);
        let ctx = vm.alloc_host_buf(&vec![0; BUILD.state_size]);
        let out = vm.alloc_host_buf(&[0; BLOCK_SIZE * 2 * 3]);
        let data = vm.alloc_host_buf(&[0; 256]);
        let mut chip = Self { vm, ctx, out, data };
        chip.call("aun_state_init", &[]);
        chip.call("tsc_reset", &[]);
        chip
    }

    fn write_reg(&mut self, offset: u16, value: u8) {
        self.call("tsc_write_reg", &[offset.into(), value.into()]);
    }

    fn write_data_burst(&mut self, tgt: u8, addr: u32, data: &[u8]) {
        assert!(data.len() <= 256);
        for (i, &b) in data.iter().enumerate() {
            self.vm.write_u8(self.data + i as u32, b);
        }
        let (buf, len) = (self.data, data.len() as u32);
        self.call("tsc_write_data", &[tgt.into(), addr, buf, len]);
    }

    fn read_reg(&mut self, offset: u16) -> u8 {
        self.call("tsc_read_reg", &[offset.into()]) as u8
    }

    fn is_voice_active(&mut self, voice: usize) -> bool {
        self.call("tsc_is_voice_active", &[voice as u32]) as u8 != 0
    }

    fn render_block(&mut self) -> BlockOutput {
        let bus = (BLOCK_SIZE * 2) as u32;
        let [l, r, m] = [0, 1, 2].map(|i| self.out + i * bus);
        self.call("tsc_render_block", &[l, r, m]);
        let read =
            |addr: u32| std::array::from_fn(|i| self.vm.read_u16(addr + i as u32 * 2) as i16);
        BlockOutput {
            l: read(l),
            r: read(r),
            m: read(m),
        }
    }
}

parity_tests!(Pi32v2Chip);
