//! The pack made from the player's disc:
//!
//! ```text
//! manifest.json              {"pack": "rival_schools", "format", "source", "fingerprint", ...}, written last
//! models/fighters/<id>.glb   a fighter: its skeleton, every move as a clip, its costumes as material variants
//! models/arenas/<id>.glb     an arena: its floor and its backdrop
//! textures/                  PNG: the models' textures, the backdrops, and the disc's pictures
//! sounds/<bank>/<id>.wav     the sound effects and the voices of a fight
//! music/<name>.flac          the streamed music; music/tunes/<n>.flac: the story's sequences, rendered
//! voices/<name>.flac         the story's and the endings' speech
//! movies/<name>.avi, .flac   a movie's pictures (Motion-JPEG) and sound
//! ```
//!
//! The manifest's lists (a `file` is a path in the pack, `source` a file of the disc, `ticks` are 1/60 s):
//! - `fighters` [{id, name, file, triangles, parts, extras, costumes, textures, faces, voice, clips [{name, ticks, label,
//!   loops}], hurt, defence, moves}]: `voice` is the bank of its sounds; `hurt`, `defence` and `moves`: docs/FORMATS.md;
//! - `arenas` [{id, name, file, triangles, texture, backdrop}];
//! - `effects`, `images` and `story` [{file, name, group, size, palettes, source}]: a sheet of several palettes is shown
//!   in all of them, in a grid;
//! - `sounds` [{bank, name, items [{file, id, seconds}], ids}]: `ids` gives the file for a number of the game's table;
//! - `tunes` [{file, name, group, seconds, loop, used}]: `loop` is the part that repeats, in seconds, `used` the scenes
//!   ([file, place]) with it;
//! - `music` and `voices` [{file, name, group, seconds, at}]: `at` is the stream and its channel;
//! - `movies` [{file, sound, name, fps, seconds}].
//!
//! The fingerprint (FNV-1a 64 of every file's path and bytes, in the order of the conversion) names the conversion.

use crate::disc::{Files, PRODUCT};
use crate::{arena, audio, fighter, interface, pictures};
use anyhow::{Context, Result, anyhow};
use ok_converter_common::disc::Disc;
use ok_converter_common::io::{Ctx, Vfs};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const KIND: &str = "rival_schools";
/// The pack's layout and content version: raised when a pack made before has to be made again.
pub const FORMAT: i64 = 1;
/// The manifest's lists.
pub const LISTS: [&str; 11] =
    ["fighters", "arenas", "effects", "images", "interface", "sounds", "tunes", "music", "voices", "movies", "story"];

/// The manifest of a finished pack of this game (of any format).
pub fn manifest(fs: &dyn Vfs) -> Option<Value> {
    let manifest: Value = serde_json::from_slice(&fs.read("manifest.json").ok()?).ok()?;
    (manifest.get("pack")? == KIND).then_some(manifest)
}

/// Converts the disc into a pack in `ctx.out`, emptied first. Returns the manifest. The output does not depend on
/// `ctx.jobs`; with 1 no thread is started.
pub fn convert(ctx: &Ctx, disc: &Disc) -> Result<Value> {
    let files = &Files::open(disc)?;
    ctx.log(&format!("[rival_schools] {}: {} files", disc.image, files.names().count()));
    ctx.out.remove_all("")?;

    let (banks, tunes) = (audio::sources(files), audio::tunes(files)?);
    let mut jobs: Vec<Job> = vec![];
    for n in 1..=fighter::FIGHTERS.len() {
        jobs.push(Box::new(move |w| {
            let f = fighter::convert(files, w, n).with_context(|| format!("fighter {n}"))?;
            w.add("fighters", f);
            Ok(())
        }));
    }

    for n in 1..=arena::ARENAS.len() {
        jobs.push(Box::new(move |w| {
            let a = arena::convert(files, w, n).with_context(|| format!("arena {n}"))?;
            w.add("arenas", a);
            Ok(())
        }));
    }
    jobs.push(Box::new(move |w| interface::convert(files, w).context("the interface")));
    for name in files.names() {
        jobs.push(Box::new(move |w| pictures::convert(files, w, name).with_context(|| name.to_string())));
    }
    for s in &banks {
        jobs.push(Box::new(move |w| audio::sounds(files, w, s).with_context(|| format!("sounds of {}", s.id))));
    }
    for (n, t) in tunes.iter().enumerate() {
        jobs.push(Box::new(move |w| audio::tune(files, w, n + 1, t).with_context(|| format!("tune {}", n + 1))));
    }
    for name in files.streams() {
        let convert = if name.ends_with(".STR") { audio::movie } else { audio::stream };
        jobs.push(Box::new(move |w| convert(files, w, name).with_context(|| name.clone())));
    }

    let mut fingerprint = FNV;
    let mut lists: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    for w in run(ctx, &jobs)? {
        fingerprint = w.files.iter().fold(fingerprint, |h, f| fnv(h, &f.to_le_bytes()));
        w.entries.into_iter().for_each(|(list, entry)| lists.entry(list).or_default().push(entry));
    }
    let mut manifest = Map::new();
    manifest.insert("pack".into(), KIND.into());
    manifest.insert("format".into(), FORMAT.into());
    manifest.insert("source".into(), PRODUCT.into());
    manifest.insert("fingerprint".into(), format!("{fingerprint:016x}").into());
    for list in LISTS {
        manifest.insert(list.into(), lists.remove(list).unwrap_or_default().into());
    }
    let manifest = Value::Object(manifest);
    ctx.out.write("manifest.json", &serde_json::to_vec(&manifest)?)?;
    ctx.log(&format!("[rival_schools] {} fighters, {fingerprint:016x}", fighter::FIGHTERS.len()));
    Ok(manifest)
}

type Job<'a> = Box<dyn Fn(&mut Writer) -> Result<()> + Sync + 'a>;

/// Writes a job's files and keeps its entries of the manifest.
pub struct Writer<'a> {
    out: &'a dyn Vfs,
    /// Each written file's hash, its path's first.
    files: Vec<u64>,
    entries: Vec<(&'static str, Value)>,
}

impl<'a> Writer<'a> {
    pub fn new(out: &'a dyn Vfs) -> Writer<'a> {
        Writer { out, files: vec![], entries: vec![] }
    }

    /// Writes a file and returns its path.
    pub fn save(&mut self, path: String, data: &[u8]) -> Result<String> {
        self.out.write(&path, data)?;
        self.files.push(fnv(fnv(FNV, path.as_bytes()), data));
        Ok(path)
    }

    /// Adds an entry to a list of the manifest.
    pub fn add(&mut self, list: &'static str, entry: Value) {
        self.entries.push((list, entry));
    }
}

/// Puts a value in a JSON object.
pub fn set(object: &mut Value, key: &str, value: impl Into<Value>) {
    if let Some(o) = object.as_object_mut() {
        o.insert(key.into(), value.into());
    }
}

/// Runs the jobs on `ctx.jobs` threads; what they made, in the jobs' order.
fn run<'a>(ctx: &Ctx<'a>, jobs: &[Job]) -> Result<Vec<Writer<'a>>> {
    let (next, out) = (AtomicUsize::new(0), ctx.out);
    let work = || -> Result<Vec<(usize, Writer<'a>)>> {
        let mut done = vec![];
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(job) = jobs.get(i) else { return Ok(done) };
            let mut w = Writer::new(out);
            // the first failure leaves the other threads nothing to start
            job(&mut w).inspect_err(|_| next.store(jobs.len(), Ordering::Relaxed))?;
            done.push((i, w));
        }
    };
    let mut done = if ctx.jobs <= 1 {
        work()?
    } else {
        std::thread::scope(|s| {
            let threads: Vec<_> = (0..ctx.jobs.min(jobs.len())).map(|_| s.spawn(work)).collect();
            let joined = threads.into_iter().map(|t| t.join().map_err(|_| anyhow!("a conversion thread panicked"))?);
            joined.collect::<Result<Vec<_>>>()
        })?
        .into_iter()
        .flatten()
        .collect()
    };
    done.sort_by_key(|(i, _)| *i);
    Ok(done.into_iter().map(|(_, w)| w).collect())
}

const FNV: u64 = 0xcbf2_9ce4_8422_2325;

fn fnv(hash: u64, b: &[u8]) -> u64 {
    b.iter().fold(hash, |h, &c| (h ^ c as u64).wrapping_mul(0x0100_0000_01b3))
}
