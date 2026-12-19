//! End-to-end verification of the unified Aun MIDI engine (`synth-aun/midi.aun`)
//! compiled to WebAssembly (`wasm32.aun`), exercising factory presets, normal/FM
//! polyphony, note-off release, and Q8 fractional FM modulator pitch offsets.

mod aun_build;
mod wasm_chip;

use std::path::PathBuf;
use std::sync::OnceLock;
use tsc_ui::bank::PatchSet;
use wasm_chip::WasmChip;

fn build_wasm_once() -> &'static PathBuf {
    static WASM: OnceLock<PathBuf> = OnceLock::new();
    WASM.get_or_init(|| {
        let dir = aun_build::aun_build(
            &aun_build::repo_root().join("synth-aun/wasm32.aun"),
            "midi_aun_wasm",
            &[],
        );
        dir.join("wasm32.wasm")
    })
}

fn midi_word(status: u8, d1: u8, d2: u8) -> u32 {
    (((status >> 4) as u32) & 0x0f)
        | ((status as u32) << 8)
        | (((d1 & 0x7f) as u32) << 16)
        | (((d2 & 0x7f) as u32) << 24)
}

fn setup_default_bank() -> WasmChip {
    let wasm = build_wasm_once();
    let set = PatchSet::default_bank();
    let (bnk, _packed) = set.to_fm1_bnk_bytes();
    let mut programs = [0u8; 16];
    for (c, cfg) in set.midi_channels.iter().enumerate() {
        programs[c] = cfg.program.min(63);
    }
    let mut chip = WasmChip::load(&wasm);
    chip.midi_reset(false);
    chip.upload_bank_bnk(&bnk, &programs, set.master_vol.min(127));
    chip
}

#[test]
fn all_factory_presets_produce_audio_via_midi_aun() {
    let mut chip = setup_default_bank();
    for patch_idx in 0..26u8 {
        chip.midi_trigger_audition(patch_idx, 69, 110, true);
        let mut peak = 0i32;
        for _ in 0..120 {
            let out = chip.render_block();
            for &s in &out.m {
                peak = peak.max((s as i32).abs());
            }
        }
        chip.midi_trigger_audition(patch_idx, 69, 0, false);
        for _ in 0..5 {
            chip.render_block();
        }
        assert!(
            peak > 50,
            "Factory preset {patch_idx} produced silence via midi.aun (peak={peak})"
        );
    }
}

#[test]
fn midi_aun_drives_normal_and_fm_channels_and_releases() {
    let mut chip = setup_default_bank();

    // Ch 0 (MIDI Ch 1) is FM 2-op (V0 mod -> V1 car)
    chip.midi_packet(midi_word(0x90, 69, 100));
    // Ch 1 (MIDI Ch 2) is Normal poly (V4..)
    chip.midi_packet(midi_word(0x91, 60, 100));

    let mut peak = 0i32;
    for _ in 0..20 {
        let out = chip.render_block();
        for &s in &out.l {
            peak = peak.max((s as i32).abs());
        }
    }
    assert!(
        peak > 1000,
        "Expected audible output from midi.aun routed MIDI notes, got peak={peak}"
    );

    // Note off releases both notes
    chip.midi_packet(midi_word(0x80, 69, 0));
    chip.midi_packet(midi_word(0x81, 60, 0));
    for _ in 0..200 {
        chip.render_block();
    }
    assert!(!chip.is_voice_active(1));
}

#[test]
fn fm_modulator_pitch_offset_preserves_q8_fraction() {
    let wasm = build_wasm_once();
    let mut set = PatchSet::default_bank();
    // Patch 0 is FM 2-op on Ch 0 (V0 mod -> V1 car).
    // Set modulator pitch offset to ratio x3 = 12 * log2(3) = 19.01955 semitones
    // -> Q8 = round(19.01955 * 256) = 4869 = (19 << 8) + 5.
    let p0 = set.patches[0].as_mut().expect("patch 0 exists");
    let fm = p0.fm_mod.as_mut().expect("patch 0 is FM");
    fm.pitch_offset = 4869;

    let (bnk, _packed) = set.to_fm1_bnk_bytes();
    let mut programs = [0u8; 16];
    for (c, cfg) in set.midi_channels.iter().enumerate() {
        programs[c] = cfg.program.min(63);
    }

    let mut chip = WasmChip::load(&wasm);
    chip.midi_reset(false);
    chip.upload_bank_bnk(&bnk, &programs, set.master_vol.min(127));

    // Trigger note 60 (A4=69 -> C4=60 -> Q8 = 60*256 = 15360)
    chip.midi_packet(midi_word(0x90, 60, 100));

    // Read V0 (modulator) and V1 (carrier) pitch registers (0x100 + v*0x10 + 0x02/0x03)
    let mod_lo = chip.read_reg(0x102) as u16;
    let mod_hi = chip.read_reg(0x103) as u16;
    let mod_pitch = mod_lo | (mod_hi << 8);

    let car_lo = chip.read_reg(0x112) as u16;
    let car_hi = chip.read_reg(0x113) as u16;
    let car_pitch = car_lo | (car_hi << 8);

    assert_eq!(car_pitch, 60 * 256, "carrier pitch should be exact Q8 note 60");
    assert_eq!(
        mod_pitch,
        60 * 256 + 4869,
        "modulator pitch should include exact Q8 fractional offset (+4869 for x3 ratio)"
    );
}
