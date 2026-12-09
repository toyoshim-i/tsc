use tsc_synth::SoundChip;
use tsc_vst::bank::{PatchSet, StandalonePatch, StandaloneSample};
use tsc_vst::router::MidiRouter;
use tsc_vst::wav;

#[test]
fn packer_deduplicates_samples_and_computes_sram_offsets() {
    let mut set = PatchSet::default_bank();
    // Default bank has 26 factory patches (00..=25); 3 of them (00..=02) are 2-op FM
    // with embedded modulators, packing into 29 hardware patch entries.
    // All 3 FM patches (carriers & modulators) share Sample 0 (Sine_1024),
    // and patch 17 is Noise (255).
    let packed = set.pack();
    assert!(!packed.overflow_pcm);
    assert!(!packed.overflow_samples);
    assert!(!packed.overflow_patches);
    assert_eq!(packed.used_patches, 29);
    assert!(
        packed.used_pcm_bytes < 128 * 1024,
        "Factory bank should stay compact (<128KB), got {} bytes",
        packed.used_pcm_bytes
    );
    // FM patches 0..=2 (carriers + embedded modulators) all deduplicate onto Sample 0 (Sine_1024)
    assert_eq!(packed.patch_to_sample[0], Some(0));
    assert_eq!(packed.patch_to_sample[1], Some(0));
    assert_eq!(packed.patch_to_sample[2], Some(0));
    assert!(packed.slot_mod_hw[0].is_some());
    assert!(packed.slot_mod_hw[1].is_some());
    assert!(packed.slot_mod_hw[2].is_some());
    assert_eq!(packed.samples[0].ref_patches, vec![0, 1, 2]);
    // Patch 17 is Noise (sample 255)
    assert_eq!(packed.patch_to_sample[17], Some(255));
    // Every 16-bit sample must be even-aligned in SRAM
    for s in &packed.samples {
        if s.is_16bit {
            assert_eq!(s.sram_offset % 2, 0, "16-bit sample {} must be even-aligned", s.name);
        }
    }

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
        pack_16bit: None,
        pack_rate: None,
    };
    let mut p30 = StandalonePatch::default_sine("Odd8Patch");
    p30.sample = Some(odd_8bit);
    set.patches[30] = Some(p30);
    let mut p31 = StandalonePatch::default_sine("Extra16");
    if let Some(s) = &mut p31.sample {
        s.pcm[0] ^= 1; // make distinct from Sine_1024
    }
    set.patches[31] = Some(p31);

    let packed2 = set.pack();
    let last = packed2.samples.last().unwrap();
    assert_eq!(last.sram_offset % 2, 0, "16-bit sample after odd 8-bit must be even-aligned");

    // Two patches with identical PCM bytes but different loop_start / root_note must share SRAM bytes
    let pcm_bytes_before = packed2.used_pcm_bytes;
    let mut p32 = set.patches[0].clone().unwrap();
    p32.name = "SineDiffLoop".to_string();
    p32.fm_mod = None;
    if let Some(s) = &mut p32.sample {
        s.loop_start = 128;
        s.root_note = 60;
    }
    set.patches[32] = Some(p32);
    let packed3 = set.pack();
    assert_eq!(
        packed3.used_pcm_bytes, pcm_bytes_before,
        "Identical PCM bytes with different loop/root must not duplicate PCM SRAM"
    );
    let s32 = packed3.patch_to_sample[32].unwrap() as usize;
    assert_eq!(
        packed3.samples[s32].sram_offset, packed3.samples[0].sram_offset,
        "Sample table entry must reuse the exact SRAM offset of the shared PCM data"
    );
}

#[test]
fn all_factory_presets_produce_audio() {
    let set = PatchSet::default_bank();
    let packed = set.pack();
    let mut chip = SoundChip::new();
    packed.upload_to_chip(&mut chip);
    let mut router = MidiRouter::new();
    router.sync_from_bank(&set, &packed, &mut chip);

    for patch_idx in 0..26u8 {
        router.trigger_preview(patch_idx, true, &mut chip);
        let mut peak = 0i32;
        for _ in 0..120 {
            let out = chip.render_block();
            for &s in &out.m {
                peak = peak.max((s as i32).abs());
            }
        }
        router.trigger_preview(patch_idx, false, &mut chip);
        for _ in 0..5 {
            chip.render_block();
        }
        assert!(peak > 50, "Factory preset {patch_idx} produced silence (peak={peak})");
    }
}

#[test]
fn router_drives_normal_and_fm_channels_to_audible_output() {
    let set = PatchSet::default_bank();
    let packed = set.pack();
    let mut chip = SoundChip::new();
    packed.upload_to_chip(&mut chip);

    let mut router = MidiRouter::new();
    // Ch 0 (MIDI Ch 1) is FM 2-op (V0 mod -> V1 car)
    router.sync_from_bank(&set, &packed, &mut chip);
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
