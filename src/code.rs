//! What a state's own code plays after its first clip. The code is MIPS, in the fighter's file; it is not run but
//! followed, both ways at every branch that depends on more than the state's argument.
use crate::bytes::word;
use std::collections::BTreeSet;

/// Registers whose value is known.
type Known = [Option<u32>; 32];

/// The calls at `start` that name a clip, in the code's order: (animation, its first tick).
/// shortcut: a clip is known by its number (1000 to 2999) as a call's second argument through a table of functions,
/// upgrade to telling the functions apart if a wrong clip shows up.
pub fn clips(d: &[u8], base: usize, start: usize, argument: u32) -> Vec<(usize, u32)> {
    let mut first: Known = [None; 32];
    let [zero, _, _, _, _, a1, ..] = &mut first;
    (*zero, *a1) = (Some(0), Some(argument));
    let (mut found, mut met) = (BTreeSet::new(), BTreeSet::new());
    let mut todo = vec![(start, first, 0)];
    while let Some((mut pc, mut r, depth)) = todo.pop() {
        // (the limit: far more than any of the disc's)
        while met.len() < 20_000 && met.insert((pc, r)) {
            let Some(o) = pc.checked_sub(base) else { break };
            let (Ok(w), Ok(slot)) = (word(d, o), word(d, o + 4)) else { break };
            let (op, s, t) = (w >> 26, get(&r, w >> 21), get(&r, w >> 16));
            let there = (pc + 4).wrapping_add_signed(isize::from(w as u16 as i16) * 4);
            let far = pc & 0xf000_0000 | (w & 0x3ff_ffff) << 2;
            match (op, w & 63) {
                (1 | 4..=7, _) => {
                    let sign = s.map(u32::cast_signed);
                    let jumps = match op {
                        4 => s.zip(t).map(|(s, t)| s == t),
                        5 => s.zip(t).map(|(s, t)| s != t),
                        6 => sign.map(|s| s <= 0),
                        7 => sign.map(|s| s > 0),
                        _ => sign.map(|s| (s < 0) != (w >> 16 & 1 != 0)),
                    };
                    step(slot, &mut r);
                    if jumps.is_none() {
                        todo.push((there, r, depth));
                    }
                    pc = if jumps == Some(true) { there } else { pc + 8 };
                }
                (2, _) => {
                    step(slot, &mut r);
                    pc = far;
                }
                (3, _) | (0, 9) => {
                    step(slot, &mut r);
                    if op == 0 {
                        if let Some(a @ 1000..3000) = get(&r, 5) {
                            found.insert((pc, a as usize, get(&r, 7).filter(|&t| t < 256).unwrap_or(0)));
                        }
                    } else if depth < 2 {
                        let mut inside: Known = [None; 32];
                        for (i, (to, from)) in inside.iter_mut().zip(r).enumerate() {
                            *to = from.filter(|_| i == 0 || (4..8).contains(&i));
                        }
                        todo.push((far, inside, depth + 1));
                    }
                    // a call keeps s0 to s7 and what follows t9
                    for (i, v) in r.iter_mut().enumerate() {
                        *v = v.filter(|_| i == 0 || (16..24).contains(&i) || i > 25);
                    }
                    pc += 8;
                }
                (0, 8) => break,
                _ => {
                    step(w, &mut r);
                    pc += 4;
                }
            }
        }
    }
    let mut out: Vec<(usize, u32)> = vec![];
    for (_, a, from) in found {
        if out.iter().all(|o| o.0 != a) {
            out.push((a, from));
        }
    }
    out
}

fn get(r: &Known, i: usize) -> Option<u32> {
    r.get(i & 31).copied().flatten()
}

/// One instruction that does not jump.
fn step(w: usize, r: &mut Known) {
    let (s, t, low) = (get(r, w >> 21), get(r, w >> 16), w as u32 & 0xffff);
    let signed = i32::from(low as u16 as i16).cast_unsigned();
    let shift = w >> 6 & 31;
    let (to, v) = match (w >> 26, w & 63) {
        (9, _) => (w >> 16, s.map(|s| s.wrapping_add(signed))),
        (10, _) => (w >> 16, s.map(|s| u32::from(s.cast_signed() < signed.cast_signed()))),
        (12, _) => (w >> 16, s.map(|s| s & low)),
        (13, _) => (w >> 16, s.map(|s| s | low)),
        (15, _) => (w >> 16, Some(low << 16)),
        (8 | 11 | 14 | 32..=38, _) => (w >> 16, None),
        (0, 0x21) => (w >> 11, s.zip(t).map(|(s, t)| s.wrapping_add(t))),
        (0, 0x25) => (w >> 11, s.zip(t).map(|(s, t)| s | t)),
        (0, 0) => (w >> 11, t.map(|t| t << shift)),
        (0, 3) => (w >> 11, t.map(|t| (t.cast_signed() >> shift).cast_unsigned())),
        (0, _) => (w >> 11, None),
        _ => return,
    };
    if let Some(r) = r.get_mut(to & 31).filter(|_| to & 31 != 0) {
        *r = v;
    }
}

#[test]
fn follows_the_argument() {
    // argument 0 plays 1108, else 1109 from tick 2
    let code: [u32; 9] = [
        0x14a0_0003, // bnez a1, +3
        0x0000_3821, // move a3, zero
        0x1000_0003, // b +3
        0x2405_0454, // li a1, 1108
        0x2405_0455, // li a1, 1109
        0x2407_0002, // li a3, 2
        0x0040_f809, // jalr v0
        0,
        0x03e0_0008, // jr ra
    ];
    let d: Vec<u8> = code.iter().chain(&[0]).flat_map(|w| w.to_le_bytes()).collect();
    assert_eq!(clips(&d, 0x1000, 0x1000, 0), [(1108, 0)]);
    assert_eq!(clips(&d, 0x1000, 0x1000, 1), [(1109, 2)]);
}
