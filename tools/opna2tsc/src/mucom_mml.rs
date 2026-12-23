use std::collections::HashMap;

/// A single compiled musical event on a MUCOM88 channel.
#[derive(Debug, Clone)]
pub enum MmlEvent {
    Tempo(f64),
    Voice(usize),
    Volume(i32),
    VolumeDelta(i32),
    Pan(u8),      // 1 = R, 2 = L, 3 = C
    Detune(i32),  // MUCOM88 D parameter
    SoftLfo {
        delay: u32,
        speed: u32,
        delta: i32,
        count: u32,
    },
    SoftLfoEnable(bool),
    SsgEnv([u8; 6]),
    Note {
        midi: u8,
        /// Duration in ticks (96 ticks = whole note).
        ticks: u32,
        /// Gate duration in ticks (after `q` quantize; equals `ticks` if tied).
        gate_ticks: u32,
        /// True if this note continues from the previous note via `&` tie (no re-trigger).
        tied_from_prev: bool,
    },
    Rest {
        ticks: u32,
    },
    LoopPoint,
}

/// Compiled MUCOM88 song: per-channel event streams (`'A'..'K'`).
#[derive(Debug, Clone)]
pub struct MucomSong {
    pub channels: HashMap<char, Vec<MmlEvent>>,
}

/// Expand nested `[ ... / ... ]N` MUCOM88 loops into a flat MML string.
fn expand_loops(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut out = String::with_capacity(src.len() * 2);

    while i < bytes.len() {
        if bytes[i] == b'[' {
            // Find matching ']'
            let mut depth = 1usize;
            let start = i + 1;
            let mut j = start;
            let mut slash_pos: Option<usize> = None;
            while j < bytes.len() && depth > 0 {
                match bytes[j] {
                    b'[' => depth += 1,
                    b']' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    b'/' if depth == 1 && slash_pos.is_none() => {
                        slash_pos = Some(j);
                    }
                    _ => {}
                }
                j += 1;
            }
            let body_end = j;
            let mut k = (j + 1).min(bytes.len());
            // Parse repeat count (default 2 if omitted)
            let mut count = 0usize;
            let mut has_digits = false;
            while k < bytes.len() && bytes[k].is_ascii_digit() {
                count = count * 10 + (bytes[k] - b'0') as usize;
                has_digits = true;
                k += 1;
            }
            if !has_digits || count == 0 {
                count = 2;
            }
            let inner = &src[start..body_end];
            if let Some(sp) = slash_pos {
                let rel_sp = sp - start;
                let before = expand_loops(&inner[..rel_sp]);
                let after = expand_loops(&inner[rel_sp + 1..]);
                for rep in 0..count {
                    out.push_str(&before);
                    if rep + 1 < count {
                        out.push_str(&after);
                    }
                }
            } else {
                let expanded = expand_loops(inner);
                for _ in 0..count {
                    out.push_str(&expanded);
                }
            }
            i = k;
        } else {
            out.push(bytes[i] as char);
            i += 1;
        }
    }
    out
}

fn parse_int(bytes: &[u8], i: &mut usize) -> Option<i32> {
    let start = *i;
    let mut neg = false;
    if *i < bytes.len() && (bytes[*i] == b'-' || bytes[*i] == b'+') {
        neg = bytes[*i] == b'-';
        *i += 1;
    }
    let mut val = 0i32;
    let mut has_d = false;
    while *i < bytes.len() && bytes[*i].is_ascii_digit() {
        val = val * 10 + (bytes[*i] - b'0') as i32;
        has_d = true;
        *i += 1;
    }
    if !has_d {
        *i = start;
        None
    } else {
        Some(if neg { -val } else { val })
    }
}

fn parse_length_ticks(bytes: &[u8], i: &mut usize, count_per_whole: u32, default_ticks: u32) -> u32 {
    let mut base = default_ticks;
    if let Some(n) = parse_int(bytes, i) {
        if n > 0 {
            base = (count_per_whole / (n as u32)).max(1);
        }
    }
    let mut total = base;
    let mut add = base / 2;
    while *i < bytes.len() && bytes[*i] == b'.' {
        total += add;
        add /= 2;
        *i += 1;
    }
    total
}

/// Compile a MUCOM88 MML string into a flat list of `MmlEvent`s.
///
/// Crucially, MUCOM88's compiler tracks `o` (`>` / `<`) and `v` (`(` / `)`) at **compile time**
/// and emits absolute octave/volume events into loop bodies, rather than expanding loops as raw text.
/// That is why patterns like `[<e8>ee<]4` and `[b8>bb]4` in `disco1.muc` stay in the bass octave
/// instead of drifting down to `o0` or up to `o6`!
fn compile_mml_slice(
    ch: char,
    src: &str,
    count_per_whole: &mut u32,
    default_ticks: &mut u32,
    octave: &mut i32,
    vol: &mut i32,
    quantize: &mut u32,
    pending_tie: &mut bool,
) -> Vec<MmlEvent> {
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut events = Vec::new();

    while i < bytes.len() {
        if bytes[i] == b'[' {
            // Find matching ']' and optional top-level '/'
            let mut depth = 1usize;
            let start = i + 1;
            let mut j = start;
            let mut slash_pos: Option<usize> = None;
            while j < bytes.len() && depth > 0 {
                match bytes[j] {
                    b'[' => depth += 1,
                    b']' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    b'/' if depth == 1 && slash_pos.is_none() => {
                        slash_pos = Some(j);
                    }
                    _ => {}
                }
                j += 1;
            }
            let body_end = j;
            let mut k = (j + 1).min(bytes.len());
            let mut count = 0usize;
            let mut has_digits = false;
            while k < bytes.len() && bytes[k].is_ascii_digit() {
                count = count * 10 + (bytes[k] - b'0') as usize;
                has_digits = true;
                k += 1;
            }
            if !has_digits || count == 0 {
                count = 2;
            }

            let inner = &src[start..body_end];
            if let Some(sp) = slash_pos {
                let rel_sp = sp - start;
                let before_ev = compile_mml_slice(
                    ch,
                    &inner[..rel_sp],
                    count_per_whole,
                    default_ticks,
                    octave,
                    vol,
                    quantize,
                    pending_tie,
                );
                let after_ev = compile_mml_slice(
                    ch,
                    &inner[rel_sp + 1..],
                    count_per_whole,
                    default_ticks,
                    octave,
                    vol,
                    quantize,
                    pending_tie,
                );
                for rep in 0..count {
                    events.extend(before_ev.iter().cloned());
                    if rep + 1 < count {
                        events.extend(after_ev.iter().cloned());
                    }
                }
            } else {
                let body_ev = compile_mml_slice(
                    ch,
                    inner,
                    count_per_whole,
                    default_ticks,
                    octave,
                    vol,
                    quantize,
                    pending_tie,
                );
                let ends_with_tie = *pending_tie;
                for rep in 0..count {
                    let start_idx = events.len();
                    events.extend(body_ev.iter().cloned());
                    if rep > 0 && ends_with_tie {
                        for ev in &mut events[start_idx..] {
                            if let MmlEvent::Note { tied_from_prev, .. } = ev {
                                *tied_from_prev = true;
                                break;
                            }
                        }
                    }
                }
            }
            i = k;
            continue;
        }

        let c = bytes[i] as char;
        i += 1;
        match c {
            ' ' | '\t' | '\n' | '\r' | '/' | ']' => {}
            't' => {
                if let Some(bpm) = parse_int(bytes, &mut i) {
                    if bpm > 0 {
                        events.push(MmlEvent::Tempo(bpm as f64));
                    }
                }
            }
            'C' => {
                if let Some(cval) = parse_int(bytes, &mut i) {
                    if cval > 0 {
                        *count_per_whole = cval as u32;
                    }
                }
            }
            'l' => {
                *default_ticks =
                    parse_length_ticks(bytes, &mut i, *count_per_whole, *default_ticks);
            }
            'o' => {
                if let Some(o) = parse_int(bytes, &mut i) {
                    *octave = o.clamp(1, 8);
                }
            }
            '>' => *octave = (*octave + 1).min(8),
            '<' => *octave = (*octave - 1).max(1),
            'q' => {
                if let Some(q) = parse_int(bytes, &mut i) {
                    *quantize = q.max(0) as u32;
                }
            }
            '@' => {
                if let Some(v) = parse_int(bytes, &mut i) {
                    events.push(MmlEvent::Voice(v.max(0) as usize));
                }
            }
            'v' => {
                if let Some(v) = parse_int(bytes, &mut i) {
                    *vol = v;
                    events.push(MmlEvent::Volume(*vol));
                    while i < bytes.len() && bytes[i] == b',' {
                        i += 1;
                        let _ = parse_int(bytes, &mut i);
                    }
                }
            }
            '(' => {
                let step = parse_int(bytes, &mut i).unwrap_or(1);
                events.push(MmlEvent::VolumeDelta(-step));
            }
            ')' => {
                let step = parse_int(bytes, &mut i).unwrap_or(1);
                events.push(MmlEvent::VolumeDelta(step));
            }
            'p' => {
                if i < bytes.len() && bytes[i] == b'$' {
                    i += 1;
                    while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
                        i += 1;
                    }
                } else if let Some(p) = parse_int(bytes, &mut i) {
                    events.push(MmlEvent::Pan((p & 3) as u8));
                }
            }
            'D' => {
                if let Some(d) = parse_int(bytes, &mut i) {
                    events.push(MmlEvent::Detune(d));
                }
            }
            'M' => {
                if i < bytes.len() && bytes[i] == b'F' {
                    i += 1;
                    let flag = parse_int(bytes, &mut i).unwrap_or(0);
                    events.push(MmlEvent::SoftLfoEnable(flag != 0));
                } else {
                    let delay = parse_int(bytes, &mut i).unwrap_or(0).max(0) as u32;
                    let mut speed = 1u32;
                    let mut delta = 0i32;
                    let mut count = 1u32;
                    if i < bytes.len() && bytes[i] == b',' {
                        i += 1;
                        speed = parse_int(bytes, &mut i).unwrap_or(1).max(1) as u32;
                    }
                    if i < bytes.len() && bytes[i] == b',' {
                        i += 1;
                        delta = parse_int(bytes, &mut i).unwrap_or(0);
                    }
                    if i < bytes.len() && bytes[i] == b',' {
                        i += 1;
                        count = parse_int(bytes, &mut i).unwrap_or(1).max(1) as u32;
                    }
                    events.push(MmlEvent::SoftLfo {
                        delay,
                        speed,
                        delta,
                        count,
                    });
                }
            }
            'L' => {
                events.push(MmlEvent::LoopPoint);
            }
            'H' => {
                let _ = parse_int(bytes, &mut i);
                while i < bytes.len() && bytes[i] == b',' {
                    i += 1;
                    let _ = parse_int(bytes, &mut i);
                }
            }
            'E' => {
                let mut env = [0u8; 6];
                if let Some(v0) = parse_int(bytes, &mut i) {
                    env[0] = v0.clamp(0, 255) as u8;
                }
                for k in 1..6 {
                    if i < bytes.len() && bytes[i] == b',' {
                        i += 1;
                        if let Some(vk) = parse_int(bytes, &mut i) {
                            env[k] = vk.clamp(0, 255) as u8;
                        }
                    }
                }
                events.push(MmlEvent::SsgEnv(env));
            }
            '&' => {
                if let Some(MmlEvent::Note {
                    ticks, gate_ticks, ..
                }) = events.last_mut()
                {
                    *gate_ticks = *ticks;
                }
                *pending_tie = true;
            }
            'r' => {
                let ticks = parse_length_ticks(bytes, &mut i, *count_per_whole, *default_ticks);
                events.push(MmlEvent::Rest { ticks });
                *pending_tie = false;
            }
            'c' | 'd' | 'e' | 'f' | 'g' | 'a' | 'b' => {
                let mut semi = match c {
                    'c' => 0i32,
                    'd' => 2,
                    'e' => 4,
                    'f' => 5,
                    'g' => 7,
                    'a' => 9,
                    'b' => 11,
                    _ => 0,
                };
                if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'#') {
                    semi += 1;
                    i += 1;
                } else if i < bytes.len() && bytes[i] == b'-' {
                    semi -= 1;
                    i += 1;
                }
                let ticks = parse_length_ticks(bytes, &mut i, *count_per_whole, *default_ticks);
                // In MUCOM88, FM channels sound 1 octave lower than SSG:
                // e.g. FM `o3 e` (MIDI 40 = E2) is unison with SSG `o2 e` (MIDI 40 = E2).
                let oct_base = match ch {
                    'A' | 'B' | 'C' | 'H' | 'I' | 'J' => *octave * 12,
                    // In MUCOM88 ADPCM (K), octave numbers are inverted: o1 is high, o2 is 1 oct lower!
                    'K' => (3 - *octave) * 12,
                    _ => (*octave + 1) * 12,
                };
                let midi = (oct_base + semi).clamp(12, 115) as u8;
                let gate_ticks = ticks.saturating_sub(*quantize).max(1);
                events.push(MmlEvent::Note {
                    midi,
                    ticks,
                    gate_ticks,
                    tied_from_prev: *pending_tie,
                });
                *pending_tie = false;
            }
            _ => {}
        }
    }
    events
}

/// Compile a MUCOM88 `.muc` text file (already decoded to UTF-8/ASCII) into per-channel events.
pub fn parse_mucom_mml(text: &str) -> MucomSong {
    let mut raw_ch: HashMap<char, String> = HashMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let first = line.as_bytes()[0] as char;
        if ('A'..='K').contains(&first) {
            let body = &line[1..];
            let body = body.split(';').next().unwrap_or(body);
            raw_ch.entry(first).or_default().push_str(body);
            raw_ch.entry(first).or_default().push(' ');
        }
    }

    let mut channels = HashMap::new();
    for (ch, raw) in raw_ch {
        // MUCOM88 default clock count is C128 (128 ticks per whole note, l4 = 32 ticks).
        let mut count_per_whole = 128u32;
        let mut default_ticks = 32u32;
        let mut octave: i32 = 4;
        let mut vol: i32 = if ch == 'K' { 46 } else { 10 };
        let mut quantize: u32 = 0;
        let mut pending_tie = false;
        let mut events = compile_mml_slice(
            ch,
            &raw,
            &mut count_per_whole,
            &mut default_ticks,
            &mut octave,
            &mut vol,
            &mut quantize,
            &mut pending_tie,
        );
        // Resolve runtime relative volume commands `(` / `)` across expanded `[ ... ]N` loops
        let max_vol = if ch == 'K' { 255 } else { 15 };
        let mut cur_vol = if ch == 'K' { 46 } else { 10 };
        for ev in &mut events {
            match *ev {
                MmlEvent::Volume(v) => cur_vol = v.clamp(0, max_vol),
                MmlEvent::VolumeDelta(dv) => {
                    cur_vol = (cur_vol + dv).clamp(0, max_vol);
                    *ev = MmlEvent::Volume(cur_vol);
                }
                _ => {}
            }
        }
        channels.insert(ch, events);
    }

    MucomSong { channels }
}

/// Decoded ADPCM-B sample from MUCOM88 `mistypcm.bin`.
#[derive(Debug, Clone)]
pub struct AdpcmSample {
    pub id: usize,
    pub name: String,
    pub start_byte: usize,
    pub len_bytes: usize,
    /// Decoded signed 16-bit PCM samples (at native YM2608 ADPCM-B sample rate ~16 kHz).
    pub pcm_i16: Vec<i16>,
}

/// Decode YM2608 ADPCM-B (4-bit Delta-T) bytes into signed 16-bit PCM.
fn decode_ym2608_adpcm_b(adpcm: &[u8]) -> Vec<i16> {
    const STEP_MUL: [i32; 8] = [57, 57, 57, 57, 77, 102, 128, 153];
    let mut out = Vec::with_capacity(adpcm.len() * 2);
    let mut acc: i32 = 0;
    let mut step: i32 = 127;

    for &byte in adpcm {
        for nib in [(byte >> 4) & 0x0F, byte & 0x0F] {
            let sign = (nib & 8) != 0;
            let mag = (nib & 7) as i32;
            let delta = ((2 * mag + 1) * step) / 8;
            if sign {
                acc = (acc - delta).clamp(-32768, 32767);
            } else {
                acc = (acc + delta).clamp(-32768, 32767);
            }
            step = ((step * STEP_MUL[mag as usize]) / 64).clamp(127, 24576);
            out.push(acc as i16);
        }
    }
    out
}

/// Load and decode all ADPCM-B samples from a MUCOM88 `.bin` PCM bank (e.g. `mistypcm.bin`).
pub fn load_mucom_pcm_bank(bin: &[u8]) -> HashMap<usize, AdpcmSample> {
    let mut map = HashMap::new();
    if bin.len() < 1024 {
        return map;
    }
    for i in 0..32 {
        let rec = &bin[i * 32..(i + 1) * 32];
        let name = String::from_utf8_lossy(&rec[..16])
            .trim_matches(|c: char| c == '\0' || c == ' ')
            .to_string();
        if name.is_empty() {
            continue;
        }
        let st_u16 = u16::from_le_bytes([rec[28], rec[29]]) as usize;
        let sz_u16 = u16::from_le_bytes([rec[30], rec[31]]) as usize;
        let start_byte = 1024 + st_u16 * 4;
        let end_byte = (start_byte + sz_u16).min(bin.len());
        if start_byte >= end_byte {
            continue;
        }
        let pcm_i16 = decode_ym2608_adpcm_b(&bin[start_byte..end_byte]);
        map.insert(
            i + 1,
            AdpcmSample {
                id: i + 1,
                name,
                start_byte,
                len_bytes: end_byte - start_byte,
                pcm_i16,
            },
        );
    }
    map
}
