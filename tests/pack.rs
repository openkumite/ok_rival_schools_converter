//! The pack end to end. Without the disc: a disc of another game gives an error and leaves the output as it was. With it
//! (`RIVAL_SCHOOLS_DISC`: the image, in any format the converter reads): what it holds, every file the manifest names, the
//! same bytes with any number of threads, and its files cut short or changed never a panic.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use ok_converter_common::disc::{Disc, Folder};
use ok_converter_common::io::{Ctx, DiscFile, Entry, ReadSeek, Vfs};
use ok_rival_schools_converter::{arena, audio, disc::EXE, disc::Files, fighter, interface, pack, pictures};
use serde_json::Value;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hasher};
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct Mem(String, Vec<u8>);

impl DiscFile for Mem {
    fn name(&self) -> String {
        self.0.clone()
    }
    fn open(&self) -> anyhow::Result<Box<dyn ReadSeek>> {
        Ok(Box::new(std::io::Cursor::new(self.1.clone())))
    }
}

/// Image files in memory.
struct MemFolder(Vec<Mem>);

impl Folder for MemFolder {
    fn files(&self) -> Vec<(String, u64)> {
        self.0.iter().map(|f| (f.0.clone(), f.1.len() as u64)).collect()
    }
    fn file(&self, name: &str) -> Option<Arc<dyn DiscFile>> {
        self.0.iter().find(|f| f.0 == name).map(|f| Arc::new(f.clone()) as Arc<dyn DiscFile>)
    }
}

/// A pack in memory: each file's size and hash, and the manifest whole.
#[derive(Default)]
struct Hashed(Mutex<BTreeMap<String, (usize, u64)>>, Mutex<Vec<u8>>);

impl Vfs for Hashed {
    fn read(&self, path: &str) -> anyhow::Result<Vec<u8>> {
        anyhow::ensure!(path == "manifest.json" && self.exists(path), "no {path}");
        Ok(self.1.lock().unwrap().clone())
    }
    fn write(&self, path: &str, data: &[u8]) -> anyhow::Result<()> {
        let mut h = DefaultHasher::new();
        h.write(data);
        let old = self.0.lock().unwrap().insert(path.into(), (data.len(), h.finish()));
        assert!(old.is_none(), "{path} was written twice");
        if path == "manifest.json" {
            *self.1.lock().unwrap() = data.to_vec();
        }
        Ok(())
    }
    fn exists(&self, path: &str) -> bool {
        self.0.lock().unwrap().contains_key(path)
    }
    fn list(&self, _: &str) -> anyhow::Result<Vec<Entry>> {
        Ok(Vec::new())
    }
    fn remove_all(&self, path: &str) -> anyhow::Result<()> {
        self.0.lock().unwrap().retain(|p, _| !p.starts_with(path));
        Ok(())
    }
}

fn put(b: &mut Vec<u8>, at: usize, data: &[u8]) {
    b.resize(b.len().max(at + data.len()), 0);
    b[at..at + data.len()].copy_from_slice(data);
}

/// A disc whose one file is `name`.
fn disc(name: &str) -> Disc {
    let mut sectors = vec![vec![]; 21];
    put(&mut sectors[16], 1, b"CD001");
    put(&mut sectors[16], 158, &18u32.to_le_bytes());
    put(&mut sectors[16], 166, &2048u32.to_le_bytes());
    let mut r = vec![0u8; 33];
    put(&mut r, 2, &20u32.to_le_bytes());
    put(&mut r, 10, &2048u32.to_le_bytes());
    r[32] = name.len() as u8;
    r.extend(name.as_bytes());
    r[0] = r.len() as u8;
    sectors[18] = r;
    let mut image = vec![0; sectors.len() * 2352];
    for (i, s) in sectors.iter().enumerate() {
        put(&mut image, i * 2352 + 24, s);
    }
    let cue = "FILE \"a.bin\" BINARY\n  TRACK 01 MODE2/2352\n    INDEX 01 00:00:00\n";
    Disc::open(&MemFolder(vec![Mem("d.cue".into(), cue.into()), Mem("a.bin".into(), image)]), "d.cue").unwrap()
}

fn convert(disc: &Disc, out: &Hashed, jobs: usize) -> anyhow::Result<Value> {
    pack::convert(&Ctx { out, log: &|_| {}, jobs }, disc)
}

#[test]
fn another_disc_is_an_error() {
    let out = Hashed::default();
    out.write("kept", b"a pack from before").unwrap();
    for (name, why) in [("SLUS_000.01;1", "not Rival Schools USA"), ("..\\A;1", "not Rival Schools")] {
        let e = convert(&disc(name), &out, 1).unwrap_err();
        assert!(format!("{e:#}").contains(why), "{e:#}");
    }
    // nothing was removed, nothing written; and that is no pack
    assert_eq!(out.0.lock().unwrap().len(), 1);
    assert!(pack::manifest(&out).is_none());
}

/// The player's disc, or `None`: the test does nothing.
fn real() -> Option<Disc> {
    let path = std::env::var_os("RIVAL_SCHOOLS_DISC")?;
    Some(Disc::open_path(Path::new(&path)).unwrap())
}

#[test]
fn the_whole_disc() {
    let Some(disc) = real() else { return };
    let (few, many) = (Hashed::default(), Hashed::default());
    let m = std::thread::scope(|s| {
        s.spawn(|| convert(&disc, &few, 3).unwrap());
        convert(&disc, &many, 8).unwrap()
    });
    let files = many.0.into_inner().unwrap();
    assert_eq!(few.0.into_inner().unwrap(), files);
    let list = |list: &str| m[list].as_array().unwrap();
    assert_eq!(pack::LISTS.map(|l| list(l).len()), [24, 12, 29, 320, 2, 92, 25, 26, 1076, 12, 1415]);
    // the pieces of the interface lie in their picture; each fighter to choose has a name, a face and a school
    let sheet = &list("interface")[0];
    let within = |r: &Value| {
        (0..2).all(|i| r[i].as_u64().unwrap() + r[i + 2].as_u64().unwrap() <= sheet["size"][i].as_u64().unwrap())
    };
    assert!(sheet["pieces"].as_object().unwrap().values().all(within));
    for (n, school) in sheet["schools"].as_array().unwrap().iter().enumerate() {
        let school = school.as_str().unwrap();
        for piece in [
            format!("name_{:02}", n + 1),
            format!("face_{:02}", n + 1),
            format!("school_{school}"),
            format!("badge_{school}"),
        ] {
            assert!(sheet["pieces"].get(&piece).is_some(), "no {piece}");
        }
    }
    let count = |key: &str| list("fighters").iter().map(|f| f[key].as_array().unwrap().len()).sum::<usize>();
    assert_eq!((count("clips"), count("moves"), count("textures")), (3855, 1988, 96));
    let sounds = || list("sounds").iter().flat_map(|b| b["items"].as_array().unwrap());
    assert_eq!(sounds().count(), 752);
    let named = pack::LISTS.iter().filter(|l| **l != "sounds").flat_map(|l| list(l)).chain(sounds());
    for entry in named {
        for key in ["file", "sound", "texture", "backdrop"] {
            let Some(file) = entry.get(key) else { continue };
            assert!(files.contains_key(file.as_str().unwrap()), "{file} is not in the pack");
        }
    }
    let throws = list("fighters").iter().flat_map(|f| f["moves"].as_array().unwrap()).filter(|m| m["kind"] == "throw");
    assert_eq!(throws.count(), 120);
    let moves = || list("fighters").iter().flat_map(|f| f["moves"].as_array().unwrap());
    let has = |key: &str| moves().filter(|m| m.get(key).is_some()).count();
    assert_eq!(["then", "hits", "motion", "things"].map(has), [407, 108, 436, 291]);
    // Hyo's catch in 24 cuts, a script longer than any other; and Edge's stab, which goes on by itself
    let named = |who: &str, command: &str| {
        let f = list("fighters").iter().find(|f| f["name"] == who);
        let mut all = f.and_then(|f| f["moves"].as_array()).into_iter().flatten();
        all.rfind(|m| m["command"] == command).cloned().unwrap_or_default()
    };
    assert_eq!(named("Hyo", "23623+HK")["throw"]["damage"].as_array().map(Vec::len), Some(24));
    assert_eq!(named("Edge", "23623+HP")["cancels"][0]["move"]["hits"].as_array().map(Vec::len), Some(4));
    // Batsu's rising uppercut: its code plays a second clip, and that one hits
    let m = list("fighters")[1]["moves"].as_array().unwrap().iter().find(|m| m["command"] == "623+LP").unwrap();
    assert_eq!((&m["then"][0]["clip"], &m["startup"]), (&"own_109".into(), &14.into()));
    assert!(m["end"].as_u64() > m["startup"].as_u64());
    // every move plays a clip the fighter has, and hits with bones it has
    for f in list("fighters") {
        let clips: Vec<_> = f["clips"].as_array().unwrap().iter().map(|c| &c["name"]).collect();
        for m in f["moves"].as_array().unwrap() {
            assert!(m["clip"].is_null() || clips.contains(&&m["clip"]), "{}: {m}", f["name"]);
            for next in m.get("then").and_then(Value::as_array).into_iter().flatten() {
                assert!(clips.contains(&&next["clip"]), "{}: {m}", f["name"]);
            }
        }
    }
}

/// Files in memory, whole.
#[derive(Default)]
struct Kept(Mutex<BTreeMap<String, Vec<u8>>>);

impl Vfs for Kept {
    fn read(&self, path: &str) -> anyhow::Result<Vec<u8>> {
        self.0.lock().unwrap().get(path).cloned().ok_or_else(|| anyhow::anyhow!("no {path}"))
    }
    fn write(&self, path: &str, data: &[u8]) -> anyhow::Result<()> {
        self.0.lock().unwrap().insert(path.into(), data.to_vec());
        Ok(())
    }
    fn exists(&self, path: &str) -> bool {
        self.0.lock().unwrap().contains_key(path)
    }
    fn list(&self, _: &str) -> anyhow::Result<Vec<Entry>> {
        Ok(Vec::new())
    }
    fn remove_all(&self, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
}

/// The JSON of a GLB.
fn gltf(glb: &[u8]) -> Value {
    let n = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&glb[20..20 + n]).unwrap()
}

#[test]
fn what_swings_and_what_is_worn() {
    let Some(disc) = real() else { return };
    let (files, out) = (Files::open(&disc).unwrap(), Kept::default());
    let ids = [4, 13, 16, 18];
    std::thread::scope(|s| {
        for n in ids {
            let (files, out) = (&files, &out);
            s.spawn(move || {
                fighter::convert(files, &mut pack::Writer::new(out), n).unwrap();
            });
        }
    });
    let out = out.0.into_inner().unwrap();
    let [shoma, hideo, hyo, sakura] = ids.map(|n| gltf(&out[&format!("models/fighters/pl{n:02}.glb")]));
    let swings = |f: &Value, key: &str| {
        let nodes = f["nodes"].as_array().unwrap().iter();
        nodes
            .filter(|n| n["extras"]["swing"].get(key).is_some())
            .map(|n| n["name"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    // Hideo's tie sways to the sides, Sakura's headband does not; her legs lift her skirt
    assert_eq!([&shoma, &hideo, &hyo, &sakura].map(|f| swings(f, "x").len()), [0, 3, 4, 19]);
    assert_eq!([&shoma, &hideo, &hyo, &sakura].map(|f| swings(f, "y").len()), [0, 3, 4, 0]);
    assert_eq!(swings(&hyo, "place"), ["bone_15", "bone_16", "bone_17", "bone_18"]);
    assert_eq!(swings(&sakura, "thigh"), ["cloth_00", "cloth_02"]);
    assert_eq!(swings(&sakura, "straight"), ["cloth_01", "cloth_03"]);
    // Shoma's bat is on his shoulder, and goes to his hands in some moves; other hands come with some
    let bat = |clip: &str| {
        let clip = shoma["animations"].as_array().unwrap().iter().find(|a| a["name"] == clip).unwrap();
        let bone = shoma["nodes"].as_array().unwrap().iter().position(|n| n["name"] == "bone_15").unwrap();
        clip["channels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["target"]["node"] == bone && c["target"]["path"] == "translation")
    };
    assert!(bat("own_101"));
    let worn =
        |f: &Value| f["animations"].as_array().unwrap().iter().filter(|a| a["extras"].get("models").is_some()).count();
    assert!(worn(&shoma) > 0);
}

/// Cuts data short or changes some of its bytes.
struct Damage(u32);

impl Damage {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 8) as usize % n.max(1)
    }
    fn of(&mut self, d: &[u8], round: usize) -> Vec<u8> {
        let mut d = d.to_vec();
        if round.is_multiple_of(4) {
            d.truncate(self.next(d.len()));
        }
        for _ in 0..1 << (round % 10) {
            for i in [self.next(512.min(d.len())), self.next(d.len())] {
                let v = self.next(256) as u8;
                d.get_mut(i).into_iter().for_each(|b| *b = v);
            }
        }
        d
    }
}

// Damaged files give an error or something else, never a panic. A test for each kind: they run side by side.

/// The data as the game's packed files keep it, with nothing repeated: damage then reaches what is inside.
fn packed(d: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    for units in d.chunks(32) {
        out.extend([0, 0]);
        out.extend(units);
        out.resize(out.len().next_multiple_of(2), 0);
        if units.len() < 32 {
            out.resize(out.len() + 32 - units.len().next_multiple_of(2), 0);
        }
    }
    out.extend([0, 0x80, 0, 0, 0, 0]);
    out
}

/// Runs `convert` with each file damaged in turn, a few times.
fn damaged(seed: u32, rounds: usize, names: &[&str], convert: impl Fn(&Files, &mut pack::Writer)) {
    let Some(disc) = real() else { return };
    let mut files = Files::open(&disc).unwrap();
    let mut damage = Damage(seed);
    for name in names {
        let (raw, plain) = (files.raw(name).unwrap().to_vec(), files.get(name).unwrap());
        for round in 0..rounds {
            let bad = damage.of(&plain, round);
            files.replace(name, if raw == plain { bad } else { packed(&bad) });
            convert(&files, &mut pack::Writer::new(&Hashed::default()));
        }
        files.replace(name, raw);
    }
}

#[test]
fn damaged_fighters() {
    damaged(1, 10, &["PL030.BIZ", "PL031.BIZ", "PL033.BIZ", "COMMOT.BIZ", EXE], |f, w| {
        let _ = fighter::convert(f, w, 3);
    });
}

#[test]
fn damaged_arenas() {
    damaged(2, 10, &["CST01.BIZ", EXE], |f, w| {
        let _ = arena::convert(f, w, 1);
    });
}

#[test]
fn damaged_pictures() {
    for name in ["CEFT1.BIZ", "PL010.BIZ", "ED01.BIZ", "FONT.TIM", "MOJI2.TIZ"] {
        damaged(3, 8, &[name], |f, w| {
            let _ = pictures::convert(f, w, name);
        });
    }
}

#[test]
fn damaged_interface() {
    damaged(6, 6, &["MENU.BIZ", "SELP1.BIZ", "SELP2.BIZ", "CEFT1.BIZ"], |f, w| {
        let _ = interface::convert(f, w);
    });
}

#[test]
fn damaged_sounds() {
    damaged(4, 12, &["COMSND.BIZ", "PL01S.BIZ", "CST01.BIZ"], |f, w| {
        for s in audio::sources(f).iter().filter(|s| ["common", "pl01", "cst01"].contains(&s.id.as_str())) {
            let _ = audio::sounds(f, w, s);
        }
    });
}

#[test]
fn damaged_tunes() {
    damaged(5, 6, &["ED02.BIZ", "ED.VAB"], |f, w| {
        for (n, t) in audio::tunes(f).iter().flatten().enumerate().take(2) {
            let _ = audio::tune(f, w, n, t);
        }
    });
}
