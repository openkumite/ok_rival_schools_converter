//! What each fighter's own code draws between its rigid parts: pieces that join two bones, and hanging cloth and hair.
//! They become one mesh skinned to the bones, and to nodes of their own for what swings.
use crate::bytes::{array, i16};
use crate::code;
use crate::disc::Image;
use crate::math::{M3, SCALE, V3, apply, euler, mul, position};
use crate::model::Prim;
use crate::pack::set;
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::f64::consts::TAU;

/// A piece between two bones: (fighter, addresses of [points, normals or 0, corners], the two bones, [points at each
/// bone, quads], texture corners or 0, palette column or colour).
type Joint = (usize, [usize; 3], [usize; 2], [usize; 2], usize, usize);

/// Chains of points that swing below a bone: the game moves them tick by tick, from what `code` sets up.
struct Cloth {
    fighter: usize,
    bone: usize,
    chains: usize,
    /// each piece's length as it is drawn
    pieces: &'static [Entry],
    /// a second point beside or beyond the others: at every point, or only after the last
    more: Option<([f64; 3], bool)>,
    corners: usize,
    quads: usize,
    uv: usize,
    palette: usize,
    code: Code,
    /// it swings to the sides too
    sways: bool,
    /// the thighs lift the first two chains
    thighs: bool,
}

/// The function that makes a cloth ready, where its pieces are then, and the size of one.
type Code = (u32, u32, u32);

#[derive(Clone, Copy)]
enum Entry {
    /// the same for every chain
    Long(i32),
    /// one i16 for each chain
    Table(usize),
}
use Entry::{Long, Table};

const NONE: Cloth = Cloth {
    fighter: 0,
    bone: 0,
    chains: 0,
    pieces: &[],
    more: None,
    corners: 0,
    quads: 0,
    uv: 0x370f4,
    palette: 0,
    code: (0, 0, 0),
    sways: false,
    thighs: false,
};

#[rustfmt::skip]
const CLOTHS: [Cloth; 13] = [
    Cloth { fighter: 1, bone: 0, chains: 8, pieces: &[Table(0x375a8), Long(265)], corners: 0x37520, quads: 14, palette: 0x70, code: (0x8010_6010, 0x8010_979c, 140), ..NONE },
    Cloth { fighter: 3, bone: 8, chains: 8, pieces: &[Long(150), Long(170)], corners: 0x37274, quads: 16, palette: 0xc0, code: (0x8010_59fc, 0x8010_a5e0, 140), thighs: true, ..NONE },
    Cloth { fighter: 7, bone: 0, chains: 1, pieces: &[Long(150), Long(150), Long(128)], more: Some(([-100., 0., 0.], true)), corners: 0x371e8, quads: 3, uv: 0x3718c, palette: 0x40, code: (0x8010_60f0, 0x8010_9ff0, 96), sways: true, ..NONE },
    Cloth { fighter: 13, bone: 0, chains: 1, pieces: &[Long(150), Long(150), Long(150)], more: Some(([-100., 0., 0.], true)), corners: 0x371f8, quads: 3, uv: 0x3719c, palette: 0xa0, code: (0x8010_61d0, 0x8010_9ac4, 96), sways: true, ..NONE },
    Cloth { fighter: 14, bone: 1, chains: 4, pieces: &[Long(126), Long(90)], more: Some(([0., 30., 62.], false)), corners: 0x37408, quads: 9, palette: 0xa0, code: (0x8010_6298, 0x8010_ad98, 96), ..NONE },
    Cloth { fighter: 14, bone: 0, chains: 6, pieces: &[Table(0x3758c)], corners: 0x3748c, quads: 5, uv: 0x37118, palette: 0x50, code: (0x8010_7304, 0x8010_b15c, 96), ..NONE },
    Cloth { fighter: 15, bone: 0, chains: 4, pieces: &[Table(0x3722c)], corners: 0x37180, quads: 3, palette: 0xe0, code: (0x8010_5450, 0x8010_7d3c, 96), sways: true, ..NONE },
    Cloth { fighter: 18, bone: 8, chains: 8, pieces: &[Long(150), Long(170)], corners: 0x37260, quads: 16, palette: 0xc0, code: (0x8010_63b4, 0x8010_ab1c, 140), thighs: true, ..NONE },
    Cloth { fighter: 18, bone: 1, chains: 1, pieces: &[Long(150), Long(150), Long(128)], more: Some(([-72., 0., 0.], true)), corners: 0x37438, quads: 3, uv: 0x37154, palette: 0x120, code: (0x8010_619c, 0x8010_b4a0, 140), ..NONE },
    Cloth { fighter: 19, bone: 8, chains: 8, pieces: &[Table(0x37620)], corners: 0x371d4, quads: 8, palette: 0x180, code: (0x8010_582c, 0x8010_8718, 140), ..NONE },
    Cloth { fighter: 20, bone: 0, chains: 6, pieces: &[Table(0x373b0)], corners: 0x37360, quads: 5, uv: 0x3712c, palette: 0xa0, code: (0x8010_5f14, 0x8010_87b0, 96), ..NONE },
    Cloth { fighter: 22, bone: 8, chains: 8, pieces: &[Table(0x375e8)], corners: 0x37218, quads: 8, palette: 0x130, code: (0x8010_5920, 0x8010_a124, 140), ..NONE },
    Cloth { fighter: 24, bone: 0, chains: 6, pieces: &[Table(0x37528)], corners: 0x374d4, quads: 6, palette: 0x30, code: (0x8010_6038, 0x8010_9e4c, 96), ..NONE },
];
/// Hair that is a chain of bones: the fighter, its first bone, how many, and the code.
const HAIR: [(usize, usize, usize, Code); 3] = [
    (8, 15, 3, (0x8010_6728, 0x8010_c504, 96)),
    (16, 15, 4, (0x8010_5850, 0x8010_7ff4, 96)),
    (23, 15, 3, (0x8010_679c, 0x8010_b8b4, 96)),
];

/// A piece of a chain in the game's memory.
struct Piece {
    /// its place on the one before it, or on the bone
    place: V3,
    /// what its setup turns it to: the side the chain hangs on
    side: i32,
    x: [i32; 2],
    y: [i32; 2],
    /// 1/29 of 16 lengths; the push for a unit of speed
    length: i32,
    push: i32,
    spring: i32,
    damp: i32,
}

/// Runs a cloth's setup and reads the pieces it made.
fn pieces(program: &[u8], f: &Image, (code, at, size): Code, count: usize) -> Result<Vec<Piece>> {
    let get = code::memory(program, f, code);
    let read = |i: usize| {
        let o = at + 4 + i as u32 * size;
        let half = |n: u32| i32::from(get(o + 64 + 2 * n) as u16 as i16);
        let whole = |n: u32| f64::from(get(o + 20 + 4 * n).cast_signed());
        let p = Piece {
            place: [whole(0), whole(1), whole(2)],
            side: half(6),
            x: [-half(13), half(12)],
            y: [half(6) - half(15), half(6) + half(14)],
            length: half(8),
            push: half(9),
            spring: half(10),
            damp: half(11),
        };
        ensure!(p.length > 0 && p.push > 0 && p.damp > 0, "a cloth's piece {i} is not set up");
        Ok(p)
    };
    (0..count).map(read).collect()
}

/// How a node swings, in metres, radians and ticks: see the README.
fn swing(p: &Piece, sways: bool, thigh: Option<usize>, hair: Option<usize>) -> Value {
    const UNIT: f64 = TAU / 65536.;
    // the ponytail's own scales; the ribbon has a spring and no weight
    let (push, weight, spring) = match hair {
        Some(16) => (1. / 16., 2., 1. / 4096.),
        Some(_) => (1., 0., 1. / 256.),
        None => (1., 1., 0.),
    };
    let short = |v: f64| (v * 1e6).round() / 1e6;
    let mut s = json!({
        "inertia": short(f64::from(p.push) * push * UNIT / SCALE),
        "gravity": short(7524. / f64::from(p.length) * weight * UNIT),
        "spring": short(f64::from(p.spring) * spring),
        "damp": short(f64::from(p.damp) / 256.),
        "x": p.x.map(|v| short(f64::from(v) * UNIT)),
    });
    if sways {
        let [lo, hi] = p.y;
        set(&mut s, "y", json!([-hi, -lo].map(|v| short(f64::from(v) * UNIT))));
    }
    // (the hair's pieces are shorter here than its bones)
    if hair.is_some() {
        set(&mut s, "place", json!(position(p.place)));
    }
    if let Some(b) = thigh {
        set(&mut s, "thigh", format!("bone_{b:02}"));
    }
    s
}

/// A node that moves points of the skinned mesh and swings.
pub struct Node {
    /// the bone it hangs on, or, counted on from the bones, the node before it
    pub on: usize,
    pub place: V3,
    /// about x and about y, as it hangs at rest
    pub turn: [i32; 2],
    /// where it is, and how it is turned, when no bone is
    pub rest: (V3, M3),
    pub swing: Value,
}

/// How a fighter's hair swings that is bones: their numbers, and how far each is turned about x at rest.
pub fn hair(program: &[u8], f: &Image, number: usize) -> Result<Vec<(usize, i32, Value)>> {
    let mut out = vec![];
    for &(_, first, count, code) in HAIR.iter().filter(|h| h.0 == number) {
        let mut down = 0;
        for (i, p) in pieces(program, f, code, count)?.iter().enumerate() {
            // (the ponytail hangs; the ribbon stays as it is made)
            let turn = if number == 16 { (-p.x[0] >> 4).min(1024 - down) } else { 0 };
            down += turn;
            out.push((first + i, -turn, swing(p, number == 16, None, Some(number))));
        }
    }
    Ok(out)
}

#[rustfmt::skip]
const JOINTS: [Joint; 110] = [
    (1, [0x371bc, 0x0, 0x3723c], [0, 8], [8, 8], 0x3712c, 0xa0),
    (1, [0x373e8, 0x0, 0x37448], [1, 0], [6, 6], 0x371a4, 0x10),
    (2, [0x371c8, 0x0, 0x37238], [0, 0], [7, 6], 0x37124, 0x10),
    (2, [0x3729c, 0x0, 0x372fc], [0, 8], [6, 6], 0x370f4, 0x0),
    (2, [0x37488, 0x0, 0x37528], [2, 3], [5, 5], 0x37180, 0x0),
    (2, [0x374d8, 0x0, 0x37528], [5, 6], [5, 5], 0x37194, 0x0),
    (2, [0x3738c, 0x0, 0x3746c], [9, 10], [7, 7], 0x37148, 0x0),
    (2, [0x373fc, 0x0, 0x3746c], [12, 13], [7, 7], 0x37164, 0x0),
    (2, [0x37314, 0x0, 0x37374], [1, 0], [6, 6], 0x3710c, 0x40),
    (3, [0x372b4, 0x0, 0x37334], [0, 8], [8, 8], 0x0, 0xffffff),
    (3, [0x37354, 0x373cc, 0x373b4], [9, 10], [6, 6], 0x0, 0x8da2f3),
    (3, [0x3742c, 0x3748c, 0x373b4], [12, 13], [6, 6], 0x0, 0x8da2f3),
    (3, [0x37640, 0x0, 0x376c0], [1, 0], [8, 8], 0x0, 0x8ca0e0),
    (4, [0x37160, 0x0, 0x371c0], [0, 8], [6, 6], 0x37108, 0x100),
    (4, [0x371d8, 0x0, 0x37278], [2, 3], [5, 5], 0x37138, 0x40),
    (4, [0x37228, 0x0, 0x37278], [5, 6], [5, 5], 0x3714c, 0x40),
    (4, [0x3728c, 0x0, 0x372ec], [1, 0], [6, 6], 0x37120, 0x10),
    (5, [0x37190, 0x37210, 0x37290], [0, 8], [8, 8], 0x370f4, 0x10),
    (5, [0x372b0, 0x37328, 0x37310], [9, 10], [6, 6], 0x37114, 0x80),
    (5, [0x37388, 0x373e8, 0x37310], [12, 13], [6, 6], 0x3712c, 0x80),
    (5, [0x37648, 0x37210, 0x376c8], [1, 0], [8, 8], 0x3716c, 0x40),
    (5, [0x37594, 0x37210, 0x375e4], [2, 3], [5, 5], 0x37144, 0x10),
    (5, [0x375f8, 0x37210, 0x375e4], [5, 6], [5, 5], 0x37158, 0x10),
    (6, [0x3714c, 0x0, 0x371cc], [0, 8], [8, 8], 0x370f4, 0x70),
    (6, [0x371ec, 0x0, 0x3728c], [2, 3], [5, 5], 0x37114, 0x70),
    (6, [0x3723c, 0x0, 0x3728c], [5, 6], [5, 5], 0x37128, 0x70),
    (6, [0x372e4, 0x0, 0x37334], [0, 0], [5, 4], 0x3713c, 0x40),
    (7, [0x37200, 0x0, 0x37280], [0, 8], [8, 8], 0x370f4, 0x30),
    (7, [0x37300, 0x0, 0x37360], [9, 10], [6, 6], 0x3714c, 0xa0),
    (7, [0x372a0, 0x0, 0x37360], [12, 13], [6, 6], 0x37134, 0xa0),
    (7, [0x37378, 0x0, 0x37418], [2, 3], [5, 5], 0x37164, 0x70),
    (7, [0x373c8, 0x0, 0x37418], [5, 6], [5, 5], 0x37178, 0x70),
    (7, [0x3742c, 0x0, 0x374ac], [1, 0], [8, 8], 0x37114, 0x20),
    (8, [0x37248, 0x372c8, 0x37348], [0, 8], [8, 8], 0x37144, 0x70),
    (8, [0x37368, 0x373c8, 0x374e8], [9, 10], [6, 6], 0x37164, 0x90),
    (8, [0x37428, 0x37488, 0x374e8], [12, 13], [6, 6], 0x3717c, 0x90),
    (8, [0x376a8, 0x37718, 0x37868], [18, 0], [7, 7], 0x371a4, 0xf0),
    (8, [0x37788, 0x377f8, 0x37868], [19, 0], [7, 7], 0x371c0, 0xf0),
    (8, [0x37884, 0x37904, 0x37984], [8, 8], [8, 7], 0x371dc, 0x180),
    (8, [0x375b4, 0x0, 0x37604], [1, 0], [5, 5], 0x371f8, 0x60),
    (8, [0x37618, 0x0, 0x37658], [9, 9], [4, 2], 0x37194, 0x90),
    (8, [0x37660, 0x0, 0x376a0], [12, 12], [4, 2], 0x3719c, 0x90),
    (9, [0x371d4, 0x0, 0x37244], [0, 8], [7, 7], 0x370f4, 0x0),
    (9, [0x374ac, 0x0, 0x3750c], [1, 0], [6, 6], 0x37198, 0x10),
    (9, [0x37524, 0x37584, 0x376a4], [9, 9], [6, 6], 0x37168, 0x30),
    (9, [0x375e4, 0x37644, 0x376a4], [12, 12], [6, 6], 0x37180, 0x30),
    (10, [0x371a8, 0x0, 0x37208], [0, 8], [6, 6], 0x370f4, 0x40),
    (10, [0x37220, 0x0, 0x372e0], [9, 10], [6, 6], 0x3710c, 0xb0),
    (10, [0x37280, 0x0, 0x372e0], [12, 13], [6, 6], 0x37124, 0xb0),
    (10, [0x373d0, 0x0, 0x37430], [1, 0], [6, 6], 0x3716c, 0x0),
    (10, [0x372f8, 0x0, 0x373b8], [2, 3], [6, 6], 0x3713c, 0x30),
    (10, [0x37358, 0x0, 0x373b8], [5, 6], [6, 6], 0x37154, 0x30),
    (11, [0x371b8, 0x0, 0x37238], [0, 8], [8, 8], 0x370f4, 0x0),
    (11, [0x37258, 0x0, 0x37318], [9, 10], [6, 6], 0x37114, 0x0),
    (11, [0x372b8, 0x0, 0x37318], [12, 13], [6, 6], 0x3712c, 0x0),
    (11, [0x37330, 0x0, 0x373d0], [2, 3], [5, 5], 0x37144, 0x0),
    (11, [0x37380, 0x0, 0x373d0], [5, 6], [5, 5], 0x37158, 0x0),
    (12, [0x3711c, 0x0, 0x3719c], [0, 8], [8, 8], 0x370f4, 0x20),
    (12, [0x371bc, 0x0, 0x371fc], [11, 11], [2, 1], 0x37114, 0x0),
    (12, [0x371dc, 0x0, 0x371fc], [14, 14], [2, 1], 0x37118, 0x0),
    (13, [0x37454, 0x0, 0x374d4], [1, 0], [8, 8], 0x37114, 0x10),
    (13, [0x37204, 0x0, 0x37284], [0, 8], [8, 8], 0x370f4, 0x40),
    (13, [0x372a4, 0x0, 0x37364], [9, 10], [6, 6], 0x37134, 0x50),
    (13, [0x37304, 0x0, 0x37364], [12, 13], [6, 6], 0x3714c, 0x50),
    (13, [0x3737c, 0x0, 0x3743c], [2, 3], [6, 6], 0x37164, 0x60),
    (13, [0x373dc, 0x0, 0x3743c], [5, 6], [6, 6], 0x3717c, 0x60),
    (13, [0x374f4, 0x0, 0x37534], [1, 1], [4, 2], 0x37194, 0x30),
    (14, [0x3713c, 0x371b4, 0x3719c], [9, 10], [6, 6], 0x0, 0x548bcc),
    (14, [0x37214, 0x37274, 0x3719c], [12, 13], [6, 6], 0x0, 0x548bcc),
    (14, [0x374a0, 0x0, 0x374d0], [9, 12], [3, 2], 0x3712c, 0x30),
    (14, [0x374d8, 0x0, 0x37508], [12, 9], [3, 2], 0x37134, 0x30),
    (15, [0x3718c, 0x0, 0x3720c], [0, 8], [8, 8], 0x37100, 0x0),
    (16, [0x37148, 0x0, 0x37188], [8, 9], [2, 1], 0x37400, 0x60),
    (16, [0x37168, 0x0, 0x37188], [8, 12], [2, 1], 0x37404, 0x60),
    (16, [0x3718c, 0x0, 0x371cc], [12, 9], [4, 6], 0x37408, 0x60),
    (16, [0x371e4, 0x0, 0x37264], [0, 8], [8, 8], 0x373c4, 0x10),
    (17, [0x37180, 0x0, 0x37200], [1, 1], [8, 7], 0x370f4, 0x40),
    (17, [0x3721c, 0x0, 0x3729c], [0, 8], [8, 8], 0x37110, 0x30),
    (17, [0x372bc, 0x0, 0x3737c], [9, 10], [6, 6], 0x37150, 0x0),
    (17, [0x3731c, 0x0, 0x3737c], [12, 13], [6, 6], 0x37168, 0x0),
    (17, [0x374e8, 0x0, 0x37568], [1, 0], [8, 8], 0x37130, 0x40),
    (17, [0x37394, 0x373e4, 0x374d4], [2, 3], [5, 5], 0x0, 0x98b5ff),
    (17, [0x37434, 0x37484, 0x374d4], [5, 6], [5, 5], 0x0, 0x98b5ff),
    (18, [0x37444, 0x374c4, 0x37544], [0, 8], [8, 8], 0x37134, 0x10),
    (18, [0x372a0, 0x37300, 0x37360], [9, 10], [6, 6], 0x0, 0x9fbeff),
    (18, [0x37378, 0x373d8, 0x37360], [12, 13], [6, 6], 0x0, 0x9fbeff),
    (20, [0x372dc, 0x0, 0x372fc], [0, 0], [2, 1], 0x37140, 0x90),
    (20, [0x37164, 0x0, 0x371e4], [0, 8], [8, 8], 0x37144, 0x20),
    (20, [0x37204, 0x0, 0x372c4], [9, 10], [6, 6], 0x370fc, 0x30),
    (20, [0x37264, 0x0, 0x372c4], [12, 13], [6, 6], 0x37114, 0x30),
    (21, [0x37134, 0x371b4, 0x37234], [0, 8], [8, 8], 0x370f4, 0xdc),
    (21, [0x37540, 0x0, 0x375c0], [1, 0], [8, 8], 0x37114, 0x0),
    (21, [0x37254, 0x372cc, 0x372b4], [9, 10], [6, 6], 0x0, 0x97afff),
    (21, [0x3732c, 0x3738c, 0x372b4], [12, 13], [6, 6], 0x0, 0x97afff),
    (21, [0x373ec, 0x3743c, 0x3752c], [2, 3], [5, 5], 0x0, 0x97afff),
    (21, [0x3748c, 0x374dc, 0x3752c], [5, 6], [5, 5], 0x0, 0x97afff),
    (22, [0x37238, 0x0, 0x372b8], [0, 8], [8, 8], 0x37114, 0x110),
    (22, [0x37524, 0x0, 0x375a4], [1, 0], [8, 8], 0x37134, 0x170),
    (22, [0x375c4, 0x0, 0x375e4], [0, 0], [2, 1], 0x37154, 0x180),
    (22, [0x372d8, 0x37338, 0x37398], [9, 10], [6, 6], 0x0, 0x7c9cdb),
    (22, [0x373b0, 0x37410, 0x37398], [12, 13], [6, 6], 0x0, 0x7c9cdb),
    (23, [0x3722c, 0x372ac, 0x3732c], [0, 8], [8, 8], 0x37144, 0x160),
    (23, [0x37868, 0x378a8, 0x378a8], [12, 9], [4, 3], 0x371a4, 0x190),
    (23, [0x378b4, 0x378a8, 0x37904], [9, 12], [5, 4], 0x371b0, 0x190),
    (23, [0x37598, 0x0, 0x375e8], [1, 0], [5, 5], 0x371dc, 0x10),
    (23, [0x3734c, 0x373ac, 0x374cc], [9, 10], [6, 6], 0x0, 0x374f5f),
    (23, [0x3740c, 0x3746c, 0x374cc], [12, 13], [6, 6], 0x0, 0x374f5f),
    (24, [0x371b0, 0x0, 0x37210], [1, 0], [6, 6], 0x3710c, 0xe0),
    (24, [0x372dc, 0x37354, 0x3733c], [9, 10], [6, 6], 0x0, 0x99b2ff),
    (24, [0x373b4, 0x37414, 0x3733c], [12, 13], [6, 6], 0x0, 0x99b2ff),
];

/// A point of the skinned mesh: its place when no bone is turned, and the bone or node that moves it.
#[derive(Clone, Copy)]
struct Point {
    v: V3,
    by: usize,
}

/// All the soft parts of a fighter, and the nodes that swing (they count on from the bones); `rest`: where each bone is
/// when none is turned.
pub fn parts(program: &[u8], f: &Image, number: usize, rest: &[V3]) -> Result<(Vec<Prim>, Vec<Node>)> {
    let mut out = vec![];
    for &(_, [points, normals, corners], bones, [n, quads], uv, paint) in JOINTS.iter().filter(|j| j.0 == number) {
        let mut l = vec![];
        let mut turned = vec![];
        for i in 0..n * 2 {
            let by = if i < n { bones[0] } else { bones[1] };
            l.push(Point { v: plus(at(rest, by), vector(f, points + i * 8)?), by });
            if normals != 0 {
                turned.push(vector(f, normals + i * 8)?.map(|c| c as i16));
            }
        }
        quads_of(f, (corners, quads), &l, &turned, (uv, paint), false, &mut out)?;
    }
    let mut nodes: Vec<Node> = vec![];
    for c in CLOTHS.iter().filter(|c| c.fighter == number) {
        let mut l = vec![];
        let all = pieces(program, f, c.code, c.chains * c.pieces.len())?;
        for (i, chain) in all.chunks(c.pieces.len()).enumerate() {
            let (mut p, mut down) = (at(rest, c.bone), 0);
            let mut end = [0.; 3];
            for (k, (piece, length)) in chain.iter().zip(c.pieces).enumerate() {
                let n = nodes.len();
                let mut piece = Piece { ..*piece };
                if k == 0 {
                    end = piece.place;
                    p = plus(p, end);
                }
                // it hangs straight down, or as low as it may
                let turn = (-piece.x[0] >> 4).min(1024 - down);
                down += turn;
                // (the code sets this limit anew all the time, to nothing while the piece above is at its own)
                let straight = matches!(c.fighter, 1 | 3 | 18) && c.chains == 8 && i < 2 && k == 1;
                if straight {
                    piece.x[0] = -0x1000;
                }
                let m = mul(&euler([0, chain.first().map_or(0, |p| p.side >> 4), 0]), &euler([-down, 0, 0]));
                let thigh = (c.thighs && k == 0).then(|| [12, 9].get(i).copied()).flatten();
                let mut swing = swing(&piece, c.sways, thigh, None);
                if straight {
                    set(&mut swing, "straight", true);
                }
                nodes.push(Node {
                    on: if k == 0 { c.bone } else { rest.len() + n - 1 },
                    place: end,
                    turn: [-turn, piece.side >> 4],
                    rest: (p, m),
                    swing,
                });
                let by = rest.len() + n;
                let mut push = |v: V3| l.push(Point { v, by });
                if k == 0 {
                    push(p);
                    if let Some((beside, true)) = c.more {
                        push(plus(p, apply(&m, beside)));
                    }
                }
                let length = match *length {
                    Long(l) => l,
                    Table(o) => i16(&f.data, o + i * 2)?.into(),
                };
                end = [0., 0., f64::from(length)];
                p = plus(p, apply(&m, end));
                push(p);
                if let Some((beside, always)) = c.more
                    && (always || k + 1 == c.pieces.len())
                {
                    push(plus(p, apply(&m, beside)));
                }
            }
        }
        quads_of(f, (c.corners, c.quads), &l, &[], (c.uv, c.palette), true, &mut out)?;
    }
    Ok((out, nodes))
}

fn vector(f: &Image, o: usize) -> Result<V3> {
    Ok([i16(&f.data, o)?.into(), i16(&f.data, o + 2)?.into(), i16(&f.data, o + 4)?.into()])
}

fn at(rest: &[V3], bone: usize) -> V3 {
    rest.get(bone).copied().unwrap_or_default()
}

fn plus([a, b, c]: V3, [x, y, z]: V3) -> V3 {
    [a + x, b + y, c + z]
}

/// Quads with their four corners in the order of the console's: two triangles, 0 1 2 and 1 2 3.
fn quads_of(
    f: &Image,
    (corners, count): (usize, usize),
    l: &[Point],
    normals: &[[i16; 3]],
    (uv, paint): (usize, usize),
    double: bool,
    out: &mut Vec<Prim>,
) -> Result<()> {
    for q in 0..count {
        let c = array::<4>(&f.data, corners + q * 4)?.map(usize::from);
        ensure!(c.iter().all(|&i| i < l.len()), "a soft part has no point {c:?} of {}", l.len());
        let p: Vec<Point> = c.iter().filter_map(|&i| l.get(i).copied()).collect();
        let mut prim = Prim {
            v: p.iter().map(|p| p.v.map(|c| c as i16)).collect(),
            n: c.iter().filter_map(|&i| normals.get(i).copied()).collect(),
            uv: vec![],
            rgb: vec![[128; 3]; 4],
            tpage: 8,
            clut: 0,
            semi: false,
            double,
            pull: p.iter().map(|p| [(p.by, 1.), (0, 0.), (0, 0.)]).collect(),
        };
        if prim.n.is_empty() {
            prim.n = vec![flat(&prim.v); 4];
        }
        if uv == 0 {
            let [r, g, b, _] = (paint as u32).to_le_bytes();
            prim.rgb = vec![[r, g, b]; 4];
        } else {
            let [u0, v0, u1, v1] = array(&f.data, uv + q * 4)?;
            prim.uv = vec![[u0, v0], [u1, v0], [u0, v1], [u1, v1]];
            prim.clut = u16::try_from(496 << 6 | paint >> 4)?;
        }
        out.push(prim);
    }
    Ok(())
}

/// The way a face looks: out of its first triangle, as the console sees front faces, and as the program's own normals do.
fn flat(v: &[[i16; 3]]) -> [i16; 3] {
    let [Some(a), Some(b), Some(c)] = [0, 1, 2].map(|i| v.get(i).map(|v| v.map(f64::from))) else { return [0; 3] };
    let (x, y) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
    let n = [y[1] * x[2] - y[2] * x[1], y[2] * x[0] - y[0] * x[2], y[0] * x[1] - y[1] * x[0]];
    let l = n.iter().map(|c| c * c).sum::<f64>().sqrt().max(1.);
    n.map(|c| (c / l * 4096.) as i16)
}
