//! Minimal GLB writer, and the step from GPU primitives to meshes with one packed texture.
#![allow(clippy::indexing_slicing)] // the arrays this module makes, and `Value` objects
use crate::math::{M3, V3, position};
use crate::{
    model::Prim,
    vram::{self, Rect, Vram},
};
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

#[derive(Default)]
pub struct Glb {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    pub nodes: Vec<Value>,
    pub meshes: Vec<Value>,
    pub materials: Vec<Value>,
    skins: Vec<Value>,
    textures: Vec<Value>,
    images: Vec<Value>,
    pub animations: Vec<Value>,
    pub variants: Vec<Value>,
    pub extras: Value,
}

impl Glb {
    fn view(&mut self, d: &[u8], target: Option<u32>) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let mut v = json!({"buffer": 0, "byteOffset": self.bin.len(), "byteLength": d.len()});
        if let Some(t) = target {
            v["target"] = t.into();
        }
        self.bin.extend_from_slice(d);
        self.views.push(v);
        self.views.len() - 1
    }
    fn push_accessor(&mut self, a: Value) -> usize {
        self.accessors.push(a);
        self.accessors.len() - 1
    }
    fn floats(&mut self, v: &[f32], kind: &str, n: usize, target: Option<u32>) -> usize {
        let d: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        let b = self.view(&d, target);
        let mut a = json!({"bufferView": b, "componentType": 5126, "count": v.len() / n, "type": kind});
        if target.is_some() && kind == "VEC3" {
            let ext = |f: fn(f32, f32) -> f32, s: f32| {
                (0..n).map(|c| v.iter().skip(c).step_by(n).copied().fold(s, f)).collect::<Vec<_>>()
            };
            a["min"] = json!(ext(f32::min, f32::MAX));
            a["max"] = json!(ext(f32::max, f32::MIN));
        }
        self.push_accessor(a)
    }
    pub fn texture(&mut self, png: &[u8], name: &str) -> usize {
        let b = self.view(png, None);
        self.images.push(json!({"bufferView": b, "mimeType": "image/png", "name": name}));
        self.textures.push(json!({"source": self.images.len() - 1, "sampler": 0}));
        self.textures.len() - 1
    }

    /// Skins a node's mesh to the nodes from `first` on; `rest`: where each one is in the mesh, and how it is turned.
    pub fn skin(&mut self, node: usize, first: usize, rest: &[(V3, M3)]) {
        let back = |(at, [x, y, z]): &(V3, M3)| {
            // (by columns; a turn's inverse is its rows)
            let far = [0, 1, 2].map(|i| -[x, y, z].iter().zip(at).map(|(r, a)| r[i] * a).sum::<f64>());
            let row = |[a, b, c]: V3, w: f64| [a, b, c, w].map(|v| v as f32);
            [row(*x, 0.), row(*y, 0.), row(*z, 0.), row(far, 1.)].into_iter().flatten()
        };
        let m = self.floats(&rest.iter().flat_map(back).collect::<Vec<_>>(), "MAT4", 16, None);
        let joints: Vec<usize> = (first..first + rest.len()).collect();
        self.skins.push(json!({"joints": joints, "inverseBindMatrices": m}));
        self.nodes[node]["skin"] = (self.skins.len() - 1).into();
    }

    pub fn finish(self) -> Result<Vec<u8>> {
        let children: std::collections::HashSet<u64> =
            self.nodes.iter().filter_map(|n| n["children"].as_array()).flatten().filter_map(Value::as_u64).collect();
        let roots: Vec<usize> = (0..self.nodes.len()).filter(|&i| !children.contains(&(i as u64))).collect();
        let mut used = vec!["KHR_materials_unlit"];
        if !self.variants.is_empty() {
            used.push("KHR_materials_variants");
        }
        let mut j = json!({
            "asset": {"version": "2.0", "generator": "ok_rival_schools_converter"},
            "extensionsUsed": used,
            "scene": 0, "scenes": [{"nodes": roots, "extras": self.extras}],
            "nodes": self.nodes, "meshes": self.meshes, "materials": self.materials,
            "samplers": [
                {"magFilter": 9728, "minFilter": 9728, "wrapS": 33071, "wrapT": 33071},
                {"magFilter": 9728, "minFilter": 9728, "wrapS": 10497, "wrapT": 33071},
            ],
            "textures": self.textures, "images": self.images,
            "accessors": self.accessors, "bufferViews": self.views, "buffers": [{"byteLength": self.bin.len()}],
        });
        if !self.skins.is_empty() {
            j["skins"] = self.skins.into();
        }
        if !self.animations.is_empty() {
            j["animations"] = self.animations.into();
        }
        if !self.variants.is_empty() {
            j["extensions"] = json!({"KHR_materials_variants": {"variants": self.variants}});
        }
        let mut js = serde_json::to_vec(&j)?;
        js.resize(js.len().next_multiple_of(4), b' ');
        let mut bin = self.bin;
        bin.resize(bin.len().next_multiple_of(4), 0);
        let total = 12 + 8 + js.len() + 8 + bin.len();
        ensure!(total < u32::MAX as usize, "GLB too large");
        let mut out = Vec::with_capacity(total);
        out.extend(b"glTF");
        for w in [2, total as u32, js.len() as u32] {
            out.extend(w.to_le_bytes());
        }
        out.extend(b"JSON");
        out.extend(js);
        out.extend((bin.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(bin);
        Ok(out)
    }
}

/// A cylinder around an arena with its backdrop. The game scrolls 2048 pixels per turn past the camera, so a picture of
/// 1024 repeats twice; `ground`: the picture's row at the floor's height; `ahead`: its column straight ahead.
pub fn add_backdrop(g: &mut Glb, png: &[u8], size: (usize, usize), ground: f64, ahead: f64) {
    const SIDES: usize = 64;
    const RADIUS: f64 = 60.;
    let metres = RADIUS * std::f64::consts::TAU / 2048.;
    let (top, bottom) = (ground * metres, (ground - size.1 as f64) * metres);
    let repeat = 2048. / size.0 as f64;
    let (mut v, mut uv, mut idx) = (vec![], vec![], vec![]);
    for (y, t) in [(top, 0.), (bottom, 1.)] {
        for i in 0..=SIDES {
            let a = i as f64 / SIDES as f64;
            let (s, c) = libm::sincos(a * std::f64::consts::TAU);
            v.extend([(RADIUS * s) as f32, y as f32, (-RADIUS * c) as f32]);
            uv.extend([(a * repeat + ahead / size.0 as f64) as f32, t]);
        }
    }
    let n = SIDES as u32 + 1;
    for i in 0..SIDES as u32 {
        idx.extend([i, n + i, i + 1, i + 1, n + i, n + i + 1]);
    }
    let t = g.texture(png, "backdrop");
    g.textures[t]["sampler"] = 1.into();
    let material = unlit(t, "backdrop", 0);
    plain_mesh(g, "backdrop", &v, &uv, None, &idx, material);
}

const BLENDS: [&str; 5] = ["opaque", "half", "add", "subtract", "add_quarter"];

/// A material that shows its texture as it is; `blend`: 0, or the console's blending mode plus 1.
pub fn unlit(texture: usize, name: &str, blend: usize) -> Value {
    json!({"name": name, "doubleSided": true, "alphaMode": if blend == 0 { "MASK" } else { "BLEND" },
        "extras": {"psxBlend": BLENDS[blend.min(4)]}, "extensions": {"KHR_materials_unlit": {}},
        "pbrMetallicRoughness": {"baseColorTexture": {"index": texture}, "metallicFactor": 0, "roughnessFactor": 1}})
}

/// Adds a mesh with its own node; returns the node.
pub fn plain_mesh(
    g: &mut Glb,
    name: &str,
    v: &[f32],
    uv: &[f32],
    colour: Option<&[f32]>,
    idx: &[u32],
    material: Value,
) -> usize {
    let mut at =
        json!({"POSITION": g.floats(v, "VEC3", 3, Some(34962)), "TEXCOORD_0": g.floats(uv, "VEC2", 2, Some(34962))});
    if let Some(c) = colour {
        at["COLOR_0"] = g.floats(c, "VEC3", 3, Some(34962)).into();
    }
    let d: Vec<u8> = idx.iter().flat_map(|i| i.to_le_bytes()).collect();
    let b = g.view(&d, Some(34963));
    let ia = g.push_accessor(json!({"bufferView": b, "componentType": 5125, "count": idx.len(), "type": "SCALAR"}));
    g.materials.push(material);
    let prim = json!({"attributes": at, "indices": ia, "material": g.materials.len() - 1});
    g.meshes.push(json!({"name": name, "primitives": [prim]}));
    g.nodes.push(json!({"name": name, "mesh": g.meshes.len() - 1}));
    g.nodes.len() - 1
}

/// (texture page, CLUT, semi-transparent)
type Key = (u16, u16, bool);

fn key(p: &Prim) -> Key {
    // colour depth 3 is the same as 2
    (p.tpage & 0x1ff, p.clut, p.semi)
}

type Cell = (Rect, (usize, usize));

/// Packs every texture area the model uses, already colour-converted, into one image.
pub struct Atlas {
    size: (usize, usize),
    /// source rectangle in page texels and its place in the atlas
    rects: BTreeMap<Key, Vec<Cell>>,
}

const PAD: usize = 2;

impl Atlas {
    pub fn new<'a>(prims: impl Iterator<Item = &'a Prim>) -> Result<Atlas> {
        let mut boxes: BTreeMap<Key, Vec<Rect>> = BTreeMap::new();
        for p in prims.filter(|p| !p.uv.is_empty()) {
            let b =
                |c: usize| p.uv.iter().map(|t| usize::from(t[c])).fold((255, 0), |(lo, hi), t| (lo.min(t), hi.max(t)));
            let ((x0, x1), (y0, y1)) = (b(0), b(1));
            let mut r = Rect { x: x0, y: y0, w: x1 - x0 + 1, h: y1 - y0 + 1 };
            let l = boxes.entry(key(p)).or_default();
            // merge until nothing overlaps
            while let Some(i) =
                l.iter().position(|o| r.x < o.x + o.w && o.x < r.x + r.w && r.y < o.y + o.h && o.y < r.y + r.h)
            {
                let o = l.swap_remove(i);
                let (x, y) = (r.x.min(o.x), r.y.min(o.y));
                r = Rect { x, y, w: (r.x + r.w).max(o.x + o.w) - x, h: (r.y + r.h).max(o.y + o.h) - y };
            }
            l.push(r);
        }
        let mut all: Vec<(Key, Rect)> =
            boxes.into_iter().flat_map(|(k, l)| l.into_iter().map(move |r| (k, r))).collect();
        all.sort_by_key(|(k, r)| (std::cmp::Reverse(r.h), *k, r.x, r.y));
        for width in [64, 128, 256, 512, 1024, 2048, 4096] {
            // the first cell stays white for untextured faces
            let (mut x, mut y, mut row) = (8, 0, 8);
            let mut rects: BTreeMap<Key, Vec<_>> = BTreeMap::new();
            let mut fits = true;
            for (k, r) in &all {
                let (w, h) = (r.w + 2 * PAD, r.h + 2 * PAD);
                if x + w > width {
                    (x, y, row) = (0, y + row, 0);
                }
                fits &= w <= width;
                rects.entry(*k).or_default().push((*r, (x + PAD, y + PAD)));
                x += w;
                row = row.max(h);
            }
            let height = (y + row).next_power_of_two();
            if fits && height <= width {
                return Ok(Atlas { size: (width, height), rects });
            }
        }
        bail!("the model uses more texture than fits one image")
    }

    pub fn png(&self, vram: &Vram) -> Result<Vec<u8>> {
        let (w, h) = self.size;
        let mut px = vec![0u8; w * h * 4];
        for y in 0..8 {
            px[y * w * 4..(y * w + 8) * 4].fill(255);
        }
        for (&(tpage, clut, semi), l) in &self.rects {
            for (r, (ax, ay)) in l {
                for y in 0..r.h + 2 * PAD {
                    for x in 0..r.w + 2 * PAD {
                        let u = (r.x + x).saturating_sub(PAD).clamp(r.x, r.x + r.w - 1);
                        let v = (r.y + y).saturating_sub(PAD).clamp(r.y, r.y + r.h - 1);
                        let t = vram.texel(tpage, clut, u, v);
                        let mut c = vram::rgba(t);
                        if semi && t & 0x8000 != 0 && tpage >> 5 & 3 == 0 {
                            c[3] = 128;
                        }
                        let o = ((ay + y - PAD) * w + ax + x - PAD) * 4;
                        px[o..o + 4].copy_from_slice(&c);
                    }
                }
            }
        }
        vram::png(w, h, &px)
    }

    fn uv(&self, p: &Prim, i: usize) -> [f32; 2] {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let Some(&[u, v]) = p.uv.get(i) else { return [4. / w, 4. / h] };
        let (u, v) = (u as usize, v as usize);
        let inside = |(r, _): &&(Rect, _)| (r.x..r.x + r.w).contains(&u) && (r.y..r.y + r.h).contains(&v);
        let Some(hit) = self.rects.get(&key(p)).and_then(|l| l.iter().find(inside)) else { return [0.; 2] };
        [((hit.1.0 + u - hit.0.x) as f32 + 0.5) / w, ((hit.1.1 + v - hit.0.y) as f32 + 0.5) / h]
    }
}

/// Everything that decides which material a face uses.
type Look = (bool, u8, bool);

fn look(p: &Prim) -> Look {
    (p.n.is_empty(), if p.semi { 1 + (p.tpage >> 5 & 3) as u8 } else { 0 }, p.double)
}

/// Turns one model's materials into glTF ones, once per texture set (costume).
pub struct Skins {
    textures: Vec<usize>,
    looks: HashMap<Look, Vec<usize>>,
}

impl Skins {
    pub fn new(g: &mut Glb, atlas: &Atlas, sets: &[Vram]) -> Result<Skins> {
        let textures = sets
            .iter()
            .enumerate()
            .map(|(i, v)| Ok(g.texture(&atlas.png(v)?, &format!("costume_{}", i + 1))))
            .collect::<Result<_>>()?;
        Ok(Skins { textures, looks: HashMap::new() })
    }

    fn materials(&mut self, g: &mut Glb, l: Look) -> Vec<usize> {
        self.looks.entry(l).or_insert_with(|| {
            let blend = BLENDS[l.1 as usize];
            self.textures.iter().enumerate().map(|(i, t)| {
                let mut m = json!({
                    "name": format!("{blend}{}{}_{}", if l.0 { "_unlit" } else { "" }, if l.2 { "_double" } else { "" }, i + 1),
                    "pbrMetallicRoughness": {"baseColorTexture": {"index": t}, "metallicFactor": 0, "roughnessFactor": 1},
                    "doubleSided": l.2,
                    "extras": {"psxBlend": blend},
                });
                if l.1 == 0 {
                    m["alphaMode"] = "MASK".into();
                } else {
                    m["alphaMode"] = "BLEND".into();
                }
                if l.0 {
                    m["extensions"] = json!({"KHR_materials_unlit": {}});
                }
                g.materials.push(m);
                g.materials.len() - 1
            }).collect()
        }).clone()
    }

    pub fn mesh(&mut self, g: &mut Glb, atlas: &Atlas, prims: &[Prim], name: &str) -> Option<usize> {
        let mut groups: BTreeMap<Look, Vec<&Prim>> = BTreeMap::new();
        for p in prims {
            groups.entry(look(p)).or_default().push(p);
        }
        let mut out = vec![];
        for (l, ps) in groups {
            let (mut v, mut n, mut uv, mut col, mut idx) = (vec![], vec![], vec![], vec![], vec![]);
            let (mut bones, mut shares) = (vec![], vec![]);
            for p in ps {
                for [a, b, c] in &p.pull {
                    bones.extend([a.0 as u8, b.0 as u8, c.0 as u8, 0]);
                    shares.extend([a.1, b.1, c.1, 0.]);
                }
                let base = (v.len() / 3) as u32;
                for i in 0..p.v.len() {
                    v.extend(position(p.v[i].map(f64::from)).map(|x| x as f32));
                    if let Some(m) = p.n.get(i) {
                        let f = [m[0] as f32, -m[1] as f32, -m[2] as f32];
                        let len = f.iter().map(|x| x * x).sum::<f32>().sqrt();
                        n.extend(if len > 0. { f.map(|x| x / len) } else { [0., 1., 0.] });
                    }
                    uv.extend(atlas.uv(p, i));
                    // textures are modulated with 128 as 1.0; both sides are gamma encoded
                    let full = if p.uv.is_empty() { 255. } else { 128. };
                    col.extend(p.rgb[i].map(|c| libm::powf(c as f32 / full, 2.2)));
                }
                idx.extend([0, 2, 1].map(|i| base + i));
                if p.v.len() == 4 {
                    idx.extend([1, 2, 3].map(|i| base + i));
                }
            }
            const ARRAY: Option<u32> = Some(34962);
            let mut at = json!({
                "POSITION": g.floats(&v, "VEC3", 3, ARRAY),
                "TEXCOORD_0": g.floats(&uv, "VEC2", 2, ARRAY),
                "COLOR_0": g.floats(&col, "VEC3", 3, ARRAY),
            });
            if !n.is_empty() {
                at["NORMAL"] = g.floats(&n, "VEC3", 3, ARRAY).into();
            }
            if !bones.is_empty() {
                let b = g.view(&bones, ARRAY);
                let a = json!({"bufferView": b, "componentType": 5121, "count": bones.len() / 4, "type": "VEC4"});
                at["JOINTS_0"] = g.push_accessor(a).into();
                at["WEIGHTS_0"] = g.floats(&shares, "VEC4", 4, ARRAY).into();
            }
            let d: Vec<u8> = idx.iter().flat_map(|i| i.to_le_bytes()).collect();
            let b = g.view(&d, Some(34963));
            let ia =
                g.push_accessor(json!({"bufferView": b, "componentType": 5125, "count": idx.len(), "type": "SCALAR"}));
            let mats = self.materials(g, l);
            let mut prim = json!({"attributes": at, "indices": ia, "material": mats[0]});
            if mats.len() > 1 {
                let maps: Vec<Value> =
                    mats.iter().enumerate().map(|(i, m)| json!({"material": m, "variants": [i]})).collect();
                prim["extensions"] = json!({"KHR_materials_variants": {"mappings": maps}});
            }
            out.push(prim);
        }
        if out.is_empty() {
            return None;
        }
        g.meshes.push(json!({"name": name, "primitives": out}));
        Some(g.meshes.len() - 1)
    }
}

/// Transform of one node over a clip, one per time.
pub enum Track {
    Moves(Vec<[f64; 3]>),
    Turns(Vec<[f64; 4]>),
}

/// Adds an animation with keys at `times` (seconds); channels equal to the node's rest transform are left out.
pub fn add_clip(g: &mut Glb, name: &str, times: &[f32], tracks: Vec<(usize, Track)>, extras: Value) {
    let mut data: Vec<u8> = vec![];
    let mut acc: Vec<Value> = vec![];
    let (first, view) = (g.accessors.len(), g.views.len());
    let mut put = |bytes: Vec<u8>, comp: u32, kind: &str, count: usize| {
        data.resize(data.len().next_multiple_of(4), 0);
        let mut a =
            json!({"bufferView": view, "byteOffset": data.len(), "componentType": comp, "count": count, "type": kind});
        if comp == 5122 {
            a["normalized"] = true.into();
        }
        if kind == "SCALAR" {
            a["min"] = json!([times[0]]);
            a["max"] = json!([times[count - 1]]);
        }
        data.extend(bytes);
        acc.push(a);
        first + acc.len() - 1
    };
    let scalar = |n: usize| times[..n].iter().flat_map(|t| t.to_le_bytes()).collect::<Vec<u8>>();
    let time = put(scalar(times.len()), 5126, "SCALAR", times.len());
    let mut once = None;
    let (mut samplers, mut channels) = (vec![], vec![]);
    let near = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4);
    for (node, track) in tracks {
        let (path, keys): (_, Vec<Vec<f64>>) = match track {
            Track::Moves(k) => ("translation", k.iter().map(|k| k.to_vec()).collect()),
            Track::Turns(mut q) => {
                for i in 1..q.len() {
                    // the near one of the two quaternions of a turn
                    if q[i].iter().zip(q[i - 1]).map(|(a, b)| a * b).sum::<f64>() < 0. {
                        q[i] = q[i].map(|x| -x);
                    }
                }
                ("rotation", q.iter().map(|k| k.to_vec()).collect())
            }
        };
        let still = keys.iter().all(|k| near(k, &keys[0]));
        let rest: Vec<f64> = match g.nodes[node][path].as_array() {
            Some(a) => a.iter().filter_map(Value::as_f64).collect(),
            None if path == "rotation" => vec![0., 0., 0., 1.],
            None => vec![0.; 3],
        };
        if still && near(&keys[0], &rest) {
            continue;
        }
        let keys = if still { &keys[..1] } else { &keys[..] };
        let input = if still { *once.get_or_insert_with(|| put(scalar(1), 5126, "SCALAR", 1)) } else { time };
        let values = keys.iter().flatten();
        let output = if path == "rotation" {
            let d = values.flat_map(|x| ((x * 32767.).round() as i16).to_le_bytes()).collect();
            put(d, 5122, "VEC4", keys.len())
        } else {
            put(values.flat_map(|&x| (x as f32).to_le_bytes()).collect(), 5126, "VEC3", keys.len())
        };
        samplers.push(json!({"input": input, "output": output, "interpolation": "LINEAR"}));
        channels.push(json!({"sampler": samplers.len() - 1, "target": {"node": node, "path": path}}));
    }
    if channels.is_empty() {
        // a clip that only holds the rest pose still needs a channel
        let zero = put([0f32, 0., 0.].iter().flat_map(|x| x.to_le_bytes()).collect(), 5126, "VEC3", 1);
        let input = *once.get_or_insert_with(|| put(scalar(1), 5126, "SCALAR", 1));
        samplers.push(json!({"input": input, "output": zero}));
        channels.push(json!({"sampler": 0, "target": {"node": 0, "path": "translation"}}));
    }
    g.view(&data, None);
    g.accessors.extend(acc);
    g.animations.push(json!({"name": name, "samplers": samplers, "channels": channels, "extras": extras}));
}
