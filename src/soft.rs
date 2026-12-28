//! What each fighter's own code draws between its rigid parts: pieces that join two bones, and hanging cloth and hair.
//! They become one mesh skinned to the bones.
use crate::bytes::{array, i16};
use crate::disc::Image;
use crate::math::{V3, sin_cos};
use crate::model::Prim;
use anyhow::{Result, ensure};

/// A piece between two bones: (fighter, addresses of [points, normals or 0, corners], the two bones, [points at each
/// bone, quads], texture corners or 0, palette column or colour).
type Joint = (usize, [usize; 3], [usize; 2], [usize; 2], usize, usize);

/// Chains of points that swing below a bone. The game moves them; here they hang as low as their limits let them.
struct Cloth {
    fighter: usize,
    bone: usize,
    chains: usize,
    roots: usize,
    /// each chain's direction: the first and the step to the next, or a table
    yaw: Entry,
    /// each piece's length, and how far down from the one before it may turn
    pieces: &'static [(Entry, i32)],
    /// a second point beside or beyond the others: at every point, or only after the last
    more: Option<([f64; 3], bool)>,
    corners: usize,
    quads: usize,
    uv: usize,
    palette: usize,
}

#[derive(Clone, Copy)]
enum Entry {
    /// a first value and the step for each chain
    Step(i32, i32),
    /// one i16 for each chain
    Table(usize),
}
use Entry::{Step, Table};

const fn long(l: i32) -> Entry {
    Step(l, 0)
}

const NONE: Cloth = Cloth {
    fighter: 0,
    bone: 0,
    chains: 0,
    roots: 0,
    yaw: long(0),
    pieces: &[],
    more: None,
    corners: 0,
    quads: 0,
    uv: 0x370f4,
    palette: 0,
};
/// All around, from the front left.
const AROUND: Entry = Step(0x700, 0x200);

#[rustfmt::skip]
const CLOTHS: [Cloth; 13] = [
    Cloth { fighter: 1, bone: 0, chains: 8, roots: 0x37558, yaw: Table(0x37598), pieces: &[(Table(0x375a8), 0x480), (long(265), 0)], corners: 0x37520, quads: 14, palette: 0x70, ..NONE },
    Cloth { fighter: 3, bone: 8, chains: 8, roots: 0x37134, yaw: AROUND, pieces: &[(long(150), 0x280), (long(170), 0x100)], corners: 0x37274, quads: 16, palette: 0xc0, ..NONE },
    Cloth { fighter: 7, bone: 0, chains: 1, roots: 0x37198, yaw: long(0x800), pieces: &[(long(150), 0x280), (long(150), 0x200), (long(128), 0x200)], more: Some(([-100., 0., 0.], true)), corners: 0x371e8, quads: 3, uv: 0x3718c, palette: 0x40 },
    Cloth { fighter: 13, bone: 0, chains: 1, roots: 0x371a8, yaw: long(0x800), pieces: &[(long(150), 0x200), (long(150), 0x180), (long(150), 0x180)], more: Some(([-100., 0., 0.], true)), corners: 0x371f8, quads: 3, uv: 0x3719c, palette: 0xa0 },
    Cloth { fighter: 14, bone: 1, chains: 4, roots: 0x37510, yaw: Step(0x2aa, -0x155), pieces: &[(long(126), 0x280), (long(90), 0x100)], more: Some(([0., 30., 62.], false)), corners: 0x37408, quads: 9, palette: 0xa0, ..NONE },
    Cloth { fighter: 14, bone: 0, chains: 6, roots: 0x37550, yaw: Table(0x37580), pieces: &[(Table(0x3758c), 0x2c0)], corners: 0x3748c, quads: 5, uv: 0x37118, palette: 0x50, ..NONE },
    Cloth { fighter: 15, bone: 0, chains: 4, roots: 0x37120, pieces: &[(Table(0x3722c), 0x280)], corners: 0x37180, quads: 3, palette: 0xe0, ..NONE },
    Cloth { fighter: 18, bone: 8, chains: 8, roots: 0x37160, yaw: AROUND, pieces: &[(long(150), 0x200), (long(170), 0x100)], corners: 0x37260, quads: 16, palette: 0xc0, ..NONE },
    Cloth { fighter: 18, bone: 1, chains: 1, roots: 0x37564, pieces: &[(long(150), 0x200), (long(150), 0x180), (long(128), 0x180)], more: Some(([-72., 0., 0.], true)), corners: 0x37438, quads: 3, uv: 0x37154, palette: 0x120, ..NONE },
    Cloth { fighter: 19, bone: 8, chains: 8, roots: 0x37114, yaw: AROUND, pieces: &[(Table(0x37620), 0x380)], corners: 0x371d4, quads: 8, palette: 0x180, ..NONE },
    Cloth { fighter: 20, bone: 0, chains: 6, roots: 0x37374, yaw: Table(0x373a4), pieces: &[(Table(0x373b0), 0x2c0)], corners: 0x37360, quads: 5, uv: 0x3712c, palette: 0xa0, ..NONE },
    Cloth { fighter: 22, bone: 8, chains: 8, roots: 0x37158, yaw: AROUND, pieces: &[(Table(0x375e8), 0x280)], corners: 0x37218, quads: 8, palette: 0x130, ..NONE },
    Cloth { fighter: 24, bone: 0, chains: 6, roots: 0x374ec, yaw: Table(0x3751c), pieces: &[(Table(0x37528), 0x480)], corners: 0x374d4, quads: 6, palette: 0x30, ..NONE },
];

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

/// A point of the skinned mesh: its place with every bone unturned, and up to three bones with their share of it.
#[derive(Clone, Copy)]
struct Point {
    v: V3,
    pull: [(usize, f32); 3],
}

/// All the soft parts of a fighter; `rest`: where each bone is when none is turned.
pub fn parts(f: &Image, number: usize, rest: &[V3]) -> Result<Vec<Prim>> {
    let mut out = vec![];
    for &(_, [points, normals, corners], bones, [n, quads], uv, paint) in JOINTS.iter().filter(|j| j.0 == number) {
        let mut l = vec![];
        let mut turned = vec![];
        for i in 0..n * 2 {
            let bone = if i < n { bones[0] } else { bones[1] };
            l.push(Point { v: add(rest, bone, vector(f, points + i * 8)?), pull: only(bone) });
            if normals != 0 {
                turned.push(vector(f, normals + i * 8)?.map(|c| c as i16));
            }
        }
        quads_of(f, (corners, quads), &l, &turned, (uv, paint), false, &mut out)?;
    }
    for c in CLOTHS.iter().filter(|c| c.fighter == number) {
        let mut l = vec![];
        for i in 0..c.chains {
            let pick = |e: Entry| match e {
                Step(first, step) => Ok(first + step * i as i32),
                Table(o) => i16(&f.data, o + i * 2).map(i32::from),
            };
            let yaw = match c.yaw {
                Table(_) => pick(c.yaw)? >> 4,
                Step(..) => pick(c.yaw)?,
            };
            let (sy, cy) = sin_cos(yaw);
            let (mut p, mut down) = (vector(f, c.roots + i * 8)?, 0);
            let mut push = |p: V3, k: usize| l.push(Point { v: add(rest, c.bone, p), pull: pull(c.bone, p, k) });
            // from a point's own axes (z along the chain) to the bone's
            let turn = |[x, y, z]: V3, down: i32| {
                let (s, co) = sin_cos(down);
                let (y, z) = (y * co + z * s, z * co - y * s);
                [x * cy + z * sy, y, z * cy - x * sy]
            };
            let plus = |a: V3, b: V3| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
            push(p, 0);
            for (k, &(length, limit)) in c.pieces.iter().enumerate() {
                if let (Some((by, true)), 0) = (c.more, k) {
                    push(plus(p, turn(by, 0)), 0);
                }
                // straight down is a quarter turn
                down = (down + limit).min(1024);
                p = plus(p, turn([0., 0., f64::from(pick(length)?)], down));
                push(p, k + 1);
                if let Some((by, always)) = c.more
                    && (always || k + 1 == c.pieces.len())
                {
                    push(plus(p, turn(by, down)), k + 1);
                }
            }
        }
        quads_of(f, (c.corners, c.quads), &l, &[], (c.uv, c.palette), true, &mut out)?;
    }
    Ok(out)
}

fn vector(f: &Image, o: usize) -> Result<V3> {
    Ok([i16(&f.data, o)?.into(), i16(&f.data, o + 2)?.into(), i16(&f.data, o + 4)?.into()])
}

fn add(rest: &[V3], bone: usize, v: V3) -> V3 {
    let r = rest.get(bone).copied().unwrap_or_default();
    [r[0] + v[0], r[1] + v[1], r[2] + v[2]]
}

fn only(bone: usize) -> [(usize, f32); 3] {
    [(bone, 1.), (0, 0.), (0, 0.)]
}

/// Which bones move a point of a cloth. shortcut: a skirt follows the thighs halfway instead of being simulated against
/// them, simulate the chains (0x801064e8 in PL031) if skirts must swing.
fn pull(bone: usize, p: V3, k: usize) -> [(usize, f32); 3] {
    if bone != 8 || k == 0 {
        return only(bone);
    }
    let left = (0.5 + p[0] / 400.).clamp(0., 1.) as f32;
    [(8, 0.5), (12, 0.5 * left), (9, 0.5 * (1. - left))]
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
            pull: p.iter().map(|p| p.pull).collect(),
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

/// The way a face looks: out of its first triangle, as the console sees front faces.
fn flat(v: &[[i16; 3]]) -> [i16; 3] {
    let [Some(a), Some(b), Some(c)] = [0, 1, 2].map(|i| v.get(i).map(|v| v.map(f64::from))) else { return [0; 3] };
    let (x, y) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
    let n = [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
    let l = n.iter().map(|c| c * c).sum::<f64>().sqrt().max(1.);
    n.map(|c| (c / l * 4096.) as i16)
}
