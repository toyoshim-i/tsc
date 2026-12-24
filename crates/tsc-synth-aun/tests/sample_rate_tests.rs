//! Checks that the 44.1 kHz variant of the Aun core (the one FM-1 ships) sounds like the 48 kHz
//! reference in real time: pitch, envelopes, LFO, filter, noise and reverb must not stretch with
//! the sample rate.
//!
//! The two outputs can never be equal sample by sample, so each test plays the same events on
//! both, converts the 48 kHz output to 44.1 kHz and limits the residual. The reverb delays are
//! whole samples and noise depends on the sampling instants, so those compare measured times.
//!
//! The 44.1 kHz variant is compiled to Wasm because that runs much faster than the pi32v2
//! interpreter. `pi32v2_parity_tests.rs` covers the FM-1 code generation.

use std::f64::consts::PI;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use tsc_synth::registers::Slot;
use tsc_synth::{
    BlockOutput, DataTarget, EgParams, LfoParams, NOISE_SAMPLE, PATCH_SIZE, Patch, SampleEntry,
    SoundChip, reg,
};

mod aun_build;
#[allow(dead_code)]
mod wasm_chip;

use wasm_chip::WasmChip;

const REF_HZ: f64 = 48_000.0;
const DUT_HZ: f64 = 44_100.0;

/// 160 blocks at 48 kHz last exactly as long as 147 blocks at 44.1 kHz. Events are only placed on
/// multiples of this span, so both chips receive them at the same time.
const REF_BLOCKS: usize = 160;
const DUT_BLOCKS: usize = 147;
const SPAN_SECS: f64 = 32.0 * REF_BLOCKS as f64 / REF_HZ;

fn aun_root() -> PathBuf {
    aun_build::repo_root().join("aun")
}

static WASM_44K: LazyLock<PathBuf> = LazyLock::new(|| {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("aun-44k");
    let synth_dir = dir.join("synth");
    fs::create_dir_all(&synth_dir).unwrap();
    fs::copy(aun_root().join("wasm32.aun"), dir.join("wasm32.aun")).unwrap();
    for name in ["mod.aun", "math.aun", "midi.aun"] {
        fs::copy(aun_root().join("synth").join(name), synth_dir.join(name)).unwrap();
    }
    for name in ["core.aun", "tables.aun"] {
        // Take every pi32v2 variant, so a rate-dependent item added later is tested as well.
        let source = fs::read_to_string(aun_root().join("synth").join(name))
            .unwrap()
            .replace("#[cfg(arch = \"pi32v2\")]\n", "")
            .replace("#[cfg(not(arch = \"pi32v2\"))]\n", "#[cfg(any())]\n");
        fs::write(synth_dir.join(name), source).unwrap();
    }
    aun_build::aun_build(
        &dir.join("wasm32.aun"),
        "aun-wasm-44k",
        &["--format", "wasm"],
    )
    .join("wasm32.wasm")
});

// ---------------------------------------------------------------------------
// Playing the same events at both rates
// ---------------------------------------------------------------------------

struct Pair {
    reference: SoundChip,
    dut: WasmChip,
}

/// What both chips played over the same time.
#[derive(Default)]
struct Take {
    reference: Vec<f64>,
    dut: Vec<f64>,
}

impl Pair {
    fn new() -> Self {
        Self {
            reference: SoundChip::new(),
            dut: WasmChip::load(&WASM_44K),
        }
    }

    fn reg(&mut self, offset: u16, value: u8) {
        self.reference.write_reg(offset, value);
        self.dut.write_reg(offset, value);
    }

    fn data(&mut self, target: DataTarget, addr: u32, bytes: &[u8]) {
        self.reg(reg::DATA_TGT, target as u8);
        let le = addr.to_le_bytes();
        self.reg(reg::DATA_ADDR_0, le[0]);
        self.reg(reg::DATA_ADDR_1, le[1]);
        self.reg(reg::DATA_ADDR_2, le[2]);
        for &b in bytes {
            self.reg(reg::DATA, b);
        }
    }

    fn patch(&mut self, num: usize, patch: &Patch) {
        self.data(
            DataTarget::Patch,
            (num * PATCH_SIZE) as u32,
            &patch.to_bytes(),
        );
    }

    fn pitch(&mut self, voice: usize, note: u8) {
        self.reg(reg::voice_reg(voice, reg::voice::PITCH_LO), 0);
        self.reg(reg::voice_reg(voice, reg::voice::PITCH_HI), note);
    }

    fn key(&mut self, voice: usize, on: bool) {
        self.reg(
            reg::voice_reg(voice, reg::voice::KEY),
            if on { 0x80 } else { 0 },
        );
    }

    fn play(&mut self, voice: usize, patch: u8, note: u8) {
        self.reg(reg::voice_reg(voice, reg::voice::PATCH), patch);
        self.pitch(voice, note);
        self.key(voice, true);
    }

    fn render(&mut self, spans: usize, take: &mut Take, channel: fn(&BlockOutput) -> &[i16]) {
        let add = |to: &mut Vec<f64>, block: BlockOutput| {
            to.extend(channel(&block).iter().map(|&s| f64::from(s)));
        };
        for _ in 0..spans * REF_BLOCKS {
            add(&mut take.reference, self.reference.render_block());
        }
        for _ in 0..spans * DUT_BLOCKS {
            add(&mut take.dut, self.dut.render_block());
        }
    }
}

fn mono(block: &BlockOutput) -> &[i16] {
    &block.m
}

fn left(block: &BlockOutput) -> &[i16] {
    &block.l
}

/// Full-level patch whose volume opens quickly and holds.
fn patch(sample: u8) -> Patch {
    let mut p = Patch {
        sample,
        level: 8,
        ..Patch::default()
    };
    p.eg[0] = EgParams {
        time: [0, 16, 0, 0, 16],
        level: [0, 127, 127, 127, 0],
        ks: 0,
    };
    for s in &mut p.slots {
        *s = Slot {
            eg: 3,
            dest: 0,
            depth: 0,
        };
    }
    p.slots[0] = Slot {
        eg: 0,
        dest: 1,
        depth: 127,
    };
    p
}

const SINE: u8 = 240;
const SAW: u8 = 251;

// ---------------------------------------------------------------------------
// Comparing waveforms
// ---------------------------------------------------------------------------

/// Evaluates the 48 kHz `input` at 44.1 kHz instants (Blackman-windowed sinc, 20 kHz cutoff).
fn to_dut_rate(input: &[f64], len: usize) -> Vec<f64> {
    const HALF: isize = 64;
    let cutoff = 2.0 * 20_000.0 / REF_HZ;
    (0..len)
        .map(|n| {
            let pos = n as f64 * REF_HZ / DUT_HZ;
            let center = pos.floor() as isize;
            (center - HALF + 1..=center + HALF)
                .filter_map(|i| {
                    let x = input.get(usize::try_from(i).ok()?)?;
                    let d = pos - i as f64;
                    let w = d / HALF as f64;
                    let window = 0.42 + 0.5 * (PI * w).cos() + 0.08 * (2.0 * PI * w).cos();
                    let arg = PI * cutoff * d;
                    let sinc = if arg.abs() < 1e-9 {
                        1.0
                    } else {
                        arg.sin() / arg
                    };
                    Some(x * cutoff * sinc * window)
                })
                .sum()
        })
        .collect()
}

/// Asserts that the difference stays `limit_db` below the signal in every span on its own, so
/// that slow drift and errors in quiet parts count too.
fn assert_same_sound(take: &Take, limit_db: f64, label: &str) {
    let expected = to_dut_rate(&take.reference, take.dut.len());
    let span = DUT_BLOCKS * 32;
    let mut worst = f64::NEG_INFINITY;
    for (a, b) in expected.chunks(span).zip(take.dut.chunks(span)) {
        let signal: f64 = a.iter().map(|x| x * x).sum();
        let error: f64 = a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum();
        // Below about 1 LSB rms per sample only rounding noise is left.
        worst = worst.max(10.0 * ((error + 1e-9) / signal.max(span as f64 * 1e3)).log10());
    }
    let power = expected.iter().map(|x| x * x).sum::<f64>() / expected.len() as f64;
    assert!(power > 1e4, "[{label}] expected audible output");
    println!("[{label}] worst residual {worst:.1} dB");
    assert!(
        worst < limit_db,
        "[{label}] residual {worst:.1} dB, limit {limit_db} dB"
    );
}

#[test]
fn oscillator_pitch() {
    for note in [33, 69, 93] {
        let mut pair = Pair::new();
        pair.patch(0, &patch(SINE));
        pair.play(0, 0, note);
        // Skip the attack: its one-block gain ramp lasts 0.67 ms or 0.73 ms by design.
        pair.render(1, &mut Take::default(), mono);
        let mut take = Take::default();
        pair.render(10, &mut take, mono);
        assert_same_sound(&take, -40.0, &format!("sine note {note}"));
    }
}

#[test]
fn volume_envelope() {
    let mut p = patch(SINE);
    p.eg[0] = EgParams {
        time: [48, 60, 64, 72, 70],
        level: [0, 127, 96, 64, 0],
        ks: 1,
    };
    let mut pair = Pair::new();
    pair.patch(0, &p);
    pair.play(0, 0, 69);
    let mut take = Take::default();
    pair.render(10, &mut take, mono);
    pair.key(0, false);
    pair.render(6, &mut take, mono);
    assert_same_sound(&take, -25.0, "volume EG");
}

#[test]
fn pitch_envelope_and_portamento() {
    let mut p = patch(SINE);
    p.porta_time = 68;
    p.eg[1] = EgParams {
        time: [0, 56, 60, 0, 20],
        level: [0, 64, 0, 0, 0],
        ks: 0,
    };
    p.slots[1] = Slot {
        eg: 1,
        dest: 2,
        depth: 32,
    };
    let mut pair = Pair::new();
    pair.patch(0, &p);
    pair.play(0, 0, 57);
    let mut take = Take::default();
    pair.render(6, &mut take, mono);
    pair.pitch(0, 69);
    pair.render(8, &mut take, mono);
    // Pitch moves in block steps, which alone leaves a phase error of about -20 dB here.
    assert_same_sound(&take, -15.0, "pitch EG + portamento");
}

#[test]
fn lfo_on_pitch_and_volume() {
    let mut p = patch(SINE);
    p.lfo = LfoParams {
        mode: 1 << 3, // sine, restarted by key-on
        rate: 88,
        pitch_depth: 8,
        amp_depth: 32,
        cutoff_depth: 0,
    };
    let mut pair = Pair::new();
    pair.patch(0, &p);
    pair.play(0, 0, 57);
    let mut take = Take::default();
    pair.render(16, &mut take, mono);
    assert_same_sound(&take, -30.0, "LFO");
}

#[test]
fn filter_cutoff() {
    for mode in 1..=4 {
        for cutoff in [60, 84, 100] {
            let mut p = patch(SAW);
            p.filter_mode = mode;
            p.filter_cutoff = cutoff * 256;
            p.filter_reso = 64;
            p.eg[1] = EgParams {
                time: [0, 64, 64, 0, 20],
                level: [0, 127, 0, 0, 0],
                ks: 0,
            };
            p.slots[1] = Slot {
                eg: 1,
                dest: 3,
                depth: 16,
            };
            let mut pair = Pair::new();
            pair.patch(0, &p);
            pair.play(0, 0, 45);
            let mut take = Take::default();
            pair.render(6, &mut take, mono);
            assert_same_sound(&take, -20.0, &format!("SVF mode {mode} cutoff {cutoff}"));
        }
    }
}

#[test]
fn phase_modulation() {
    let mut modulator = patch(SINE);
    modulator.level = 24;
    modulator.eg[0].time[2] = 64;
    modulator.eg[0].level[2] = 64;
    modulator.eg[0].level[3] = 64;
    let mut pair = Pair::new();
    pair.patch(0, &patch(SINE));
    pair.patch(1, &modulator);
    pair.reg(reg::voice_reg(0, reg::voice::PATCH), 1);
    pair.pitch(0, 69);
    pair.reg(reg::voice_reg(1, reg::voice::LINK), 1);
    pair.play(1, 0, 57);
    pair.render(1, &mut Take::default(), mono);
    let mut take = Take::default();
    pair.render(8, &mut take, mono);
    assert_same_sound(&take, -30.0, "FM pair");
}

// ---------------------------------------------------------------------------
// Comparing measured times
// ---------------------------------------------------------------------------

fn assert_same_time(reference: f64, dut: f64, tolerance: f64, label: &str) {
    let ratio = dut / reference;
    println!("[{label}] 48 kHz: {reference:.5}, 44.1 kHz: {dut:.5}, ratio {ratio:.4}");
    assert!(
        (ratio - 1.0).abs() < tolerance,
        "[{label}] 48 kHz: {reference:.5}, 44.1 kHz: {dut:.5}, ratio {ratio:.4}"
    );
}

#[test]
fn noise_clock() {
    // Two octaves below the base pitch each noise value is held for about four samples.
    let mut pair = Pair::new();
    pair.patch(0, &patch(NOISE_SAMPLE));
    pair.play(0, 0, 45);
    pair.render(1, &mut Take::default(), mono);
    let mut take = Take::default();
    pair.render(10, &mut take, mono);
    let steps_per_sec = |samples: &[f64]| {
        samples.windows(2).filter(|w| w[0] != w[1]).count() as f64 / (10.0 * SPAN_SECS)
    };
    assert_same_time(
        steps_per_sec(&take.reference),
        steps_per_sec(&take.dut),
        0.02,
        "noise steps per second",
    );
}

/// Sends a 10 ms broadband burst into the reverb and returns the left output.
fn reverb_tail(time: u8, damp: u8, predelay: u8, spans: usize) -> Take {
    const PCM_HZ: u32 = 32_000;
    let len = PCM_HZ / 100;
    let mut state = 1u32;
    let pcm: Vec<u8> = (0..len)
        .flat_map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((state >> 16) as i16 / 2).to_le_bytes()
        })
        .collect();
    let mut pair = Pair::new();
    pair.data(DataTarget::Pcm, 0, &pcm);
    let entry = SampleEntry {
        start: 0,
        loop_start: 0,
        loop_end: len * 2,
        rate: PCM_HZ,
        flags: SampleEntry::FLAG_16BIT,
    };
    pair.data(DataTarget::SampleTable, 0, &entry.to_bytes());
    let mut p = patch(0);
    p.level = 0;
    p.eg[0].time = [0; 5];
    p.send = 127;
    pair.patch(0, &p);
    pair.reg(reg::REV_LEVEL, 127);
    pair.reg(reg::REV_TIME, time);
    pair.reg(reg::REV_DAMP, damp);
    pair.reg(reg::REV_PREDLY, predelay);
    pair.play(0, 0, 69);
    let mut take = Take::default();
    pair.render(spans, &mut take, left);
    take
}

#[test]
fn reverb_first_echo() {
    for predelay in [20, 100] {
        let take = reverb_tail(64, 0, predelay, 3);
        // The dry burst is over after 10 ms; the next sound is the first echo.
        let onset = |samples: &[f64], hz: f64| {
            let skip = (0.015 * hz) as usize;
            let at = samples[skip..].iter().position(|s| s.abs() > 200.0);
            (skip + at.expect("an echo")) as f64 / hz
        };
        assert_same_time(
            onset(&take.reference, REF_HZ),
            onset(&take.dut, DUT_HZ),
            0.01,
            &format!("first echo in seconds, predelay {predelay} ms"),
        );
    }
}

/// Time in seconds for the tail to fall by 60 dB, from a line fit to its level in dB.
fn t60(samples: &[f64], hz: f64) -> f64 {
    let window = (SPAN_SECS / 2.0 * hz) as usize;
    let points: Vec<(f64, f64)> = samples
        .chunks_exact(window)
        .enumerate()
        .skip(1)
        .map(|(i, w)| {
            // The truncating fixed-point loop settles on a small constant: measure around it.
            let mean = w.iter().sum::<f64>() / window as f64;
            let power = w.iter().map(|s| (s - mean).powi(2)).sum::<f64>() / window as f64;
            (i as f64 * SPAN_SECS / 2.0, 10.0 * power.log10())
        })
        .take_while(|&(_, db)| db > 26.0) // 20 LSB, well above the idle noise
        .collect();
    assert!(points.len() >= 8, "the tail is too short to measure");
    let n = points.len() as f64;
    let mx = points.iter().map(|p| p.0).sum::<f64>() / n;
    let my = points.iter().map(|p| p.1).sum::<f64>() / n;
    let slope = points.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum::<f64>()
        / points.iter().map(|p| (p.0 - mx).powi(2)).sum::<f64>();
    -60.0 / slope
}

#[test]
fn reverb_decay() {
    for (time, damp) in [(40, 0), (64, 0), (80, 0), (100, 0), (100, 64), (100, 110)] {
        let take = reverb_tail(time, damp, 0, 40);
        assert_same_time(
            t60(&take.reference, REF_HZ),
            t60(&take.dut, DUT_HZ),
            0.03,
            &format!("T60 in seconds, REV_TIME {time}, REV_DAMP {damp}"),
        );
    }
}

// ---------------------------------------------------------------------------
// Every entry of the rate-dependent tables
// ---------------------------------------------------------------------------

/// Reads the 48 kHz and 44.1 kHz variants of a table from `tables.aun`.
fn table_variants(name: &str) -> [Vec<f64>; 2] {
    let source = fs::read_to_string(aun_root().join("synth/tables.aun")).unwrap();
    [
        "#[cfg(not(arch = \"pi32v2\"))]\n",
        "#[cfg(arch = \"pi32v2\")]\n",
    ]
    .map(|cfg| {
        let head = format!("{cfg}pub const {name}: [");
        let (_, rest) = source.split_once(&head).expect(&head);
        let (_, rest) = rest.split_once("= [").unwrap();
        let (values, _) = rest.split_once(']').unwrap();
        values
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(|v| v.trim_end_matches("i32").trim_end_matches("u32"))
            .map(|v| v.parse().unwrap())
            .collect()
    })
}

#[test]
fn table_entries() {
    let [reference, dut] = table_variants("EGT");
    for (i, (r, d)) in reference.iter().zip(&dut).enumerate() {
        assert!((d - r * DUT_HZ / REF_HZ).abs() <= 0.5, "EGT[{i}] = {d}");
    }
    let [reference, dut] = table_variants("LFOINC");
    for (i, (r, d)) in reference.iter().zip(&dut).enumerate() {
        assert!((d - r * REF_HZ / DUT_HZ).abs() <= 0.5, "LFOINC[{i}] = {d}");
    }
    // GT holds the prewarped cutoff tan(pi * fc / fs) in Q28, every quarter semitone.
    for (values, hz) in table_variants("GT").iter().zip([REF_HZ, DUT_HZ]) {
        for (i, v) in values.iter().enumerate() {
            let fc = 440.0 * ((i as f64 / 4.0 - 69.0) / 12.0).exp2();
            let exact = (PI * fc / hz).tan() * f64::from(1 << 28);
            let exact = exact.min(f64::from(i32::MAX));
            assert!((v - exact).abs() <= 2.0, "GT[{i}] at {hz} Hz: {v}, {exact}");
        }
    }
}
