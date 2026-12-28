//! VAB sound banks, the game's table of sound effects (.BIZ with an S), and the story's sequences (SEP), rendered.
use crate::bytes::{array, at, u16, u32, word};
use crate::pack::set;
use crate::{disc::Files, pack::Writer};
use anyhow::{Context, Result, ensure};
use ok_converter_common::psx::{self, Pcm};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

const RATE: usize = 44100;

struct Sample {
    pcm: Vec<i16>,
    /// loop start when the sample repeats
    repeat: Option<usize>,
}

struct Tone {
    vol: u8,
    pan: u8,
    /// the note at the sample's own speed, in semitones
    center: f64,
    notes: [u8; 2],
    /// semitones the pitch wheel bends down and up
    bend: [u8; 2],
    adsr: u32,
    sample: usize,
}

struct Program {
    vol: u8,
    pan: u8,
    tones: Vec<Tone>,
}

pub struct Bank {
    vol: u8,
    programs: Vec<Program>,
    samples: Vec<Sample>,
}

fn decode(d: &[u8]) -> Sample {
    const F: [[i32; 2]; 5] = [[0, 0], [60, 0], [115, -52], [98, -55], [122, -60]];
    let (mut a, mut b, mut pcm, mut mark) = (0, 0, vec![], 0);
    for block in d.as_chunks::<16>().0 {
        let [head, flags, data @ ..] = block;
        let shift = (head & 15).min(12);
        let f = F.get(usize::from(head >> 4)).unwrap_or(&[122, -60]);
        if flags & 4 != 0 {
            mark = pcm.len();
        }
        for n in data.iter().flat_map(|b| [b & 15, b >> 4]).map(i32::from) {
            let s = ((n << 28 >> 16) >> shift) + ((a * f[0] + b * f[1] + 32) >> 6);
            let s = s.clamp(-32768, 32767);
            (a, b) = (s, a);
            pcm.push(s as i16);
        }
        if flags & 1 != 0 {
            return Sample { pcm, repeat: (flags & 2 != 0).then_some(mark) };
        }
    }
    Sample { pcm, repeat: None }
}

impl Bank {
    /// The bank at `o`: a header, 128 programs, 16 tones for each program in use, the samples' sizes, the samples.
    pub fn new(d: &[u8], o: usize) -> Result<Bank> {
        ensure!(at(d, o, 4)? == b"pBAV", "no sound bank at {o:#x}");
        let (used, count) = (usize::from(u16(d, o + 0x12)?), usize::from(u16(d, o + 0x16)?));
        ensure!(used <= 128 && count < 256, "a bank of {used} programs and {count} samples");
        let mut programs = vec![];
        for p in 0..used {
            let [tones, vol, _, _, pan, ..] = array::<16>(d, o + 0x20 + p * 16)?;
            let tone = |t: usize| {
                let t = o + 0x820 + (p * 16 + t) * 32;
                let [_, _, vol, pan, center, shift, min, max, _, _, _, _, down, up, ..] = array::<16>(d, t)?;
                Ok(Tone {
                    vol,
                    pan,
                    center: f64::from(center) - f64::from(shift) / 128.,
                    notes: [min, max],
                    bend: [down, up],
                    adsr: u32(d, t + 0x10)?,
                    sample: usize::from(u16(d, t + 0x16)?),
                })
            };
            programs.push(Program {
                vol,
                pan,
                tones: (0..usize::from(tones.min(16))).map(tone).collect::<Result<_>>()?,
            });
        }
        let sizes = o + 0x820 + used * 0x200;
        let (mut from, mut samples) = (sizes + 0x200, vec![]);
        for i in 0..=count {
            let size = usize::from(u16(d, sizes + i * 2)?) * 8;
            // (a damaged or shortened file: what is there)
            samples.push(decode(d.get(from..(from + size).min(d.len())).unwrap_or_default()));
            from += size;
        }
        let [vol] = array(d, o + 0x18)?;
        Ok(Bank { vol, programs, samples })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Attack,
    Decay,
    Sustain,
    Release,
}

/// The SPU envelope generator.
struct Env {
    phase: Phase,
    level: i32,
    wait: u32,
}

impl Env {
    fn step(&mut self, adsr: u32) -> i32 {
        let (lo, hi) = (adsr & 0xffff, adsr >> 16);
        let (exp, down, rate) = match self.phase {
            Phase::Attack => (lo & 0x8000 != 0, false, lo >> 8 & 0x7f),
            Phase::Decay => (true, true, (lo >> 4 & 15) << 2),
            Phase::Sustain => (hi & 0x8000 != 0, hi & 0x4000 != 0, hi >> 6 & 0x7f),
            Phase::Release => (hi & 0x20 != 0, true, (hi & 0x1f) << 2),
        };
        if self.wait > 0 {
            self.wait -= 1;
            return self.level;
        }
        let (shift, step) = ((rate >> 2) as i32, (rate & 3) as i32);
        let mut cycles = 1u32 << (shift - 11).max(0);
        let mut d = (if down { -8 + step } else { 7 - step }) << (11 - shift).max(0);
        if exp && !down && self.level > 0x6000 {
            cycles *= 4;
        }
        if exp && down {
            d = (d * self.level) >> 15;
        }
        self.wait = cycles - 1;
        self.level = (self.level + d).clamp(0, 0x7fff);
        match self.phase {
            Phase::Attack if self.level == 0x7fff => self.phase = Phase::Decay,
            Phase::Decay if self.level <= (((lo & 15) + 1) << 11) as i32 => self.phase = Phase::Sustain,
            _ => {}
        }
        self.level
    }
}

struct Voice<'a> {
    sample: &'a Sample,
    tone: &'a Tone,
    at: f64,
    /// samples a step, before the pitch wheel
    speed: f64,
    bent: f64,
    gain: [f64; 2],
    env: Env,
    channel: u8,
    note: u8,
}

impl<'a> Voice<'a> {
    fn new(bank: &'a Bank, tone: &'a Tone, note: f64, gain: [f64; 2]) -> Option<Voice<'a>> {
        let speed = libm::pow(2., (note - tone.center) / 12.).min(4.);
        let env = Env { phase: Phase::Attack, level: 0, wait: 0 };
        let sample = bank.samples.get(tone.sample)?;
        Some(Voice { sample, tone, at: 0., speed, bent: 1., gain, env, channel: 0, note: 0 })
    }

    /// The next value; None at the end.
    /// shortcut: neither the SPU's reverb nor its Gaussian table, port them if tunes must sound just like the console.
    fn next(&mut self) -> Option<f64> {
        let pcm = &self.sample.pcm;
        while self.at >= pcm.len() as f64 {
            let back = pcm.len() - self.sample.repeat.filter(|r| *r < pcm.len())?;
            self.at -= back as f64;
        }
        let k = self.at as usize;
        let a = f64::from(*pcm.get(k)?);
        let b = pcm.get(k + 1).or_else(|| pcm.get(self.sample.repeat?)).map_or(a, |&b| f64::from(b));
        let v = (a + (b - a) * self.at.fract()) * f64::from(self.env.step(self.tone.adsr)) / 32768.;
        self.at += self.speed * self.bent;
        (self.env.phase != Phase::Release || self.env.level > 0).then_some(v)
    }
}

/// Values as sound, turned down only if they would clip. None if there is nothing to hear.
fn finish(mut out: Vec<f64>, channels: usize) -> Option<Pcm> {
    let peak = out.iter().fold(0f64, |p, x| p.max(x.abs()));
    if peak < 64. {
        return None;
    }
    let end = out.iter().rposition(|x| x.abs() >= 8.)? / channels + 1;
    out.truncate(end * channels);
    let k = (32000. / peak).min(1.);
    Some(Pcm { rate: RATE as u32, channels: channels as u16, samples: out.iter().map(|x| (x * k) as i16).collect() })
}

/// One entry of a table of effects: the place of its bank, program, tone, volume, note, and if the next one plays too.
struct Effect {
    slot: usize,
    program: usize,
    tone: usize,
    vol: u32,
    note: u32,
    more: bool,
}

/// The table's entry (0x8001a664); None: not in use, or it stops a sound.
fn effect(d: &[u8], i: usize) -> Result<Option<Effect>> {
    let (a, b) = (u32(d, i * 8)?, u32(d, i * 8 + 4)?);
    let e = Effect {
        slot: (a & 0xfff) as usize,
        program: (a >> 24) as usize,
        tone: (b >> 12 & 15) as usize,
        vol: b & 0x7f,
        note: b >> 24 & 0x7f,
        more: b >> 23 & 1 != 0,
    };
    Ok((a >> 12 & 15 == 0 && b != 0).then_some(e))
}

/// Tones played together, once: mono, as the game places them by the fighter. Those that repeat are cut.
fn play(bank: &Bank, effects: &[Effect]) -> Option<Pcm> {
    const MOST: usize = RATE * 6;
    let voice = |e: &Effect| {
        let tone = bank.programs.get(e.program)?.tones.get(e.tone)?;
        // (this player does not fine-tune: the note is counted from the whole one)
        let note = f64::from(e.note) + tone.center - tone.center.ceil();
        Voice::new(bank, tone, note, [f64::from(e.vol) / 127.; 2])
    };
    let mut out = vec![];
    for mut v in effects.iter().filter(|e| e.vol > 0).filter_map(voice) {
        let most = if v.sample.repeat.is_some() { RATE * 2 } else { MOST };
        for i in 0..most {
            let Some(x) = v.next() else { break };
            if out.len() <= i {
                out.push(0.);
            }
            if let Some(o) = out.get_mut(i) {
                *o += x * v.gain[0];
            }
        }
    }
    finish(out, 1)
}

/// A set of sound effects: its name in the pack, its title, the file with its table, which entries of that are its own
/// (first and last),
/// and the banks (file, offset) in the places the entries name.
pub struct Source {
    pub id: String,
    name: String,
    table: String,
    entries: &'static [(usize, usize)],
    banks: Vec<(usize, String, usize)>,
}

pub fn sources(files: &Files) -> Vec<Source> {
    let mut all = vec![];
    let mut add = |id: String, name: String, table: &str, entries, banks| {
        all.push(Source { id, name, table: table.into(), entries, banks });
    };
    let common = "COMSND.BIZ";
    add("common".into(), "Common".into(), common, &[(0, 255)], vec![(0, common.into(), 0x800)]);
    // the arenas share five banks of footsteps, falls and the winners' props
    let mut met: Vec<Vec<u8>> = vec![];
    for (i, name) in crate::arena::ARENAS.iter().enumerate() {
        let file = format!("CST{:02}.BIZ", i + 1);
        // (the bank comes first in the file, its size at 12)
        let bank = files.get(&file).and_then(|d| Ok(at(&d, 0, word(&d, 12)?)?.to_vec())).unwrap_or_default();
        if !met.contains(&bank) {
            met.push(bank);
            let own = &[(0, 8), (0x3d, 0x3e), (0xa0, 0xb5)];
            add(format!("cst{:02}", i + 1), format!("Arena: {name}"), common, own, vec![(1, file, 0)]);
        }
    }
    let select = "SELP1.BIZ";
    add("select".into(), "Select screen".into(), select, &[(0, 255)], vec![(1, select.into(), 0x800)]);
    add("title".into(), "Title".into(), common, &[(0x5f, 0x60)], vec![(1, "TITLE.BIZ".into(), 0)]);
    for (n, name) in crate::fighter::FIGHTERS.iter().enumerate().map(|(i, n)| (i + 1, n)) {
        let [own, partner, more] = ["PL", "PP", "PQ"].map(|p| format!("{p}{n:02}S.BIZ"));
        let every = &[(0, 255)];
        add(format!("pl{n:02}"), name.to_string(), &own, every, vec![(2, own.clone(), 0x800)]);
        // (place 6 holds either of two banks: they are told apart by a letter)
        add(format!("pl{n:02}_a"), format!("{name}, more A"), &own, every, vec![(6, own.clone(), 0x19800)]);
        add(format!("pl{n:02}_b"), format!("{name}, more B"), &own, every, vec![(6, own.clone(), 0x23800)]);
        let banks = vec![(4, partner.clone(), 0x800), (6, more, 0x800)];
        add(format!("pp{n:02}"), format!("{name}, as partner"), &partner, every, banks);
    }
    // (the four alternates speak with the first ones' voices, but as partners)
    all.retain(|s| files.raw(&s.table).is_ok());
    all
}

/// Every sound of a bank as WAV. The manifest's `ids`: the file of each of the table's entries.
pub fn sounds(files: &Files, w: &mut Writer, s: &Source) -> Result<()> {
    let id = &s.id;
    let table = files.get(&s.table)?;
    let mut banks = BTreeMap::new();
    for (slot, file, o) in &s.banks {
        // (the four alternates' partners have no PQ file)
        if files.raw(file).is_ok() {
            let d = files.get(file)?;
            if d.get(*o..o + 4) == Some(b"pBAV") {
                banks.insert(*slot, Bank::new(&d, *o)?);
            }
        }
    }
    let (mut items, mut ids, mut done) = (vec![], Map::new(), BTreeMap::new());
    let mut i = 0;
    while i < 256 {
        let first = i;
        let mut group = vec![];
        while i < 256 {
            let e = effect(&table, i)?;
            i += 1;
            let more = e.as_ref().is_some_and(|e| e.more);
            group.extend(e);
            if !more {
                break;
            }
        }
        if !s.entries.iter().any(|r| (r.0..=r.1).contains(&first)) {
            continue;
        }
        let Some(bank) = group.first().and_then(|e| banks.get(&e.slot)) else { continue };
        let Some(pcm) = play(bank, &group) else { continue };
        let file = match done.get(&pcm.samples) {
            Some(file) => Value::clone(file),
            None => {
                let file = json!(w.save(format!("sounds/{id}/{first:03}.wav"), &wav(&pcm))?);
                items.push(json!({"file": file, "id": first, "seconds": seconds(&pcm)}));
                done.insert(pcm.samples, file.clone());
                file
            }
        };
        ids.insert(first.to_string(), file);
    }
    if !items.is_empty() {
        w.add("sounds", json!({"bank": id, "name": s.name, "items": items, "ids": ids}));
    }
    Ok(())
}

pub fn seconds(pcm: &Pcm) -> f64 {
    pcm.samples.len() as f64 / f64::from(pcm.rate) / f64::from(pcm.channels)
}

fn wav(pcm: &Pcm) -> Vec<u8> {
    let (n, frame) = (pcm.samples.len() as u32 * 2, pcm.channels * 2);
    let mut v = Vec::with_capacity(n as usize + 44);
    v.extend(b"RIFF");
    v.extend((n + 36).to_le_bytes());
    v.extend(b"WAVEfmt \x10\0\0\0\x01\0");
    v.extend(pcm.channels.to_le_bytes());
    v.extend(pcm.rate.to_le_bytes());
    v.extend((pcm.rate * u32::from(frame)).to_le_bytes());
    v.extend(frame.to_le_bytes());
    v.extend(b"\x10\0data");
    v.extend(n.to_le_bytes());
    v.extend(pcm.samples.iter().flat_map(|s| s.to_le_bytes()));
    v
}

/// A tune of the story, and the scenes' files that hold it with its place there.
pub struct Tune {
    bank: &'static str,
    data: Vec<u8>,
    used: Vec<(String, usize)>,
}

/// The sequences at the start of the story's files, each once: most scenes share them.
pub fn tunes(files: &Files) -> Result<Vec<Tune>> {
    let mut all: Vec<Tune> = vec![];
    let mut met: BTreeMap<(&str, Vec<u8>), usize> = BTreeMap::new();
    for name in files.names().filter(|n| n.starts_with('E') && n.ends_with(".BIZ")) {
        let d = files.get(name)?;
        let bank = if name.starts_with("EV") { "EV.VAB" } else { "ED.VAB" };
        for (i, s) in sequences(&d).into_iter().enumerate() {
            let at = *met.entry((bank, s.to_vec())).or_insert_with(|| {
                all.push(Tune { bank, data: s.to_vec(), used: vec![] });
                all.len() - 1
            });
            if let Some(t) = all.get_mut(at) {
                t.used.push((name.trim_end_matches(".BIZ").to_lowercase(), i));
            }
        }
    }
    Ok(all)
}

/// The sequences of a SEP file: `pQES`, a version, then for each: its number, speed, length (big-endian) and events.
fn sequences(d: &[u8]) -> Vec<&[u8]> {
    let mut all = vec![];
    if !d.starts_with(b"pQES") {
        return all;
    }
    let mut o = 6;
    while let Ok([a, b, _, _, _, _, _, _, _, l @ ..]) = array::<13>(d, o)
        && usize::from(u16::from_be_bytes([a, b])) == all.len()
        && let Some(s) = d.get(o + 2..o + 13 + u32::from_be_bytes(l) as usize)
        && s.len() > 11
    {
        all.push(s);
        o += 2 + s.len();
    }
    all
}

pub fn tune(files: &Files, w: &mut Writer, n: usize, tune: &Tune) -> Result<()> {
    let bank = Bank::new(files.raw(tune.bank)?, 0)?;
    let Some((pcm, repeat)) = render(&tune.data, &bank) else { return Ok(()) };
    let kind = if tune.bank == "EV.VAB" { "Story" } else { "Ending" };
    let file = w.save(format!("music/tunes/{n:03}.flac"), &psx::flac(&pcm)?)?;
    let used: Vec<_> = tune.used.iter().map(|(f, i)| json!([f, i])).collect();
    w.add(
        "tunes",
        json!({"file": file, "name": format!("{kind} tune {n}"), "group": kind, "seconds": seconds(&pcm), "loop": repeat, "used": used}),
    );
    Ok(())
}

/// What the sequence has set on a channel.
#[derive(Clone, Copy)]
struct Channel {
    program: usize,
    vol: u8,
    expression: u8,
    pan: u8,
    wheel: u8,
}

/// Plays a sequence: what repeats is played twice, then fades. Also the part's start and end, in seconds.
fn render(s: &[u8], bank: &Bank) -> Option<(Pcm, Option<[f64; 2]>)> {
    /// Longer than any tune of the disc.
    const MOST: usize = RATE * 600;
    const FADE: usize = RATE * 4;
    /// Squared below: 12 dB for all tunes alike.
    const LOUDER: f64 = 2.;
    let [r0, r1, t0, t1, t2, ..] = *s else { return None };
    let tick = |us: u32| f64::from(us) / 1e6 / f64::from(u16::from_be_bytes([r0, r1]).max(1)) * RATE as f64;
    let mut step = tick(u32::from_be_bytes([0, t0, t1, t2]));
    let d = s.get(11..)?;
    let mut channels = [Channel { program: 0, vol: 127, expression: 127, pan: 64, wheel: 64 }; 16];
    let mut voices: Vec<Voice> = vec![];
    let mut out: Vec<f64> = vec![];
    let (mut o, mut status, mut due) = (0, 0u8, 0f64);
    // where the repeated part starts, in the data and in the sound
    let (mut back, mut repeat, mut left, mut end) = (None, None, 1, MOST);
    let byte = |o: &mut usize| {
        *o += 1;
        d.get(*o - 1).copied()
    };
    'song: loop {
        let mut wait = 0u32;
        loop {
            let Some(b) = byte(&mut o) else { break 'song };
            wait = wait << 7 | u32::from(b & 0x7f);
            if b & 0x80 == 0 {
                break;
            }
        }
        due += f64::from(wait) * step;
        while (out.len() / 2) < (due as usize).min(end) {
            let mut mix = [0.; 2];
            voices.retain_mut(|v| {
                let Some(x) = v.next() else { return false };
                mix = [mix[0] + x * v.gain[0], mix[1] + x * v.gain[1]];
                true
            });
            let k = if end == MOST { 1. } else { (end - out.len() / 2) as f64 / FADE as f64 };
            out.extend(mix.map(|x| x * k));
        }
        if out.len() / 2 >= end {
            break;
        }
        let Some(first) = byte(&mut o) else { break };
        if first & 0x80 != 0 {
            status = first
        } else {
            o -= 1
        }
        if status == 0xff {
            match byte(&mut o) {
                Some(0x51) => {
                    let t = [byte(&mut o), byte(&mut o), byte(&mut o)].map(|b| b.unwrap_or(0));
                    step = tick(u32::from_be_bytes([0, t[0], t[1], t[2]]));
                }
                _ => break,
            }
            continue;
        }
        let (number, a) = (status & 15, byte(&mut o).unwrap_or(0));
        let b = if matches!(status >> 4, 0xc | 0xd) { 0 } else { byte(&mut o).unwrap_or(0) };
        let c = channels.get_mut(usize::from(number))?;
        match (status >> 4, a) {
            (8, _) | (9, _) if status >> 4 == 8 || b == 0 => {
                for v in voices.iter_mut().filter(|v| (v.channel, v.note) == (number, a)) {
                    v.env.phase = Phase::Release;
                    v.env.wait = 0;
                }
            }
            (9, _) => {
                let Some(p) = bank.programs.get(c.program) else { continue };
                for t in p.tones.iter().filter(|t| (t.notes[0]..=t.notes[1]).contains(&a)) {
                    let vol = [bank.vol, p.vol, t.vol, c.vol, c.expression, b];
                    // LOUDER: the console mixes these far below its streamed music
                    let gain = vol.iter().fold(LOUDER, |g, &v| g * f64::from(v.min(127)) / 127.);
                    // the library squares the volumes of sequences
                    let gain = [t.pan, p.pan, c.pan].iter().fold([gain; 2], |g, &p| pan(g, p)).map(|g| g * g);
                    if let Some(v) = Voice::new(bank, t, f64::from(a), gain) {
                        // the console has 24
                        if voices.len() >= 24 {
                            voices.remove(0);
                        }
                        voices.push(Voice { channel: number, note: a, bent: bent(t, c.wheel), ..v });
                    }
                }
            }
            (0xb, 7) => c.vol = b,
            (0xb, 10) => c.pan = b,
            (0xb, 11) => c.expression = b,
            (0xb, 99) if b == 20 => back = Some((o, out.len() / 2)),
            (0xb, 99) if b == 30 => {
                let Some((to, from)) = back.filter(|b| out.len() / 2 > b.1 + RATE / 10) else { break };
                repeat.get_or_insert([from, out.len() / 2]);
                if left == 0 && end == MOST {
                    end = (out.len() / 2 + FADE).min(MOST);
                }
                left = 0;
                o = to;
            }
            (0xc, _) => c.program = a.into(),
            (0xe, _) => {
                c.wheel = b;
                voices.iter_mut().filter(|v| v.channel == number).for_each(|v| v.bent = bent(v.tone, b));
            }
            _ => {}
        }
    }
    let repeat = repeat.map(|r| r.map(|t| t as f64 / RATE as f64));
    Some((finish(out, 2)?, repeat))
}

fn pan([l, r]: [f64; 2], pan: u8) -> [f64; 2] {
    let p = f64::from(pan.min(127));
    if p < 64. { [l, r * p / 63.] } else { [l * (127. - p) / 63., r] }
}

fn bent(t: &Tone, wheel: u8) -> f64 {
    let w = (f64::from(wheel) - 64.) / 64.;
    libm::pow(2., w * f64::from(if w < 0. { t.bend[0] } else { t.bend[1] }) / 12.)
}

/// The disc's streamed sound: every channel of an .XAS file. The manifest's `at`: file and channel.
pub fn stream(files: &Files, w: &mut Writer, name: &str) -> Result<()> {
    // subheader: file, channel, kind (4: sound)
    let mut channels: BTreeMap<u8, Vec<Vec<u8>>> = BTreeMap::new();
    for s in files.sectors(name)? {
        if let Some([channel, kind]) = s.get(17..19)
            && kind & 4 != 0
        {
            channels.entry(*channel).or_default().push(s);
        }
    }
    let stem = name.trim_end_matches(".XAS").to_lowercase();
    let (list, group) = match stem.get(..4) {
        Some("comn") => ("music", "Music"),
        Some("evbo" | "evge" | "evgo" | "evju" | "evph" | "evta") => ("voices", "Story"),
        _ => ("voices", "Endings"),
    };
    for (channel, sectors) in channels {
        let pcm = psx::decode_xa(&sectors).with_context(|| format!("{name}, channel {channel}"))?;
        // (the last channels of a file are often empty)
        let Some(end) = pcm.samples.iter().rposition(|s| s.unsigned_abs() > 64) else { continue };
        let frame = usize::from(pcm.channels);
        let pcm = Pcm { samples: pcm.samples.into_iter().take((end / frame + 1) * frame).collect(), ..pcm };
        let file = w.save(format!("{list}/{stem}_{channel:02}.flac"), &psx::flac(&pcm)?)?;
        let name = format!("{} {channel}", stem.to_uppercase());
        w.add(
            list,
            json!({"file": file, "name": name, "group": group, "seconds": seconds(&pcm), "at": [stem, channel]}),
        );
    }
    Ok(())
}

/// A movie: its pictures as Motion-JPEG, its sound beside it.
pub fn movie(files: &Files, w: &mut Writer, name: &str) -> Result<()> {
    let sectors = files.sectors(name)?;
    let stem = name.trim_end_matches(".STR").to_lowercase();
    // a picture's first sector begins with its magic word and part number 0; the drive reads 150 sectors a second
    let first = |s: &&Vec<u8>| s.get(24..26) == Some(&[0x60, 1]) && u16(s, 28).is_ok_and(|n| n == 0);
    let (n, from) = (sectors.iter().filter(first).count(), sectors.iter().position(|s| first(&s)).unwrap_or(0));
    let last = sectors.iter().rposition(|s| first(&s)).unwrap_or(0);
    ensure!(n > 1, "{name} has no pictures");
    let fps = ((n - 1) as f64 * 150. / (last - from) as f64).round() as u32;
    let file = w.save(format!("movies/{stem}.avi"), &psx::str_to_avi(&sectors, fps, 95)?)?;
    let mut entry =
        json!({"file": file, "name": stem.to_uppercase(), "fps": fps, "seconds": n as f64 / f64::from(fps)});
    if sectors.iter().any(|s| s.get(18).is_some_and(|k| k & 4 != 0)) {
        set(&mut entry, "sound", w.save(format!("movies/{stem}.flac"), &psx::flac(&psx::decode_xa(&sectors)?)?)?);
    }
    w.add("movies", entry);
    Ok(())
}

#[test]
#[allow(clippy::indexing_slicing)]
fn adpcm_block() {
    // shift 0, no filter: nibbles 7 and -8 scale to the 16-bit range
    let mut b = [0u8; 16];
    b[1] = 1;
    b[2] = 0x87;
    let s = decode(&b);
    assert_eq!((s.pcm.len(), s.pcm[0], s.pcm[1], s.pcm[2], s.repeat), (28, 0x7000, -0x8000, 0, None));
}

#[test]
fn reads_sequences() {
    // two sequences of two and one bytes, then other data
    let mut d = b"pQES\0\0".to_vec();
    for (n, data) in [(0u8, &[1u8, 2][..]), (1, &[3])] {
        d.extend([0, n, 0, 48, 1, 2, 3, 4, 2, 0, 0, 0, data.len() as u8]);
        d.extend(data);
    }
    d.extend([9; 40]);
    let all: Vec<_> = sequences(&d).iter().map(|s| s.get(11..).unwrap_or_default()).collect();
    assert_eq!(all, [&[1u8, 2][..], &[3]]);
}

#[test]
fn plays_a_note_and_its_repeat() {
    let tone = Tone { vol: 127, pan: 64, center: 60., notes: [0, 127], bend: [2, 2], adsr: 0x000f, sample: 0 };
    let bank = Bank {
        vol: 127,
        programs: vec![Program { vol: 127, pan: 64, tones: vec![tone] }],
        samples: vec![Sample { pcm: vec![10000; 100], repeat: Some(0) }],
    };
    // 48 ticks to a second: start mark, note on, 48 ticks, note off, end mark, end
    let s = [0, 48, 0x0f, 0x42, 0x40, 4, 2, 0, 0, 0, 0];
    let events = [0, 0xb0, 99, 20, 0, 0x90, 60, 127, 48, 60, 0, 0, 0xb0, 99, 30, 0, 0xff, 0x2f, 0];
    let song: Vec<u8> = s.into_iter().chain(events).collect();
    let (pcm, repeat) = render(&song, &bank).unwrap_or((Pcm { rate: 0, channels: 0, samples: vec![] }, None));
    assert_eq!(repeat, Some([0., 1.]));
    // twice, then four seconds of fading
    assert!((seconds(&pcm) - 6.).abs() < 0.2, "{}", seconds(&pcm));
}
