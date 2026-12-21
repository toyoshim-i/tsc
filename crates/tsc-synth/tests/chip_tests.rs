use tsc_synth::{
    DataTarget, EgParams, LfoParams, NOISE_SAMPLE, PATCH_SIZE, Patch, SAMPLE_ENTRY_SIZE,
    SampleEntry, SoundChip, reg,
};

fn write_data_via_regs(chip: &mut SoundChip, target: DataTarget, addr: u32, bytes: &[u8]) {
    chip.write_reg(reg::DATA_TGT, target as u8);
    chip.write_reg(reg::DATA_ADDR_0, (addr & 0xFF) as u8);
    chip.write_reg(reg::DATA_ADDR_1, ((addr >> 8) & 0xFF) as u8);
    chip.write_reg(reg::DATA_ADDR_2, ((addr >> 16) & 0xFF) as u8);
    for &b in bytes {
        chip.write_reg(reg::DATA, b);
    }
}

fn load_sine_sample(chip: &mut SoundChip, sample_num: u8, pcm_offset: u32) {
    // 1024-sample 16-bit signed sine wave (L0 = 1024, RATE = 440 * 1024 = 450560)
    let mut pcm_bytes = Vec::with_capacity(1024 * 2);
    for i in 0..1024 {
        let s = (32000.0 * (2.0 * std::f64::consts::PI * (i as f64) / 1024.0).sin()).round() as i16;
        pcm_bytes.extend_from_slice(&s.to_le_bytes());
    }
    write_data_via_regs(chip, DataTarget::Pcm, pcm_offset, &pcm_bytes);

    let entry = SampleEntry {
        start: pcm_offset,
        loop_start: pcm_offset,
        loop_end: pcm_offset + 1024 * 2,
        rate: 440 * 1024,
        flags: SampleEntry::FLAG_LOOP | SampleEntry::FLAG_16BIT,
    };
    write_data_via_regs(
        chip,
        DataTarget::SampleTable,
        (sample_num as u32) * (SAMPLE_ENTRY_SIZE as u32),
        &entry.to_bytes(),
    );
}

fn make_basic_patch(sample: u8) -> Patch {
    let mut p = Patch {
        sample,
        level: 0,
        filter_mode: 0,
        pan: 0,
        send: 0,
        ..Patch::default()
    };
    // EG0: instant attack to 127, sustain at 127, short release
    p.eg[0] = EgParams {
        time: [0, 0, 0, 0, 10],
        level: [127, 127, 127, 127, 0],
        ks: 0,
    };
    for s in &mut p.slots {
        s.eg = 3;
        s.dest = 0;
    }
    p.slots[0] = tsc_synth::registers::Slot {
        eg: 0,
        dest: 1, // Volume
        depth: 127,
    };
    p
}

fn write_pitch(chip: &mut SoundChip, voice: usize, pitch: u16) {
    let le = pitch.to_le_bytes();
    chip.write_reg(reg::voice_reg(voice, reg::voice::PITCH_LO), le[0]);
    chip.write_reg(reg::voice_reg(voice, reg::voice::PITCH_HI), le[1]);
}

#[test]
fn data_port_writes_all_regions() {
    let mut chip = SoundChip::new();
    write_data_via_regs(&mut chip, DataTarget::Pcm, 16, &[1, 2, 3, 4]);
    write_data_via_regs(&mut chip, DataTarget::SampleTable, 32, &[5, 6, 7, 8]);
    write_data_via_regs(&mut chip, DataTarget::Patch, 64, &[9, 10, 11]);
    write_data_via_regs(&mut chip, DataTarget::Seq, 100, &[12, 13]);
    chip.render_block();

    assert_eq!(&chip.pcm()[16..20], &[1, 2, 3, 4]);
    assert_eq!(&chip.sample_table()[32..36], &[5, 6, 7, 8]);
    assert_eq!(&chip.patch_table()[64..67], &[9, 10, 11]);
    assert_eq!(&chip.seq_data()[100..102], &[12, 13]);
}

#[test]
fn sine_wave_a4_frequency_and_determinism() {
    let mut chip_a = SoundChip::new();
    let mut chip_b = SoundChip::new();

    for chip in [&mut chip_a, &mut chip_b] {
        load_sine_sample(chip, 0, 0);
        let patch = make_basic_patch(0);
        write_data_via_regs(chip, DataTarget::Patch, 0, &patch.to_bytes());

        chip.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
        write_pitch(chip, 0, 69 * 256); // A4 = 440 Hz
        chip.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);
    }

    // Render 1 second (1500 blocks = 48000 samples)
    let mut rising_zero_crossings = 0u32;
    let mut prev = 0i16;
    for _ in 0..1500 {
        let a = chip_a.render_block();
        let b = chip_b.render_block();
        assert_eq!(a, b, "Output must be bit-exact deterministic");
        for &s in &a.m {
            if prev <= 0 && s > 0 {
                rising_zero_crossings += 1;
            }
            prev = s;
        }
    }
    assert!(
        (439..=441).contains(&rising_zero_crossings),
        "Expected ~440Hz, got {rising_zero_crossings} Hz"
    );
}

#[test]
fn fm_modulation_and_chained_key_on() {
    let mut chip = SoundChip::new();
    load_sine_sample(&mut chip, 0, 0);

    let mut carrier_patch = make_basic_patch(0);
    carrier_patch.level = 8;
    let mut mod_patch = make_basic_patch(0);
    mod_patch.level = 16;

    write_data_via_regs(&mut chip, DataTarget::Patch, 0, &carrier_patch.to_bytes());
    write_data_via_regs(
        &mut chip,
        DataTarget::Patch,
        PATCH_SIZE as u32,
        &mod_patch.to_bytes(),
    );

    // Voice 0 = modulator, Voice 1 = carrier linked to Voice 0
    chip.write_reg(reg::voice_reg(0, reg::voice::PATCH), 1);
    write_pitch(&mut chip, 0, 69 * 256);
    chip.write_reg(reg::voice_reg(1, reg::voice::PATCH), 0);
    write_pitch(&mut chip, 1, 69 * 256);
    chip.write_reg(reg::voice_reg(1, reg::voice::LINK), 1);

    // Key-on only carrier (voice 1); modulator (voice 0) must auto key-on
    chip.write_reg(reg::voice_reg(1, reg::voice::KEY), 0x80);

    let mut peak = 0i32;
    for _ in 0..20 {
        let out = chip.render_block();
        for &s in &out.m {
            peak = peak.max((s as i32).abs());
        }
    }
    assert!(chip.is_voice_active(0), "Modulator should be active");
    assert!(chip.is_voice_active(1), "Carrier should be active");
    assert!(peak > 5000, "FM carrier should produce audible output");
}

#[test]
fn noise_source_and_key_off_release() {
    let mut chip = SoundChip::new();
    let mut p = Patch {
        sample: NOISE_SAMPLE,
        level: 0,
        ..Patch::default()
    };
    for s in &mut p.slots {
        s.eg = 3;
        s.dest = 0;
    }
    write_data_via_regs(&mut chip, DataTarget::Patch, 0, &p.to_bytes());

    chip.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
    write_pitch(&mut chip, 0, 69 * 256);
    chip.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);

    let out = chip.render_block();
    assert!(out.m.iter().any(|&s| s != 0), "Noise should produce non-zero samples");
    assert!(chip.is_voice_active(0));

    // Without volume EG, noise releases on key-off
    chip.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x00);
    chip.render_block();
    assert!(!chip.is_voice_active(0));
}

#[test]
fn lfo_zero_amp_produces_no_tremolo_attenuation() {
    let mut chip_no_lfo = SoundChip::new();
    let mut chip_zero_amp = SoundChip::new();

    for chip in [&mut chip_no_lfo, &mut chip_zero_amp] {
        load_sine_sample(chip, 0, 0);
    }

    let p_no_lfo = make_basic_patch(0);
    let mut p_zero_amp = make_basic_patch(0);
    p_zero_amp.lfo = LfoParams {
        mode: 0, // sine wave
        rate: 64,
        pitch_depth: 0,
        amp_depth: 127,
        cutoff_depth: 0,
    };
    // EG[2] at level 0 targeting Slot 8 (LFO Amplitude) -> must produce zero attenuation
    p_zero_amp.slots[1] = tsc_synth::registers::Slot {
        eg: 2,
        dest: 8,
        depth: 127,
    };

    write_data_via_regs(&mut chip_no_lfo, DataTarget::Patch, 0, &p_no_lfo.to_bytes());
    write_data_via_regs(&mut chip_zero_amp, DataTarget::Patch, 0, &p_zero_amp.to_bytes());

    for chip in [&mut chip_no_lfo, &mut chip_zero_amp] {
        chip.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
        write_pitch(chip, 0, 69 * 256);
        chip.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);
    }

    for _ in 0..10 {
        assert_eq!(chip_no_lfo.render_block(), chip_zero_amp.render_block());
    }
}

#[test]
fn svf_lowpass_attenuates_high_frequency() {
    let mut chip_thru = SoundChip::new();
    let mut chip_lp = SoundChip::new();

    for chip in [&mut chip_thru, &mut chip_lp] {
        load_sine_sample(chip, 0, 0);
    }

    let p_thru = make_basic_patch(0);
    let mut p_lp = make_basic_patch(0);
    p_lp.filter_mode = 1; // LP
    p_lp.filter_cutoff = 45 * 256; // ~110 Hz cutoff

    write_data_via_regs(&mut chip_thru, DataTarget::Patch, 0, &p_thru.to_bytes());
    write_data_via_regs(&mut chip_lp, DataTarget::Patch, 0, &p_lp.to_bytes());

    for chip in [&mut chip_thru, &mut chip_lp] {
        chip.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
        write_pitch(chip, 0, 93 * 256); // A6 = 1760 Hz (well above 110Hz cutoff)
        chip.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);
    }

    let mut energy_thru = 0i64;
    let mut energy_lp = 0i64;
    for _ in 0..30 {
        let a = chip_thru.render_block();
        let b = chip_lp.render_block();
        for n in 0..32 {
            energy_thru += (a.m[n] as i64).abs();
            energy_lp += (b.m[n] as i64).abs();
        }
    }
    assert!(
        energy_lp * 10 < energy_thru,
        "LP filter should strongly attenuate 1760Hz with 110Hz cutoff (lp={energy_lp}, thru={energy_thru})"
    );
}

#[test]
fn sfx_oneshot_allocation_and_reverb_tail() {
    let mut chip = SoundChip::new();

    // Short 64-sample 16-bit impulse/burst at 48kHz (one-shot)
    let mut pcm_bytes = Vec::with_capacity(64 * 2);
    for i in 0..64 {
        let s: i16 = if i < 32 { 24000 } else { -24000 };
        pcm_bytes.extend_from_slice(&s.to_le_bytes());
    }
    write_data_via_regs(&mut chip, DataTarget::Pcm, 0, &pcm_bytes);
    let entry = SampleEntry {
        start: 0,
        loop_start: 0,
        loop_end: 64 * 2,
        rate: 48_000,
        flags: SampleEntry::FLAG_16BIT, // one-shot
    };
    write_data_via_regs(&mut chip, DataTarget::SampleTable, 0, &entry.to_bytes());

    // Assign voices 14 and 15 to SFX group 0
    let mask = (1u16 << 14) | (1u16 << 15);
    let mask_le = mask.to_le_bytes();
    chip.write_reg(reg::SFX_GROUP_BASE, mask_le[0]);
    chip.write_reg(reg::SFX_GROUP_BASE + 1, mask_le[1]);
    chip.write_reg(reg::SFX_CTRL, 0x80); // group 0, overwrite enabled
    chip.write_reg(reg::SFX_VOLPAN, 0xF0); // vol 15 (0dB), pan 0 (center)
    chip.write_reg(reg::SFX_NUM, 0);

    let b0 = chip.render_block();
    assert!(b0.m.iter().any(|&s| s != 0));
    assert!(chip.is_voice_active(14));

    // After 2 more blocks (total 96 samples > 64), one-shot voice 14 should have ended
    chip.render_block();
    chip.render_block();
    assert!(!chip.is_voice_active(14));

    // Test reverb tail with a voice sending to reverb
    load_sine_sample(&mut chip, 1, 1024);
    let mut p = make_basic_patch(1);
    p.send = 127;
    write_data_via_regs(&mut chip, DataTarget::Patch, 0, &p.to_bytes());

    chip.write_reg(reg::REV_LEVEL, 127);
    chip.write_reg(reg::REV_TIME, 80);
    chip.write_reg(reg::REV_DAMP, 24);
    chip.write_reg(reg::REV_PREDLY, 0);

    chip.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
    write_pitch(&mut chip, 0, 69 * 256);
    chip.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);
    for _ in 0..30 {
        chip.render_block();
    }
    // Key-off and wait for dry voice to finish
    chip.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x00);
    for _ in 0..40 {
        chip.render_block();
    }
    assert!(!chip.is_voice_active(0));

    // Reverb tail should still be ringing in stereo
    let mut tail_energy_l = 0i64;
    let mut tail_energy_r = 0i64;
    for _ in 0..100 {
        let out = chip.render_block();
        for n in 0..32 {
            tail_energy_l += (out.l[n] as i64).abs();
            tail_energy_r += (out.r[n] as i64).abs();
        }
    }
    assert!(tail_energy_l > 1000 && tail_energy_r > 1000);
}

#[test]
fn out_of_range_register_writes_clamp_without_panic() {
    let mut chip = SoundChip::new();
    chip.write_reg(reg::MASTER_VOL, 255);
    chip.write_reg(reg::REV_LEVEL, 255);
    chip.write_reg(reg::REV_TIME, 255);
    chip.write_reg(reg::REV_DAMP, 255);
    chip.write_reg(reg::REV_PREDLY, 255);
    chip.write_reg(reg::voice_reg(0, reg::voice::PATCH), 255);
    chip.write_reg(reg::voice_reg(0, reg::voice::VOLUME), 255);
    chip.write_reg(reg::voice_reg(0, reg::voice::SEND), 255);
    chip.write_reg(reg::voice_reg(0, reg::voice::PAN), 127);
    chip.write_reg(reg::voice_reg(0, reg::voice::FILTER_OFS), 127);

    let _ = chip.render_block();
    assert_eq!(chip.read_reg(reg::SND_STATUS) & 0x80, 0);
    assert_eq!(chip.read_reg(reg::voice_reg(0, reg::voice::PATCH)), 63);
    assert_eq!(chip.read_reg(reg::voice_reg(0, reg::voice::VOLUME)), 127);
}

#[test]
fn eg_key_off_does_not_advance_previous_stage() {
    let mut chip = SoundChip::new();
    load_sine_sample(&mut chip, 0, 0);

    // EG0: INITIAL=0, ATTACK(time=1 -> T=2 blocks) to 127, RELEASE(time=10) to 0.
    // On block 0 (key-on), v = 0.
    // If key-off arrives on block 1, it must enter Release from v = 0 (silent),
    // NOT advance Attack to v = 63*256 first.
    let mut p = make_basic_patch(0);
    p.eg[0] = EgParams {
        time: [0, 1, 0, 0, 10],
        level: [0, 127, 127, 127, 0],
        ks: 0,
    };
    write_data_via_regs(&mut chip, DataTarget::Patch, 0, &p.to_bytes());

    chip.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
    write_pitch(&mut chip, 0, 69 * 256);
    chip.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);
    let b0 = chip.render_block();
    assert!(b0.m.iter().all(|&s| s == 0), "Block 0 should be silent at INITIAL=0");

    // Key-off on block 1: must stay silent (v remains 0 during Release 0 -> 0).
    chip.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x00);
    let b1 = chip.render_block();
    assert!(
        b1.m.iter().all(|&s| s == 0),
        "Key-off block must not advance Attack before entering Release"
    );
}

#[test]
fn sfx_clears_loop_flags_and_overwrites_send() {
    let mut chip = SoundChip::new();

    // 64-sample 16-bit sample WITH loop + ping-pong flags set
    let mut pcm_bytes = Vec::with_capacity(64 * 2);
    for _ in 0..64 {
        pcm_bytes.extend_from_slice(&16000i16.to_le_bytes());
    }
    write_data_via_regs(&mut chip, DataTarget::Pcm, 0, &pcm_bytes);
    let entry = SampleEntry {
        start: 0,
        loop_start: 0,
        loop_end: 64 * 2,
        rate: 48_000,
        flags: SampleEntry::FLAG_LOOP | SampleEntry::FLAG_PING_PONG | SampleEntry::FLAG_16BIT,
    };
    write_data_via_regs(&mut chip, DataTarget::SampleTable, 0, &entry.to_bytes());

    let mask = (1u16 << 15).to_le_bytes();
    chip.write_reg(reg::SFX_GROUP_BASE, mask[0]);
    chip.write_reg(reg::SFX_GROUP_BASE + 1, mask[1]);
    chip.write_reg(reg::SFX_CTRL, 0x00);
    chip.write_reg(reg::SFX_VOLPAN, 0xF0);
    chip.write_reg(reg::SFX_NUM, 0);

    chip.render_block();
    assert!(chip.is_voice_active(15));
    assert_eq!(chip.read_reg(reg::voice_reg(15, reg::voice::SEND)), 0);

    // Must terminate as one-shot despite loop flags in sample table
    chip.render_block();
    chip.render_block();
    assert!(
        !chip.is_voice_active(15),
        "SFX must ignore sample loop flags and terminate as one-shot"
    );
}

#[test]
fn data_port_respects_arrival_order_within_block() {
    let mut chip = SoundChip::new();
    load_sine_sample(&mut chip, 0, 0);

    // Patch 0 starts silent (LEVEL=127 -> att=4064, or invalid sample 1)
    let mut silent_patch = make_basic_patch(1); // sample 1 has rate=0 (invalid)
    silent_patch.level = 127;
    write_data_via_regs(&mut chip, DataTarget::Patch, 0, &silent_patch.to_bytes());
    chip.render_block();

    // In the SAME block: first KEY-ON with Patch 0 (invalid sample 1),
    // THEN overwrite Patch 0 via DATA port with valid loud sine sample 0.
    chip.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
    write_pitch(&mut chip, 0, 69 * 256);
    chip.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);

    let loud_patch = make_basic_patch(0);
    write_data_via_regs(&mut chip, DataTarget::Patch, 0, &loud_patch.to_bytes());

    let out = chip.render_block();
    assert!(
        !chip.is_voice_active(0) && out.m.iter().all(|&s| s == 0),
        "KEY arrived before DATA rewrite, so old Patch 0 must be used"
    );

    // Next key-on uses the newly written Patch 0
    chip.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);
    let out2 = chip.render_block();
    assert!(chip.is_voice_active(0) && out2.m.iter().any(|&s| s != 0));
}

#[test]
fn voice_reg_readback_and_data_port_oob_error() {
    let mut chip = SoundChip::new();
    chip.write_reg(reg::voice_reg(3, reg::voice::VOLUME), 100);
    chip.write_reg(reg::voice_reg(3, reg::voice::PATCH), 200); // clamped to 63
    // Immediate readback before render_block()
    assert_eq!(chip.read_reg(reg::voice_reg(3, reg::voice::VOLUME)), 100);
    assert_eq!(chip.read_reg(reg::voice_reg(3, reg::voice::PATCH)), 63);

    // Out-of-bounds write to Patch table (>= 4096 bytes) sets SND_STATUS.ERROR
    write_data_via_regs(&mut chip, DataTarget::Patch, 5000, &[0xAA]);
    chip.render_block();
    assert_ne!(chip.read_reg(reg::SND_STATUS) & 0x80, 0);

    // Next write to sound block clears ERROR
    chip.write_reg(reg::MASTER_VOL, 127);
    chip.render_block();
    assert_eq!(chip.read_reg(reg::SND_STATUS) & 0x80, 0);

    // Reserved voice offsets (+13..=+15) must always read as 0
    for field in 13..=15 {
        chip.write_reg(reg::voice_reg(0, field), 0xFF);
        assert_eq!(chip.read_reg(reg::voice_reg(0, field)), 0);
    }
}

#[test]
fn redundant_key_off_during_release_does_not_freeze_eg() {
    let mut chip = SoundChip::new();
    load_sine_sample(&mut chip, 0, 0);
    let p = make_basic_patch(0); // Release time = 10 -> ~3 blocks
    write_data_via_regs(&mut chip, DataTarget::Patch, 0, &p.to_bytes());

    chip.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
    write_pitch(&mut chip, 0, 69 * 256);
    chip.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);
    chip.render_block();
    assert!(chip.is_voice_active(0));

    // Repeatedly send KEY = 0x00 every block; release must still finish and free voice
    for _ in 0..20 {
        chip.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x00);
        chip.render_block();
    }
    assert!(
        !chip.is_voice_active(0),
        "Redundant KEY=0x00 during Release must not stall EG release"
    );
}

#[test]
fn no_vol_eg_looped_sample_sustains_until_key_off() {
    let mut chip = SoundChip::new();

    // 64-sample 16-bit sample WITH loop + ping-pong flags set
    let mut pcm_bytes = Vec::with_capacity(64 * 2);
    for _ in 0..64 {
        pcm_bytes.extend_from_slice(&16000i16.to_le_bytes());
    }
    write_data_via_regs(&mut chip, DataTarget::Pcm, 0, &pcm_bytes);
    let entry = SampleEntry {
        start: 0,
        loop_start: 0,
        loop_end: 64 * 2,
        rate: 48_000,
        flags: SampleEntry::FLAG_LOOP | SampleEntry::FLAG_PING_PONG | SampleEntry::FLAG_16BIT,
    };
    write_data_via_regs(&mut chip, DataTarget::SampleTable, 0, &entry.to_bytes());

    // Patch with NO Volume EG (dest 1) assigned
    let mut p = make_basic_patch(0);
    for s in &mut p.slots {
        s.eg = 3;
        s.dest = 0;
        s.depth = 0;
    }
    write_data_via_regs(&mut chip, DataTarget::Patch, 0, &p.to_bytes());

    chip.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
    write_pitch(&mut chip, 0, 69 * 256); // 1:1 playback at 48 kHz -> 64 samples = 2 blocks
    chip.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);

    // While key is held, looped PCM keeps looping past 64 samples
    for _ in 0..4 {
        let b = chip.render_block();
        assert!(chip.is_voice_active(0));
        assert!(b.m.iter().any(|&s| s != 0));
    }

    // Key-off releases immediately (same as noise without Vol EG)
    chip.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x00);
    chip.render_block();
    assert!(
        !chip.is_voice_active(0),
        "Looped PCM without Volume EG must stop immediately on key-off"
    );
}

#[test]
fn q10_22_increment_preserves_pitch_above_750hz_with_pitch_eg() {
    let measure_zero_crossings = |midi_note: u16| -> usize {
        let mut chip = SoundChip::new();
        load_sine_sample(&mut chip, 0, 0); // 1024-sample 1-cycle sine (RATE = 450,560 Hz)

        let mut p = make_basic_patch(0);
        // Add EG0 -> Pitch (+127 = +4 octaves): C4 -> C8 (~4186 Hz), E4 -> E8 (~5274 Hz)
        p.slots[1].eg = 0;
        p.slots[1].dest = 2;
        p.slots[1].depth = 127;
        write_data_via_regs(&mut chip, DataTarget::Patch, 0, &p.to_bytes());

        chip.write_reg(reg::voice_reg(0, reg::voice::PATCH), 0);
        write_pitch(&mut chip, 0, midi_note * 256);
        chip.write_reg(reg::voice_reg(0, reg::voice::KEY), 0x80);

        let mut prev = 0i16;
        let mut zc = 0usize;
        for _ in 0..30 {
            let b = chip.render_block();
            for &s in &b.m {
                if prev <= 0 && s > 0 {
                    zc += 1;
                }
                prev = s;
            }
        }
        zc
    };

    let zc_c4 = measure_zero_crossings(60); // ~4186 Hz over 20 ms -> ~83 cycles
    let zc_e4 = measure_zero_crossings(64); // ~5274 Hz over 20 ms -> ~105 cycles
    assert!(
        zc_c4 > 70 && zc_c4 < 95,
        "Expected ~83 cycles for C8, got {zc_c4}"
    );
    assert!(
        zc_e4 > zc_c4 + 15,
        "Expected E8 ({zc_e4}) to be distinctly higher than C8 ({zc_c4})"
    );
}

#[test]
fn synth_core_telemetry_and_idle_sequencer_isolation() {
    let mut chip = SoundChip::new();
    load_sine_sample(&mut chip, 0, 0);
    let p = make_basic_patch(0);
    write_data_via_regs(&mut chip, DataTarget::Patch, 0, &p.to_bytes());

    // Before key-on: all telemetry and sequencer registers must read 0.
    assert_eq!(chip.read_reg(reg::VOICE_ACTIVE_LO), 0);
    assert_eq!(chip.read_reg(reg::VOICE_ACTIVE_HI), 0);
    assert_eq!(chip.read_reg(reg::MASTER_PEAK_M), 0);
    assert_eq!(chip.read_reg(reg::VOICE_TRIG_SEQ_BASE), 0);
    for off in 0x060..=0x07Fu16 {
        assert_eq!(chip.read_reg(off), 0, "seq reg {off:#x} must be 0 when idle");
    }

    // Trigger voice 3 (A4).
    chip.write_reg(reg::voice_reg(3, reg::voice::PATCH), 0);
    write_pitch(&mut chip, 3, 69 * 256);
    chip.write_reg(reg::voice_reg(3, reg::voice::KEY), 0x80);

    // Side-effect-free read before block render doesn't crash or advance counters.
    assert_eq!(chip.read_reg(reg::SCOPE_SEQ), 0);

    let mut last_blk = tsc_synth::BlockOutput::default();
    for _ in 0..8 {
        last_blk = chip.render_block();
    }

    assert_eq!(chip.read_reg(reg::VOICE_ACTIVE_LO), 1 << 3);
    assert_eq!(chip.read_reg(reg::VOICE_ACTIVE_HI), 0);
    assert_eq!(chip.read_reg(reg::SCOPE_SEQ), 8);
    assert_eq!(chip.read_reg(reg::VOICE_TRIG_SEQ_BASE + 3), 1);
    let meter3 = chip.read_reg(reg::VOICE_METER_BASE + 3);
    assert_ne!(meter3 & 0x80, 0, "voice 3 active bit must be set");
    assert!(
        (meter3 & 0x7F) > 100,
        "voice 3 meter level expected >100, got {}",
        meter3 & 0x7F
    );
    assert!(chip.read_reg(reg::MASTER_PEAK_M) > 80);
    // Latest 16 bytes of SCOPE_WAVE match out_m[2*i] >> 8 of last block.
    for i in 0..16 {
        let expected = ((last_blk.m[i * 2] >> 8) as i8) as u8;
        assert_eq!(chip.read_reg(reg::SCOPE_WAVE_BASE + 48 + i as u16), expected);
    }
    // Sequencer telemetry remains strictly 0 in direct mode.
    for off in 0x060..=0x07Fu16 {
        assert_eq!(chip.read_reg(off), 0);
    }

    // Key off and render until release finishes and peak decays.
    chip.write_reg(reg::voice_reg(3, reg::voice::KEY), 0x00);
    for _ in 0..320 {
        chip.render_block();
    }
    assert_eq!(chip.read_reg(reg::VOICE_ACTIVE_LO), 0);
    assert_eq!(chip.read_reg(reg::VOICE_METER_BASE + 3) & 0x80, 0);
    assert_eq!(chip.read_reg(reg::VOICE_METER_BASE + 3) & 0x7F, 0);
    assert_eq!(chip.read_reg(reg::MASTER_PEAK_M), 0);
    // Repeated reads never alter VOICE_TRIG_SEQ.
    assert_eq!(chip.read_reg(reg::VOICE_TRIG_SEQ_BASE + 3), 1);
    assert_eq!(chip.read_reg(reg::VOICE_TRIG_SEQ_BASE + 3), 1);
}
