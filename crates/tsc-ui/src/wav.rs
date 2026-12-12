//! WAV import/export and waveform processing tools operating on `StandaloneSample`
//! (always relative to sample 0, completely independent of chip SRAM addresses).

use crate::bank::StandaloneSample;
use std::path::Path;

/// Decode a `StandaloneSample`'s raw 8-bit or 16-bit PCM into normalized `f32` samples (`-1.0..=1.0`).
pub fn decode_f32(sample: &StandaloneSample) -> Vec<f32> {
    if sample.is_16bit {
        sample
            .pcm
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
            .collect()
    } else {
        sample
            .pcm
            .iter()
            .map(|&b| (b as i8) as f32 / 128.0)
            .collect()
    }
}

/// Encode normalized `f32` samples into signed 8-bit or little-endian signed 16-bit bytes.
pub fn encode_f32(samples: &[f32], is_16bit: bool) -> Vec<u8> {
    if is_16bit {
        let mut out = Vec::with_capacity(samples.len() * 2);
        for &s in samples {
            let v = (s * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    } else {
        let mut out = Vec::with_capacity(samples.len());
        for &s in samples {
            let v = (s * 127.0).round().clamp(-128.0, 127.0) as i8;
            out.push(v as u8);
        }
        out
    }
}

/// Import an external WAV file (mono or stereo, int or float) into a standalone 16-bit mono sample.
pub fn import_wav(path: &Path) -> Result<StandaloneSample, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("WAV open failed: {e}"))?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported.wav");
    import_wav_bytes(name, &bytes)
}

/// Import WAV bytes (mono or stereo, int or float) into a standalone 16-bit mono sample.
pub fn import_wav_bytes(name: &str, bytes: &[u8]) -> Result<StandaloneSample, String> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(bytes))
        .map_err(|e| format!("WAV decode failed: {e}"))?;
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;

    let mono_f32: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => {
            let raw: Vec<f32> = reader
                .samples::<f32>()
                .collect::<Result<_, _>>()
                .map_err(|e| format!("WAV read failed: {e}"))?;
            mix_to_mono(&raw, channels)
        }
        hound::SampleFormat::Int => {
            let max_val = (1i64 << (spec.bits_per_sample.saturating_sub(1))) as f32;
            let raw: Vec<f32> = reader
                .samples::<i32>()
                .map(|r| r.map(|v| v as f32 / max_val))
                .collect::<Result<_, _>>()
                .map_err(|e| format!("WAV read failed: {e}"))?;
            mix_to_mono(&raw, channels)
        }
    };

    if mono_f32.is_empty() {
        return Err("WAV file contains no samples".to_string());
    }

    let len = mono_f32.len() as u32;
    Ok(StandaloneSample {
        name: name.to_string(),
        pcm: encode_f32(&mono_f32, true),
        is_16bit: true,
        loop_enabled: false,
        ping_pong: false,
        start: 0,
        loop_start: 0,
        loop_end: len,
        source_rate: spec.sample_rate,
        root_note: 69,
        fine_cents: 0,
        pack_16bit: None,
        pack_rate: None,
    })
}

fn mix_to_mono(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    let inv = 1.0 / channels as f32;
    interleaved
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() * inv)
        .collect()
}

/// Encode a `StandaloneSample` to 16-bit mono WAV bytes in memory.
pub fn export_wav_bytes(sample: &StandaloneSample) -> Result<Vec<u8>, String> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: sample.source_rate.max(1),
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut writer = hound::WavWriter::new(&mut cursor, spec)
            .map_err(|e| format!("WAV create failed: {e}"))?;
        for s in decode_f32(sample) {
            let v = (s * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
            writer
                .write_sample(v)
                .map_err(|e| format!("WAV write failed: {e}"))?;
        }
        writer
            .finalize()
            .map_err(|e| format!("WAV finalize failed: {e}"))?;
    }
    Ok(cursor.into_inner())
}

/// Export a `StandaloneSample` back to an external 16-bit mono WAV file.
pub fn export_wav(path: &Path, sample: &StandaloneSample) -> Result<(), String> {
    let bytes = export_wav_bytes(sample)?;
    std::fs::write(path, bytes).map_err(|e| format!("WAV write failed: {e}"))
}

/// Trim PCM to `start..loop_end` and rebase markers to 0.
pub fn trim_to_markers(sample: &mut StandaloneSample) {
    let data = decode_f32(sample);
    let len = data.len() as u32;
    let s = sample.start.min(len);
    let e = sample.loop_end.clamp(s + 1, len).min(len);
    if s >= e {
        return;
    }
    let sliced = &data[s as usize..e as usize];
    sample.pcm = encode_f32(sliced, sample.is_16bit);
    sample.loop_start = sample.loop_start.saturating_sub(s).min((e - s).saturating_sub(1));
    sample.start = 0;
    sample.loop_end = e - s;
}

/// Normalize peak amplitude to -0.1 dBFS.
pub fn normalize(sample: &mut StandaloneSample) {
    let mut data = decode_f32(sample);
    let peak = data.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
    if peak > 1e-6 {
        let gain = 0.99 / peak;
        for v in &mut data {
            *v = (*v * gain).clamp(-1.0, 1.0);
        }
        sample.pcm = encode_f32(&data, sample.is_16bit);
    }
}

/// Remove DC offset.
pub fn remove_dc(sample: &mut StandaloneSample) {
    let mut data = decode_f32(sample);
    if data.is_empty() {
        return;
    }
    let mean = data.iter().sum::<f32>() / data.len() as f32;
    for v in &mut data {
        *v = (*v - mean).clamp(-1.0, 1.0);
    }
    sample.pcm = encode_f32(&data, sample.is_16bit);
}

/// Snap `loop_start` and `loop_end` to the nearest upward zero-crossing within ±256 samples.
pub fn snap_loops_to_zero_crossing(sample: &mut StandaloneSample) {
    let data = decode_f32(sample);
    if data.len() < 4 {
        return;
    }
    let find_nearest = |pos: u32| -> u32 {
        let p = (pos as usize).clamp(1, data.len() - 2);
        let mut best = p;
        let mut best_dist = usize::MAX;
        let lo = p.saturating_sub(256).max(1);
        let hi = (p + 256).min(data.len() - 1);
        for i in lo..hi {
            if data[i - 1] <= 0.0 && data[i] > 0.0 {
                let d = i.abs_diff(p);
                if d < best_dist {
                    best_dist = d;
                    best = i;
                }
            }
        }
        best as u32
    };
    let ls = find_nearest(sample.loop_start);
    let le = find_nearest(sample.loop_end);
    if le > ls {
        sample.loop_start = ls;
        sample.loop_end = le;
    }
}

/// Linearly resample the waveform to `target_rate` Hz and scale markers proportionally.
pub fn resample(sample: &mut StandaloneSample, target_rate: u32) {
    if target_rate == 0 || target_rate == sample.source_rate {
        return;
    }
    let src = decode_f32(sample);
    if src.len() < 2 {
        return;
    }
    let old_rate = sample.source_rate as f64;
    let raw_ratio = (target_rate as f64) / old_rate;

    // For looped samples (especially short 1-2 cycle wavetable/FM loops), snapping the loop
    // length to an integer at an arbitrary ratio shifts pitch by up to +-100+ cents.
    // Snap `ratio` so `new_loop_len / new_rate == orig_loop_len / old_rate` (exact pitch!).
    let orig_loop_len = sample.loop_end.saturating_sub(sample.loop_start);
    let (ratio, effective_rate, fixed_loop_len) = if sample.loop_enabled && orig_loop_len > 0 {
        let new_loop_len = ((orig_loop_len as f64) * raw_ratio)
            .round()
            .max(4.0) as u32;
        let exact_ratio = (new_loop_len as f64) / (orig_loop_len as f64);
        let eff_rate = (old_rate * exact_ratio).round().max(1.0) as u32;
        (exact_ratio, eff_rate, Some(new_loop_len))
    } else {
        (raw_ratio, target_rate, None)
    };

    let dst_len = ((src.len() as f64) * ratio).round().max(2.0) as usize;
    let mut dst = Vec::with_capacity(dst_len);
    for i in 0..dst_len {
        let pos = (i as f64) / ratio;
        let idx = (pos.floor() as usize).min(src.len() - 2);
        let frac = (pos - idx as f64) as f32;
        dst.push(src[idx] * (1.0 - frac) + src[idx + 1] * frac);
    }

    sample.pcm = encode_f32(&dst, sample.is_16bit);
    sample.source_rate = effective_rate;
    let max_idx = dst_len as u32;
    sample.start = ((sample.start as f64) * ratio).round().min((max_idx - 1) as f64) as u32;
    if let Some(new_ll) = fixed_loop_len {
        let ls = ((sample.loop_start as f64) * ratio)
            .round()
            .min(max_idx.saturating_sub(new_ll) as f64) as u32;
        sample.loop_start = ls;
        sample.loop_end = (ls + new_ll).min(max_idx);
    } else {
        sample.loop_start = ((sample.loop_start as f64) * ratio)
            .round()
            .min((max_idx - 1) as f64) as u32;
        sample.loop_end = ((sample.loop_end as f64) * ratio)
            .round()
            .clamp((sample.loop_start + 1) as f64, max_idx as f64) as u32;
    }
}

/// Convert storage format between 16-bit signed and 8-bit signed PCM.
pub fn convert_bit_depth(sample: &mut StandaloneSample, target_16bit: bool) {
    if sample.is_16bit == target_16bit {
        return;
    }
    let data = decode_f32(sample);
    sample.is_16bit = target_16bit;
    sample.pcm = encode_f32(&data, target_16bit);
}
