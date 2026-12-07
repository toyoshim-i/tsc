use tsc_synth::SoundChip;
use tsc_vst::bank::{PatchSet, StandalonePatch, StandaloneSample};
use tsc_vst::router::MidiRouter;
use tsc_vst::wav;

#[test]
fn packer_deduplicates_samples_and_computes_sram_offsets() {
    let mut set = PatchSet::default_bank();
    // Patches 0 ("FM Lead") and 1 ("FM Mod") both share Sine_1024; Patch 2 uses Saw_1024; Patch 3 is Noise
    let packed = set.pack();
    assert!(!packed.overflow_pcm);
    assert!(!packed.overflow_samples);
    assert_eq!(packed.used_patches, 4);
    // Only 2 unique waveforms (Sine_1024 + Saw_1024); Noise uses sample 255
    assert_eq!(packed.used_samples, 2);
    assert_eq!(packed.patch_to_sample[0], Some(0));
    assert_eq!(packed.patch_to_sample[1], Some(0));
    assert_eq!(packed.patch_to_sample[2], Some(1));
    assert_eq!(packed.patch_to_sample[3], Some(255));
    assert_eq!(packed.samples[0].sram_offset, 0);
    assert_eq!(packed.samples[1].sram_offset, 2048);
    assert_eq!(packed.samples[0].ref_patches, vec![0, 1]);

    // Adding an 8-bit odd-length sample followed by a 16-bit sample must even-align the 16-bit sample
    let odd_8bit = StandaloneSample {
        name: "Odd8".to_string(),
        pcm: vec![10, 20, 30], // 3 bytes (odd)
        is_16bit: false,
        loop_enabled: false,
        ping_pong: false,
        start: 0,
        loop_start: 0,
        loop_end: 3,
        source_rate: 24_000,
        root_note: 69,
        fine_cents: 0,
    };
    let mut p4 = StandalonePatch::default_sine("Odd8Patch");
    p4.sample = Some(odd_8bit);
    set.patches[4] = Some(p4);
    let mut p5 = StandalonePatch::default_sine("Extra16");
    if let Some(s) = &mut p5.sample {
        s.pcm[0] ^= 1; // make distinct from Sine_1024
    }
    set.patches[5] = Some(p5);

    let packed2 = set.pack();
    assert_eq!(packed2.used_samples, 4);
    assert_eq!(packed2.samples[3].sram_offset % 2, 0, "16-bit sample must be even-aligned");
}

#[test]
fn router_drives_normal_and_fm_channels_to_audible_output() {
    let set = PatchSet::default_bank();
    let packed = set.pack();
    let mut chip = SoundChip::new();
    packed.upload_to_chip(&mut chip);

    let mut router = MidiRouter::new();
    router.sync_from_bank(&set, &mut chip);

    // Ch 0 (MIDI Ch 1) is FM 2-op (V0 mod -> V1 car)
    router.note_on(0, 69, 100, &mut chip);
    // Ch 1 (MIDI Ch 2) is Normal poly (V4..)
    router.note_on(1, 60, 100, &mut chip);

    let mut peak = 0i32;
    for _ in 0..20 {
        let out = chip.render_block();
        for &s in &out.l {
            peak = peak.max((s as i32).abs());
        }
    }
    assert!(peak > 1000, "Expected audible output from routed MIDI notes, got peak={peak}");

    // Note off releases both notes
    router.note_off(0, 69, &mut chip);
    router.note_off(1, 60, &mut chip);
    for _ in 0..200 {
        chip.render_block();
    }
    assert!(!chip.is_voice_active(1));
}

#[test]
fn wav_processing_and_roundtrip() {
    let mut s = StandaloneSample::builtin_sine_1024();
    s.source_rate = 48_000;
    wav::remove_dc(&mut s);
    wav::normalize(&mut s);
    wav::resample(&mut s, 24_000);
    assert_eq!(s.source_rate, 24_000);
    assert_eq!(s.sample_count(), 512);

    wav::convert_bit_depth(&mut s, false);
    assert!(!s.is_16bit);
    assert_eq!(s.pcm.len(), 512);

    let tmp = std::env::temp_dir().join("tsc_vst_test_roundtrip.wav");
    wav::export_wav(&tmp, &s).expect("export wav");
    let imported = wav::import_wav(&tmp).expect("import wav");
    let _ = std::fs::remove_file(&tmp);
    assert_eq!(imported.source_rate, 24_000);
    assert_eq!(imported.sample_count(), 512);
}
