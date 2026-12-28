//! The disc's TIM pictures as PNG. Files hold them between other data, so each one is searched for them. 4-bit sheets
//! mix palettes: they are shown once per palette in a grid.
use crate::bytes::{u16, word};
use crate::vram::{self, Rect, Vram};
use crate::{disc::Files, fighter::portrait, pack::Writer};
use anyhow::Result;
use serde_json::json;

/// Where TIMs begin: a header that makes sense, for a picture inside VRAM and the file.
pub fn find(d: &[u8]) -> Vec<usize> {
    let (mut o, mut out) = (0, vec![]);
    while o + 8 <= d.len() {
        match length(d, o) {
            Some(n) => {
                out.push(o);
                o += n;
            }
            None => o += 4,
        }
    }
    out
}

fn length(d: &[u8], o: usize) -> Option<usize> {
    let flags = word(d, o + 4).ok()?;
    if word(d, o).ok()? != 0x10 || flags & !8 > 2 {
        return None;
    }
    let mut p = o + 8;
    for _ in 0..1 + (flags >> 3 & 1) {
        let [x, y, w, h] = [4, 6, 8, 10].map(|i| u16(d, p + i).map_or(0, usize::from));
        let n = 12 + w * h * 2;
        if word(d, p).ok()? != n || w * h == 0 || x + w > 1024 || y + h > 512 || p + n > d.len() {
            return None;
        }
        p += n;
    }
    // the next one is on a multiple of 4
    Some((p - o).next_multiple_of(4))
}

/// The palettes of a 4-bit picture, without those empty or met before.
fn palettes(v: &Vram, c: Rect) -> Vec<usize> {
    let cols = (c.w / 16).max(1);
    let mut seen = vec![];
    let fresh = |&p: &usize| {
        let k: Vec<u16> = (0..16).map(|i| v.at(c.x + p % cols * 16 + i, c.y + p / cols)).collect();
        let fresh = k.iter().any(|&x| x != 0) && !seen.contains(&k);
        seen.push(k);
        fresh
    };
    // (the disc's have 160 at most; a damaged file could ask for thousands)
    (0..(cols * c.h).min(256)).filter(fresh).collect()
}

/// Which list and group of the manifest a file's pictures are in; None: they are converted elsewhere.
fn place(name: &str) -> Option<(&'static str, &'static str)> {
    let fighter = name.strip_prefix("PL").is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()));
    Some(match name {
        _ if name.starts_with("CST") || fighter && !name.ends_with("0.BIZ") => return None,
        _ if fighter => ("effects", "Fighters' effects"),
        _ if name.starts_with("CEFT") => ("effects", "Common effects"),
        _ if name.starts_with("EVTTL") => ("images", "Interface"),
        _ if name.starts_with("EV") => ("story", "Story"),
        _ if name.starts_with("ED") => ("story", "Endings"),
        _ if name.starts_with("ALOAD") => ("images", "Loading screens"),
        _ if name.starts_with("CDD") => ("images", "Names and quotes"),
        _ if name.starts_with("CHGKAO") => ("images", "Faces"),
        _ if ["VS", "VE", "SELP", "PLSEL"].iter().any(|p| name.starts_with(p)) => ("images", "Select and versus"),
        _ => ("images", "Interface"),
    })
}

pub fn convert(files: &Files, w: &mut Writer, name: &str) -> Result<()> {
    let Some((list, group)) = place(name) else { return Ok(()) };
    let d = files.get(name)?;
    let mut v = Vram::default();
    let stem = name.split('.').next().unwrap_or(name).to_lowercase();
    let found = find(&d);
    for (n, &o) in found.iter().enumerate() {
        // a fighter's file: 0 is its body, already a model's texture, and the faces have its colours (fighter.rs)
        if list == "effects" && group.starts_with('F') && o != 0x5800 {
            continue;
        }
        let (mut t, _) = v.load(&d, o)?;
        if name == "CHGKAO.BIZ" {
            // two for each fighter: they lean in from the left and the right
            let (colours, clut) = portrait(files, n / 2 + 1)?;
            v = colours;
            v.load(&d, o)?;
            t.clut = Some(clut);
        }
        let Some(im) = t.image else { continue };
        let pals = match (t.depth, t.clut) {
            (0, Some(c)) => palettes(&v, c),
            _ => vec![0],
        };
        let tiles: Vec<_> = pals.iter().map(|&p| v.image(t.depth, im, t.clut, p)).collect();
        let Some(&(tw, th, _)) = tiles.first().filter(|t| t.0 * t.1 > 0) else { continue };
        let cols = (1..tiles.len()).find(|c| c * c * tw >= tiles.len() * th).unwrap_or(tiles.len());
        let mut px = vec![];
        for row in tiles.chunks(cols) {
            for y in 0..th {
                for col in 0..cols {
                    let line = row.get(col).and_then(|t| t.2.get(y * tw * 4..(y + 1) * tw * 4));
                    px.extend_from_slice(line.unwrap_or(&vec![0; tw * 4]));
                }
            }
        }
        let id = if found.len() > 1 { format!("{stem}_{n:02}") } else { stem.clone() };
        let png = vram::png(tw * cols, th * tiles.len().div_ceil(cols), &px)?;
        let file = w.save(format!("textures/{list}/{id}.png"), &png)?;
        w.add(
            list,
            json!({"file": file, "name": id, "group": group, "size": [tw, th], "palettes": tiles.len(), "source": name}),
        );
    }
    Ok(())
}

#[test]
fn finds_pictures() {
    let mut d = vec![0u8; 8];
    for v in [0x10u32, 2, 12 + 8, 0, 2 << 16 | 2, 0, 0] {
        d.extend(v.to_le_bytes());
    }
    assert_eq!(find(&d), [8]);
    d.pop();
    assert_eq!(find(&d), [0usize; 0]);
}
