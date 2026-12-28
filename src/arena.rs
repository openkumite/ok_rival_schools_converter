//! An arena: the floor's repeating pattern of tiles, and the backdrop around it with the signs the game sets on it.
use crate::bytes::{array, i16, u16, word};
use crate::disc::{Files, exe};
use crate::gltf::{Glb, add_backdrop, plain_mesh, unlit};
use crate::pack::Writer;
use crate::pack::set;
use crate::vram::{self, Vram};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

/// By number, from 1: the names the versus screens use, in the files' order.
pub const ARENAS: [&str; 12] = [
    "Justice High, front gate",
    "Pacific High, back gate",
    "Gorin High, gym",
    "Drive-in theater",
    "Taiyo High, rooftop",
    "Riverbed near Gedo High",
    "Taiyo High, athletic field",
    "Gorin High, training camp",
    "Taiyo High, classroom",
    "Gedo High, construction site",
    "Justice High, library",
    "Illusory space",
];

const CELLS: usize = 12;
/// Metres a cell measures, and how often the floor's pattern is laid each way (the game repeats it without end).
const CELL: f32 = 2.048;
const LAID: usize = 5;
const TILE: usize = 32;

/// The backdrop's picture.
struct Backdrop {
    size: (usize, usize),
    px: Vec<u8>,
    /// where the picture begins (pixels), and how far it is lowered
    offset: (usize, i32),
}

impl Backdrop {
    /// The row that meets the floor. The game draws its floor over the picture's black foot, up to the horizon; here
    /// the floor ends, so the picture stands on its edge.
    fn ground(&self) -> f64 {
        let black = |l: &[u8]| l.as_chunks::<4>().0.iter().filter(|p| p.starts_with(&[0; 3])).count() * 8 > self.size.0;
        let foot = self.px.chunks_exact(self.size.0 * 4).rev().take_while(|l| black(l)).count();
        (self.size.1 - foot) as f64
    }
}

pub fn convert(files: &Files, w: &mut Writer, number: usize) -> Result<Value> {
    let name = ARENAS.get(number - 1).context("no such arena")?;
    let id = format!("cst{number:02}");
    let d = files.get(&format!("CST{number:02}.BIZ"))?;
    let mut v = Vram::default();
    v.load(&d, 0x13000)?;
    let mut g = Glb::default();
    g.extras = json!({"name": name});

    let mut entry = json!({"id": id, "name": name});
    if let Some(b) = backdrop(files, &d, &v, number)? {
        let png = vram::png(b.size.0, b.size.1, &b.px)?;
        // straight ahead is the middle of a screen 512 wide
        add_backdrop(&mut g, &png, b.size, b.ground(), (b.offset.0 + 256) as f64);
        set(&mut entry, "backdrop", w.save(format!("textures/arenas/{id}_backdrop.png"), &png)?);
    }
    let triangles = if number == 12 {
        // nothing but pictures that fall through the dark
        petals(&v, &mut g)?
    } else {
        let png = floor(files, &v, &mut g, number)?;
        set(&mut entry, "texture", w.save(format!("textures/arenas/{id}_floor.png"), &png)?);
        (CELLS * LAID).pow(2) * 2
    };
    set(&mut entry, "triangles", triangles);
    set(&mut entry, "file", w.save(format!("models/arenas/{id}.glb"), &g.finish()?)?);
    Ok(entry)
}

fn backdrop(files: &Files, d: &[u8], v: &Vram, number: usize) -> Result<Option<Backdrop>> {
    let at = word(&exe(files, 0x8008_06fc + number * 4, 4)?, 0)?;
    if at == 0 {
        return Ok(None);
    }
    let head = exe(files, at, 8)?;
    let (width, height) = (usize::from(u16(&head, 0)?), usize::from(u16(&head, 2)?));
    let (x0, y0) = (usize::from(u16(&head, 4)?), i32::from(i16(&head, 6)?));
    ensure!(width <= 2048 && height <= 512 && width * height > 0, "a backdrop of {width} x {height}");
    let mut px = [0, 0, 0, 255].repeat(width * height);
    for (y, line) in px.chunks_exact_mut(width * 4).enumerate() {
        for (x, p) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let o = 0x11800 + (y / TILE * (width / TILE) + x / TILE) * 4;
            let (t, clut) = (u16(d, o)?, u16(d, o + 2)?);
            if t != 0 {
                let (u, tv) = (usize::from(t & 0xfc) << 3 & 255, usize::from(t >> 2 & 0xe0));
                show(p, v.texel(t >> 10 & 0x1f, clut, u + x % TILE, tv + y % TILE), false);
            }
        }
    }
    signs(files, v, number, (width, height), (x0, y0), &mut px)?;
    Ok(Some(Backdrop { size: (width, height), px, offset: (x0, y0) }))
}

/// Draws a texel over a pixel; `add`: as light.
fn show(p: &mut [u8], t: u16, add: bool) {
    let c = vram::rgba(t);
    if t != 0 {
        for (p, c) in p.iter_mut().zip(c) {
            *p = if add && t & 0x8000 != 0 { p.saturating_add(c) } else { c };
        }
    }
}

/// The signs and lamps that stand still on the backdrop (objects of kind 37, 0x8005884c). Not converted: the objects
/// that move or blink (docs/FORMATS.md).
fn signs(
    files: &Files,
    v: &Vram,
    number: usize,
    (width, height): (usize, usize),
    (x0, y0): (usize, i32),
    px: &mut [u8],
) -> Result<()> {
    let list = word(&exe(files, 0x8008_2e70 + number * 4, 4)?, 0)?;
    let [count] = array(&exe(files, list, 1)?, 0)?;
    for i in 0..usize::from(count) {
        let [_, kind, which] = array(&exe(files, list + 1 + i * 3, 3)?, 0)?;
        if kind != 37 {
            continue;
        }
        let at = word(&exe(files, 0x8008_278c + usize::from(which) * 4, 4)?, 0)?;
        let n = u16(&exe(files, at, 2)?, 0)?;
        ensure!(n <= 16, "{n} signs");
        for k in 0..usize::from(n) {
            let s = exe(files, at + 2 + k * 20, 20)?;
            let f = |i: usize| u16(&s, i * 2).map(usize::from);
            let (tpage, clut) = ((f(1)? >> 6 | 16) as u16, (f(3)? << 6 | f(2)? >> 4) as u16);
            let (u, tv, w, h, x, y) = (f(4)?, f(5)?, f(6)?, f(7)?, f(8)?, f(9)?);
            for (j, i) in (0..h.min(256)).flat_map(|j| (0..w.min(256)).map(move |i| (j, i))) {
                let row = i32::try_from(y + j)? + y0;
                let to = ((x + i + x0) % width, usize::try_from(row).unwrap_or(usize::MAX));
                if to.1 < height
                    && let Some(p) = px.get_mut((to.1 * width + to.0) * 4..(to.1 * width + to.0 + 1) * 4)
                {
                    show(p, v.texel(tpage, clut, u + i, tv + j), f(0)? != 0);
                }
            }
        }
    }
    Ok(())
}

/// Builds the floor; returns its texture: every (tile, palette) pair it uses, one below the other.
fn floor(files: &Files, v: &Vram, g: &mut Glb, number: usize) -> Result<Vec<u8>> {
    let table = match number {
        2 => 0x8008_0854,
        3 => 0x8008_0974,
        4 => 0x8008_0a94,
        _ => 0x8008_0734,
    };
    let cells = exe(files, table, CELLS * CELLS * 2)?;
    // these four have six palettes a tile, darker with the distance: the nearest
    let step = if matches!(number, 6 | 8 | 10 | 11) { 6 } else { 1 };
    let mut looks: Vec<[u8; 2]> = cells.as_chunks::<2>().0.to_vec();
    looks.sort_unstable();
    looks.dedup();
    const SIDE: usize = 64;
    let mut px = vec![];
    for [tile, pal] in &looks {
        let clut = 0x79c0 | (u16::from(*pal) * step + 0x10) & 0x3f;
        for (y, x) in (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (y, x))) {
            px.extend(vram::rgba(v.texel(27, clut, 192 + x, usize::from(tile & 3) * SIDE + y)));
        }
    }
    let png = vram::png(SIDE, SIDE * looks.len(), &px)?;
    let (mut p, mut uv, mut idx) = (vec![], vec![], vec![]);
    let side = CELLS * LAID;
    for (r, c) in (0..side).flat_map(|r| (0..side).map(move |c| (r, c))) {
        let o = (r % CELLS * CELLS + c % CELLS) * 2;
        let row = looks.iter().position(|l| cells.get(o..o + 2) == Some(l)).unwrap_or(0);
        let base = (p.len() / 3) as u32;
        for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            // the first cell is the far left one
            let place = |n: usize| (n as f32 - side as f32 / 2.) * CELL;
            p.extend([place(c + i), 0., place(r + j)]);
            // (half a texel in: rows are neighbours in the texture)
            let edge = |n: usize| if n == 0 { 0.5 } else { SIDE as f32 - 0.5 };
            uv.extend([
                edge(i) / SIDE as f32,
                (row * SIDE) as f32 / (SIDE * looks.len()) as f32 + edge(j) / (SIDE * looks.len()) as f32,
            ]);
        }
        idx.extend([0, 2, 1, 1, 2, 3].map(|i| base + i));
    }
    let texture = g.texture(&png, "floor");
    plain_mesh(g, "floor", &p, &uv, None, &idx, unlit(texture, "floor", 0));
    Ok(png)
}

/// The last arena: 62 sprites sink from random places around (0x80057d40), each in one of five shapes and ten
/// palettes. Here they hang still, always the same.
fn petals(v: &Vram, g: &mut Glb) -> Result<usize> {
    const SIDE: usize = 64;
    let mut px = vec![];
    for (y, x) in (0..SIDE * 10).flat_map(|y| (0..SIDE * 5).map(move |x| (y, x))) {
        let (shape, clut) = (x / SIDE, 0x7800 | (y / SIDE) as u16);
        px.extend(vram::rgba(v.texel(24, clut, shape % 4 * SIDE + x % SIDE, shape / 4 * SIDE + y % SIDE)));
    }
    let texture = g.texture(&vram::png(SIDE * 5, SIDE * 10, &px)?, "sprites");
    let mut seed = 1u32;
    let mut random = |most: u32| {
        seed = seed.wrapping_mul(0x41c6_4e6d).wrapping_add(0x3039);
        (seed >> 16) % most
    };
    let (mut p, mut uv, mut idx) = (vec![], vec![], vec![]);
    for n in 0..62u32 {
        let (far, up) = (random(0x4000) as f32 / 1000. + 4.096, random(0x8000) as f32 / 1000. - 16.384);
        let (s, c) = libm::sincosf(random(4096) as f32 * std::f32::consts::TAU / 4096.);
        let (shape, palette) = (random(5) as f32, random(10) as f32);
        for (x, y) in [(0., 0.), (1., 0.), (0., 1.), (1., 1.)] {
            let side = (x - 0.5) * 0.768;
            p.extend([far * s + side * c, up + (0.5 - y) * 0.768, -far * c + side * s]);
            uv.extend([(shape + x) / 5., (palette + y) / 10.]);
        }
        idx.extend([0, 2, 1, 1, 2, 3].map(|i| n * 4 + i));
    }
    plain_mesh(g, "sprites", &p, &uv, None, &idx, unlit(texture, "sprites", 2));
    Ok(62 * 2)
}
