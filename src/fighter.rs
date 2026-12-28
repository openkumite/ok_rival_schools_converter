//! A fighter: the skeleton, its models and costumes, and every clip of its own, common and team-up banks.
use crate::anim::{self, BONES, Clip, Pose};
use crate::bytes::{array, i16, u16};
use crate::disc::{Files, Image};
use crate::gltf::{Atlas, Glb, Skins, Track, add_clip};
use crate::math::{V3, euler, position, quaternion};
use crate::model::{self, Prim};
use crate::moves::{self, Moves};
use crate::pack::Writer;
use crate::pack::set;
use crate::soft;
use crate::vram::{self, Rect, Vram};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// By number, from 1 (0x8007f090). The last four wear other clothes and share a voice with 3, 5, 8 and 14.
pub const FIGHTERS: [&str; 24] = [
    "Kyosuke",
    "Batsu",
    "Hinata",
    "Shoma",
    "Natsu",
    "Roberto",
    "Roy",
    "Tiffany",
    "Boman",
    "Edge",
    "Akira",
    "Gan",
    "Hideo",
    "Kyoko",
    "Raizo",
    "Hyo",
    "Akira (without helmet)",
    "Sakura",
    "Daigo",
    "Hayato",
    "Hinata (alternate)",
    "Natsu (alternate)",
    "Tiffany (alternate)",
    "Kyoko (alternate)",
];
/// Whose sounds a fighter uses (0x8007f090).
pub fn voice(number: usize) -> usize {
    match number {
        21 => 3,
        22 => 5,
        23 => 8,
        24 => 14,
        n => n,
    }
}

/// Where the first player's file is loaded, and the partner's.
const BASE: usize = 0x800c_e000;
const PARTNER_BASE: usize = 0x8014_c000;
/// Costume colours: rows of 512 from here.
const CLUT_ROW: usize = 496;
const COSTUMES: usize = 4;
/// The node of the first bone, after `travel` and `hip`.
const FIRST: usize = 2;
/// Game ticks a second.
pub const TICKS: f32 = 60.;

pub struct Skeleton {
    offsets: Vec<[i16; 3]>,
    parents: Vec<Option<usize>>,
}

fn skeleton(f: &Image) -> Result<Skeleton> {
    let o = f.need(0x37008)?;
    let (offsets, tree) = (f.need(o)?, f.need(o + 4)?);
    let count = usize::from(u16(&f.data, o + 8)?);
    // the clips move the first 15; the rest is hair and cloth that swings
    ensure!((BONES..=32).contains(&count), "{count} bones");
    let d = &f.data;
    let mut s = Skeleton { offsets: vec![], parents: vec![None; count] };
    for i in 0..count {
        s.offsets.push([i16(d, offsets + i * 6)?, i16(d, offsets + i * 6 + 2)?, i16(d, offsets + i * 6 + 4)?]);
    }
    // record 0 holds the root's children, record k those of bone k - 1
    for k in 0..=count {
        let [children, ids @ ..] = array::<8>(d, tree + k * 8)?;
        // (one file counts children it no longer has: zeros)
        for &id in ids.iter().take(children.into()).filter(|&&id| id != 0 || k == 0) {
            let p = s.parents.get_mut(usize::from(id)).with_context(|| format!("no bone {id}"))?;
            *p = k.checked_sub(1);
        }
    }
    // a parent comes first, so there is no circle
    ensure!(
        s.parents.iter().enumerate().all(|(i, p)| p.is_none_or(|p| p < i)),
        "the skeleton's bones are out of order"
    );
    Ok(s)
}

/// The bone an extra model stands in for (an open hand, a face): the one whose model has the nearest bounds.
fn replaces(extra: &[Prim], bones: &[Vec<Prim>]) -> usize {
    let bounds = |m: &[Prim]| {
        let mut b = [[i32::MAX, i32::MIN]; 3];
        for v in m.iter().flat_map(|p| &p.v) {
            for ([lo, hi], &c) in b.iter_mut().zip(v) {
                (*lo, *hi) = ((*lo).min(c.into()), (*hi).max(c.into()));
            }
        }
        b
    };
    let e = bounds(extra);
    let far = |b: &Vec<Prim>| {
        let b = bounds(b);
        e.as_flattened().iter().zip(b.as_flattened()).map(|(x, y)| i64::from(*x).abs_diff((*y).into())).sum::<u64>()
    };
    (0..bones.len()).min_by_key(|&i| bones.get(i).map_or(u64::MAX, far)).unwrap_or(0)
}

/// The pictures a fighter's file holds, by costume: VRAM as the game fills it for the first player.
fn costumes(files: &Files, number: usize) -> Result<Vec<Vram>> {
    let d = files.get(&format!("PL{number:02}0.BIZ"))?;
    let mut v = Vram::default();
    v.load(&d, 0)?;
    v.load(&d, 0x5800)?;
    let row = |i| {
        let mut v = v.clone();
        v.copy(Rect { x: 0, y: CLUT_ROW + i, w: 512, h: 1 }, (0, CLUT_ROW));
        v
    };
    Ok((0..COSTUMES).map(row).collect())
}

pub fn convert(files: &Files, w: &mut Writer, number: usize) -> Result<Value> {
    let name = FIGHTERS.get(number - 1).context("no such fighter")?;
    let id = format!("pl{number:02}");
    let f = Image { data: files.get(&format!("PL{number:02}1.BIZ"))?, base: BASE };
    let team = Image { data: files.get(&format!("PL{number:02}3.BIZ"))?, base: PARTNER_BASE };
    let models = model::read(&f.data, 0x24000)?;
    let skeleton = skeleton(&f)?;
    let count = skeleton.offsets.len();
    let (bones, extras) = models.split_at_checked(count).with_context(|| format!("{} models", models.len()))?;
    let vrams = costumes(files, number)?;

    let mut g = Glb::default();
    // where the bones are when none is turned (a parent comes before its children)
    let mut rest: Vec<V3> = vec![];
    for (o, p) in skeleton.offsets.iter().zip(&skeleton.parents) {
        let [x, y, z] = p.and_then(|p| rest.get(p).copied()).unwrap_or_default();
        rest.push([x + f64::from(o[0]), y + f64::from(o[1]), z + f64::from(o[2])]);
    }
    let soft = soft::parts(&f, number, &rest)?;
    let atlas = Atlas::new(models.iter().flatten().chain(&soft))?;
    let mut skins = Skins::new(&mut g, &atlas, &vrams)?;
    g.variants = (1..=COSTUMES).map(|i| json!({"name": format!("Costume {i}")})).collect();
    // what the fighter moves over the floor; both halves of the body hang on the hip
    g.nodes.push(json!({"name": "travel", "children": [1]}));
    g.nodes.push(json!({"name": "hip"}));
    for (i, (m, o)) in bones.iter().zip(&skeleton.offsets).enumerate() {
        let mut n = json!({"name": format!("bone_{i:02}"), "translation": position(o.map(f64::from))});
        if let Some(mesh) = skins.mesh(&mut g, &atlas, m, &format!("bone_{i:02}")) {
            set(&mut n, "mesh", mesh);
        }
        g.nodes.push(n);
    }
    let mut children = vec![vec![]; count + FIRST];
    for (i, p) in skeleton.parents.iter().enumerate() {
        if let Some(l) = children.get_mut(p.map_or(FIRST - 1, |p| p + FIRST)) {
            l.push(i + FIRST);
        }
    }
    for (i, m) in extras.iter().enumerate() {
        let bone = replaces(m, bones);
        if let Some(mesh) = skins.mesh(&mut g, &atlas, m, &format!("extra_{i}")) {
            // hidden until asked for
            g.nodes.push(json!({"name": format!("extra_{i}"), "mesh": mesh, "scale": [0, 0, 0],
                "extras": {"replaces": format!("bone_{bone:02}")}}));
            if let Some(l) = children.get_mut(bone + FIRST) {
                l.push(g.nodes.len() - 1);
            }
        }
    }
    if let Some(mesh) = skins.mesh(&mut g, &atlas, &soft, "soft") {
        g.nodes.push(json!({"name": "soft", "mesh": mesh}));
        let rest: Vec<_> = rest.iter().map(|&v| position(v)).collect();
        g.skin(g.nodes.len() - 1, FIRST, &rest);
    }
    for (n, l) in g.nodes.iter_mut().zip(children) {
        if !l.is_empty() {
            n.as_object_mut().context("a node")?.insert("children".into(), l.into());
        }
    }

    let mut moves = Moves::read(files, &f, &f)?;
    moves.append(Moves::read(files, &team, &f)?);
    let common = files.get("COMMOT.BIZ")?;
    let (mut clips, mut names) = (vec![], BTreeMap::new());
    let banks = [("common", common.as_slice()), ("own", part(&f, 0xc000)?), ("team", part(&team, 0x4000)?)];
    for (bank, d) in banks {
        for c in anim::read(d).with_context(|| format!("the {bank} clips"))? {
            for id in &c.ids {
                names.insert(format!("{bank}_{id:03}"), clip_name(bank, &c));
            }
            clips.push(write_clip(&mut g, bank, &c, &moves));
        }
    }
    let triangles: usize = bones.iter().flatten().chain(&soft).map(|p| p.v.len() - 2).sum();
    let glb = g.finish()?;
    let file = w.save(format!("models/fighters/{id}.glb"), &glb)?;
    let mut textures = vec![];
    for (i, v) in vrams.iter().enumerate() {
        textures.push(w.save(format!("textures/fighters/{id}_{}.png", i + 1), &atlas.png(v)?)?);
    }
    // its portraits by the life bar, 32 x 40, for the left and the right side
    let data = files.get(&format!("PL{number:02}0.BIZ"))?;
    let mut faces = vec![];
    for (i, o) in [0xe000, 0xe800].into_iter().enumerate() {
        let (mut v, clut) = portrait(files, number)?;
        let Ok((t, _)) = v.load(&data, o) else { continue };
        let Some(im) = t.image else { continue };
        let (iw, ih, px) = v.image(t.depth, im, Some(clut), 0);
        faces.push(w.save(format!("textures/fighters/{id}_face{}.png", i + 1), &vram::png(iw, ih, &px)?)?);
    }
    Ok(json!({"id": id, "name": name, "file": file, "triangles": triangles, "parts": count, "extras": extras.len(),
        "costumes": COSTUMES, "textures": textures, "faces": faces, "voice": format!("pl{:02}", voice(number)),
        "clips": clips, "hurt": moves::hurt(files, &f)?, "defence": moves::defence(files, number)?, "moves": moves.json(&names)}))
}

/// The colours of a portrait: one of the palettes that come with the common effects. 25 and 26 are no fighters, they
/// have a face in CHGKAO only. (The last eight were matched by eye.)
pub fn portrait(files: &Files, number: usize) -> Result<(Vram, Rect)> {
    let mut v = Vram::default();
    v.load(&files.get("CEFT1.BIZ")?, 0x10800)?;
    let n = match number.checked_sub(19) {
        None => 15 + number,
        Some(i) => *[37, 36, 42, 44, 41, 43, 40, 39].get(i).context("no such portrait")?,
    };
    Ok((v, Rect { x: n % 32 * 16, y: 500 + n / 32, w: 16, h: 1 }))
}

fn part(f: &Image, o: usize) -> Result<&[u8]> {
    f.data.get(o..).context("the file is cut short")
}

/// Poses between two keys whose turns are far apart: the game adds angles, a player turns the short way.
fn between(keys: &[(u32, Pose)]) -> Vec<(f32, Pose)> {
    let Some(&(first, start)) = keys.first() else { return vec![] };
    let mut out = vec![(first as f32, start)];
    for ((t0, a), (t1, b)) in keys.iter().zip(keys.iter().skip(1)) {
        let most = a.turn.as_flattened().iter().zip(b.turn.as_flattened()).map(|(x, y)| x.abs_diff(*y)).max();
        let steps = (most.unwrap_or(0) / 300 + 1).min((t1 - t0).max(1)).cast_signed();
        for s in 1..=steps {
            let mix = |x: i32, y: i32| x + (y - x) * s / steps;
            let mut p = *b;
            p.travel.iter_mut().zip(a.travel).for_each(|(y, x)| *y = mix(x, *y));
            p.root.iter_mut().zip(a.root).for_each(|(y, x)| *y = mix(x, *y));
            p.turn.as_flattened_mut().iter_mut().zip(a.turn.as_flattened()).for_each(|(y, x)| *y = mix(*x, *y));
            out.push((*t0 as f32 + (t1 - t0) as f32 * s as f32 / steps as f32, p));
        }
    }
    out
}

fn clip_name(bank: &str, c: &Clip) -> String {
    format!("{bank}_{:03}", c.ids.first().unwrap_or(&0))
}

fn write_clip(g: &mut Glb, bank: &str, c: &Clip, moves: &Moves) -> Value {
    let keys = between(&c.keys);
    let times: Vec<f32> = keys.iter().map(|k| k.0 / TICKS).collect();
    let mut tracks = vec![(0, Track::Moves(keys.iter().map(|k| position(k.1.travel.map(f64::from))).collect()))];
    tracks.push((1, Track::Moves(keys.iter().map(|k| position(k.1.root.map(f64::from))).collect())));
    for b in 0..BONES {
        let turn = |p: &Pose| quaternion(&euler(p.turn.get(b).copied().unwrap_or_default()));
        tracks.push((b + FIRST, Track::Turns(keys.iter().map(|k| turn(&k.1)).collect())));
    }
    let id = c.ids.first().copied().unwrap_or(0);
    let name = clip_name(bank, c);
    let ticks = c.keys.last().map_or(0, |k| k.0);
    let hits = moves.hits(bank, &c.ids);
    let then = c.then.map(|t| format!("{bank}_{t:03}"));
    // the top bit marks a sound of the fighter's own bank
    let sounds: Vec<_> = c.events.iter().filter(|e| e.1 & 0x80 != 0).map(|e| [e.0, u32::from(e.1 & 63)]).collect();
    let other: Vec<_> = c.events.iter().filter(|e| e.1 & 0x80 == 0).map(|e| [e.0, e.1.into()]).collect();
    let mut extras = json!({"ticks": ticks, "ids": c.ids, "then": then, "sounds": sounds, "events": other});
    if !hits.is_empty() {
        set(&mut extras, "hits", hits);
    }
    add_clip(g, &name, &times, tracks, extras);
    json!({"name": name, "ticks": ticks, "label": moves.label(bank, &c.ids), "loops": c.then == Some(id)})
}
