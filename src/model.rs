//! The fighters' models: lists of ready GPU packets, each followed by its vertices, normals and colours.
use crate::bytes::{array, i16, u16, word};
use anyhow::{Result, ensure};

pub struct Prim {
    pub v: Vec<[i16; 3]>,
    /// one normal per vertex; empty when the primitive ignores lighting
    pub n: Vec<[i16; 3]>,
    pub uv: Vec<[u8; 2]>,
    pub rgb: Vec<[u8; 3]>,
    pub tpage: u16,
    pub clut: u16,
    pub semi: bool,
    pub double: bool,
    /// per corner, the bones that move it and how much; empty: the one the model hangs on
    pub pull: Vec<[(usize, f32); 3]>,
}

/// One kind of record; offsets in words.
struct Kind {
    size: usize,
    corners: usize,
    textured: bool,
    /// first vertex; the others follow
    v: usize,
    n: usize,
    /// one normal per corner
    smooth: bool,
    colour: usize,
}

const fn kind(size: usize, corners: usize, textured: bool, v: usize, n: usize, smooth: bool, colour: usize) -> Kind {
    Kind { size, corners, textured, v, n, smooth, colour }
}

/// The eight lists of a model, in order. A record begins with its packet twice (one per frame buffer).
const KINDS: [Kind; 8] = [
    kind(0x18, 3, true, 0x10, 0x16, false, 0),
    kind(0x1e, 4, true, 0x14, 0x1c, false, 0),
    kind(0x20, 3, true, 0x14, 0x1a, true, 0),
    kind(0x2a, 4, true, 0x1a, 0x22, true, 0),
    kind(0x13, 3, false, 0x0a, 0x10, false, 0x12),
    kind(0x17, 4, false, 0x0c, 0x14, false, 0x16),
    kind(0x1b, 3, false, 0x0e, 0x14, true, 0x1a),
    kind(0x23, 4, false, 0x12, 0x1a, true, 0x22),
];

/// Reads the models of a file's list at `o`: a count, then each one's offset from the list.
pub fn read(d: &[u8], o: usize) -> Result<Vec<Vec<Prim>>> {
    let count = word(d, o)?;
    ensure!((1..=64).contains(&count), "{count} models at {o:#x}");
    (0..count).map(|i| model(d, o + word(d, o + 4 + i * 4)?)).collect()
}

fn model(d: &[u8], mut o: usize) -> Result<Vec<Prim>> {
    let mut prims = vec![];
    for k in &KINDS {
        let count = word(d, o)?;
        ensure!(count <= 4096, "{count} primitives at {o:#x}");
        o += 4;
        for _ in 0..count {
            prims.push(record(d, o, k)?);
            o += k.size * 4;
        }
    }
    Ok(prims)
}

fn record(d: &[u8], o: usize, k: &Kind) -> Result<Prim> {
    let vector = |w: usize| -> Result<[i16; 3]> {
        let o = o + w * 4;
        Ok([i16(d, o)?, i16(d, o + 2)?, i16(d, o + 4)?])
    };
    let v = (0..k.corners).map(|i| vector(k.v + i * 2)).collect::<Result<_>>()?;
    let n = (0..k.corners).map(|i| vector(k.n + if k.smooth { i * 2 } else { 0 })).collect::<Result<_>>()?;
    // the packet: a tag, then per corner a colour (the first only, unless smooth), a place and a texture corner
    let step = 2 + usize::from(k.smooth);
    let uv_at = |i: usize| o + 4 * (3 + i * step);
    let [_, _, _, code] = array::<4>(d, o + 4)?;
    let mut p = Prim {
        v,
        n,
        uv: vec![],
        // the game lights a textured face from grey, the texture's own brightness
        rgb: vec![[128; 3]; k.corners],
        tpage: 0,
        clut: 0,
        semi: code & 2 != 0,
        double: false,
        pull: vec![],
    };
    if k.textured {
        p.uv = (0..k.corners).map(|i| array(d, uv_at(i))).collect::<Result<_>>()?;
        p.clut = u16(d, uv_at(0) + 2)?;
        p.tpage = u16(d, uv_at(1) + 2)?;
    } else {
        p.rgb = vec![array(d, o + k.colour * 4)?; k.corners];
    }
    Ok(p)
}
