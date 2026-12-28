//! The fighters' animation banks: an absolute pose, then steps that add to it.
use crate::bytes::{array, i16, u16, word};
use anyhow::{Result, ensure};
use std::collections::BTreeMap;

pub const BONES: usize = 15;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Pose {
    /// what the fighter has moved over the floor and up since the clip's start
    pub travel: [i32; 3],
    pub root: [i32; 3],
    /// game angles, 4096 a full turn
    pub turn: [[i32; 3]; BONES],
}

pub struct Clip {
    /// the numbers that play it, within its bank (the last three digits of an animation id)
    pub ids: Vec<usize>,
    /// (tick, pose)
    pub keys: Vec<(u32, Pose)>,
    /// (tick, code)
    pub events: Vec<(u32, u8)>,
    /// what follows by itself: this clip again, or the one with this number
    pub then: Option<usize>,
}

/// The values of a pose record and the raw places: forward, up, sideways, x, y, z.
fn pose(d: &[u8], o: usize) -> Result<([i32; 6], [[i32; 3]; BONES])> {
    let mut place = [0; 6];
    for (i, p) in place.iter_mut().enumerate() {
        *p = i16(d, o + i * 2)?.into();
    }
    // 12-bit values in 16-bit units, from the top bit; the 12th bit is not used
    let value = |i: usize| -> Result<i32> {
        let (unit, bit) = (o + 12 + i * 12 / 16 * 2, i * 12 % 16);
        let next = if bit > 4 { u16(d, unit + 2)? } else { 0 };
        let v = u32::from(u16(d, unit)?) << 16 | u32::from(next);
        Ok((v << bit) as i32 >> 20 << 21 >> 20)
    };
    let mut turn = [[0; 3]; BONES];
    for (i, t) in turn.iter_mut().flatten().enumerate() {
        *t = value(i)?;
    }
    Ok((place, turn))
}

/// Reads a bank at the start of `d`: a table of categories, each a table of clips; a clip used under several numbers
/// is read once.
pub fn read(d: &[u8]) -> Result<Vec<Clip>> {
    let first = word(d, 0)?;
    ensure!((4..=0x100).contains(&first), "no animation bank");
    let tables = (0..first / 4).map(|i| word(d, i * 4)).collect::<Result<Vec<_>>>()?;
    // clip offset -> its numbers
    let mut found: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (category, &table) in tables.iter().enumerate() {
        if category > 0 && tables.first() == Some(&table) {
            continue; // an empty category repeats the first
        }
        let end = tables.iter().copied().filter(|&t| t > table).min().unwrap_or(d.len());
        for i in 0..((end - table) / 4).min(100) {
            // the last table runs into the data
            match word(d, table + i * 4) {
                Ok(0) => {} // a number nothing uses
                Ok(clip) if clip > table && clip % 4 == 0 && header(d, clip).is_some() => {
                    // number n is entry n - 1 (and 0 is 1)
                    found.entry(clip).or_default().push(category * 100 + i + 1);
                }
                _ => break,
            }
        }
    }
    found.iter().map(|(&o, ids)| clip(d, o, ids, &found)).collect()
}

/// The offsets of a clip's steps and events, when they are inside the bank.
fn header(d: &[u8], o: usize) -> Option<(usize, usize)> {
    let (steps, events) = (word(d, o).ok()?, word(d, o + 4).ok()?);
    let ok = steps % 4 == 0 && steps + 8 <= d.len() && events + 2 <= d.len() && word(d, steps).ok()? + 102 <= d.len();
    ok.then_some((steps, events))
}

fn clip(d: &[u8], o: usize, ids: &[usize], all: &BTreeMap<usize, Vec<usize>>) -> Result<Clip> {
    let (mut step, mut event) = (word(d, o)?, word(d, o + 4)?);
    let (mut now, mut tick, mut keys, mut then) = (Pose::default(), 0, Vec::<(u32, Pose)>::new(), None);
    loop {
        ensure!(keys.len() < 4096, "a clip that does not end");
        let [flags] = array(d, step + 4)?;
        let ticks = u32::from(flags & 63);
        let target = word(d, step)?;
        match flags >> 6 {
            // the end; the pose stays
            1 if !keys.is_empty() => break,
            2 if !keys.is_empty() => {
                // another clip follows: blended to its first pose, where it stands
                let (place, turn) = pose(d, word(d, word(d, target)?)?)?;
                let [_, up, _, x, y, z] = place;
                let [ahead, _, side] = now.travel;
                let mut p = Pose { travel: [ahead, up, side], root: [x, y, z], turn };
                for (to, from) in p.turn.iter_mut().flatten().zip(now.turn.as_flattened()) {
                    // the short way round
                    *to = from + (*to - from + 2048).rem_euclid(4096) - 2048;
                }
                tick += ticks.max(1);
                keys.push((tick, p));
                then = all.get(&target).and_then(|l| l.first()).copied();
                break;
            }
            _ => {}
        }
        let ([ahead, up, side, x, y, z], turn) = pose(d, target)?;
        let add = Pose { travel: [ahead, up, side], root: [x, y, z], turn };
        if keys.is_empty() {
            now = add;
        } else {
            now.travel.iter_mut().zip(add.travel).for_each(|(a, b)| *a += b);
            now.root.iter_mut().zip(add.root).for_each(|(a, b)| *a += b);
            now.turn.as_flattened_mut().iter_mut().zip(add.turn.as_flattened()).for_each(|(a, b)| *a += b);
            tick += ticks.max(1);
        }
        keys.push((tick, now));
        step += 8;
    }
    let (mut events, mut at) = (vec![], 0);
    loop {
        let [code, time] = array(d, event)?;
        at += u32::from(time & 63);
        if code != 0 {
            events.push((at, code));
        }
        if time & 0x40 != 0 || events.len() > 64 || at > 4096 {
            break;
        }
        event += 2;
    }
    Ok(Clip { ids: ids.to_vec(), keys, events, then })
}

#[test]
fn twelve_bit_values() -> Result<()> {
    let mut d = vec![0; 102];
    // the first two values: 0x7ff (-1 in 11 bits, twice that) and 0x001
    for (o, w) in [(12, 0x7ff0u16), (14, 0x0100)] {
        d.splice(o..o + 2, w.to_le_bytes());
    }
    assert_eq!(pose(&d, 0)?.1.first(), Some(&[-2, 2, 0]));
    Ok(())
}
