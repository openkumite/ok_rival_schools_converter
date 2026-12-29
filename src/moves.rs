//! What a fighter can do: its commands, the state each one starts, and what that state hits with. The files name their
//! parts by address; the program holds what all fighters share.
use crate::bytes::{array, i16, u16, u32, word};
use crate::code;
use crate::disc::{Files, Image, exe};
use crate::pack::set;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const MOVE: usize = 0x24;
const HIT: usize = 0x14;

pub struct Moves {
    list: Vec<Move>,
    /// (bank, clip number) -> what it hits with
    hits: BTreeMap<(&'static str, usize), Vec<Value>>,
}

struct Move {
    json: Value,
    command: String,
    clip: Option<(&'static str, usize)>,
}

/// What a command starts.
struct State {
    animation: usize,
    /// ticks to its first pose, and the clip's tick it starts from
    blend: i8,
    start: u8,
    hit: u8,
    stance: u8,
    speed: u16,
    /// its own code and that code's argument
    code: usize,
    argument: usize,
    cancels: usize,
}

struct Reader<'a> {
    files: &'a Files<'a>,
    f: &'a Image,
    /// The fighter's own file, for the size of its blows: the partner's file has none.
    own: &'a Image,
    team: bool,
    program: Vec<u8>,
    lengths: &'a Lengths,
}

/// (bank, clip number) -> its ticks, and whether it goes round.
pub type Lengths = BTreeMap<(&'static str, usize), (u32, bool)>;

impl Moves {
    /// Reads the commands of a fighter's file, or the team-up attacks of its partner's file.
    pub fn read(files: &Files, f: &Image, own: &Image, lengths: &Lengths) -> Result<Moves> {
        let program = code::program(files)?;
        let r = Reader { files, f, own, team: f.base != own.base, program, lengths };
        let mut out = Moves { list: vec![], hits: BTreeMap::new() };
        for o in r.list(f.need(4)?)? {
            let m = r.command(o, true).with_context(|| format!("the move at {o:#x}"))?;
            if let (Some(clip), Some(hit)) = (m.clip, m.json.get("hit")) {
                let l = out.hits.entry(clip).or_default();
                if !l.contains(hit) {
                    l.push(hit.clone());
                }
            }
            out.list.push(m);
        }
        Ok(out)
    }
    pub fn append(&mut self, mut other: Moves) {
        self.list.append(&mut other.list);
        for (k, l) in other.hits {
            self.hits.entry(k).or_default().extend(l);
        }
    }
    pub fn hits(&self, bank: &str, ids: &[usize]) -> Vec<Value> {
        self.hits.iter().filter(|((b, id), _)| *b == bank && ids.contains(id)).flat_map(|(_, l)| l.clone()).collect()
    }
    /// The command that plays a clip.
    pub fn label(&self, bank: &str, ids: &[usize]) -> Option<&str> {
        let plays = |m: &&Move| m.clip.is_some_and(|(b, id)| b == bank && ids.contains(&id));
        self.list.iter().filter(plays).map(|m| m.command.as_str()).find(|c| !c.is_empty())
    }
    /// The moves; `names`: a clip has one name, but the moves may use any of its numbers.
    pub fn json(&self, names: &BTreeMap<String, String>) -> Value {
        fn rename(v: &mut Value, names: &BTreeMap<String, String>) {
            match v {
                Value::Array(l) => l.iter_mut().for_each(|v| rename(v, names)),
                Value::Object(o) => o.values_mut().for_each(|v| rename(v, names)),
                Value::String(s) => names.get(s).into_iter().for_each(|n| s.clone_from(n)),
                _ => {}
            }
        }
        let mut all: Vec<Value> = self.list.iter().map(|m| m.json.clone()).collect();
        for m in &mut all {
            // a number in the code that is no clip
            let Some(then) = m.get_mut("then").and_then(Value::as_array_mut) else { continue };
            then.retain(|n| n.get("clip").and_then(Value::as_str).is_some_and(|c| names.contains_key(c)));
            if then.is_empty() {
                m.as_object_mut().map(|m| m.remove("then"));
            }
        }
        let mut all = Value::Array(all);
        rename(&mut all, names);
        all
    }
}

impl Reader<'_> {
    /// The records of a command list, and of the lists it includes.
    fn list(&self, start: usize) -> Result<Vec<usize>> {
        let (mut out, mut todo) = (vec![], vec![start]);
        while let Some(mut o) = todo.pop() {
            while i16(&self.f.data, o)? != -1 {
                ensure!(out.len() < 512, "a command list that does not end");
                if u16(&self.f.data, o + 2)? & 0x100 != 0 {
                    ensure!(todo.len() < 64, "command lists inside each other");
                    todo.push(self.f.need(o + 0x1c)?);
                } else {
                    out.push(o);
                }
                o += MOVE;
            }
        }
        Ok(out)
    }

    fn command(&self, o: usize, cancels: bool) -> Result<Move> {
        let d = &self.f.data;
        let [kind, steps, from, window] = array(d, o + 0xc)?;
        let (flags, value, needs) = (u16(d, o + 2)?, word(d, o + 8)?, u32(d, o + 0x10)?);
        let command = self.input(kind, steps, value)?;
        let state = self.state(o + 0x1c)?;
        let clip = state.as_ref().and_then(|s| self.clip(s.animation));
        let mut j = json!({"id": u16(d, o)?, "command": command, "clip": clip.map(|(b, n)| format!("{b}_{n:03}"))});
        let stances = ["standing", "crouching", "airborne", "down"];
        let names = |bits: u32| -> Vec<&str> {
            stances.iter().enumerate().filter(|(i, _)| bits >> i & 1 != 0).map(|(_, n)| *n).collect()
        };
        set(&mut j, "from", json!(names(needs)));
        set(
            &mut j,
            "kind",
            match flags {
                _ if self.team => "team-up",
                f if f & 0x800 != 0 => "guard cancel",
                f if f & 0x8000 != 0 => "movement",
                _ if needs & 0xa000_0000 != 0 => "special",
                _ if kind == 3 || kind == 13 => "special",
                _ => "attack",
            },
        );
        // the vigour gauge's full levels it takes
        let levels = if needs & 0x8000_0000 != 0 { 2 } else { u8::from(needs & 0x2000_0000 != 0) };
        if levels > 0 {
            set(&mut j, "levels", levels);
        }
        if needs & 0xf00 != 0 {
            set(&mut j, "against", json!(names(needs >> 8)));
        }
        set(&mut j, "priority", u16(d, o + 6)?);
        set(&mut j, "flags", flags);
        set(&mut j, "conditions", needs);
        // a cancel: the ticks of the move before in which it is taken (255: when that has ended)
        if !cancels {
            set(
                &mut j,
                "at",
                match (from, window) {
                    (255, _) => json!("end"),
                    (a, 0) => json!([a, null]),
                    (a, n) => json!([a, u16::from(a) + u16::from(n)]),
                },
            );
            if let Some((s, mut t)) = state.as_ref().and_then(|s| Some((s, self.throw(s)?))) {
                self.follow(s, false, &mut t)?;
                set(&mut j, "throw", t);
            }
            // one without a command comes by itself, when the blow has landed: a move of its own
            let own = clip.is_some_and(|(bank, n)| bank == "own" && n != 2);
            if let Some(s) = state.as_ref().filter(|_| own && command.is_empty() && j.get("throw").is_none()) {
                let mut m = json!({});
                self.does(s, false, &mut m)?;
                set(&mut j, "move", m);
            }
            let j = ["command", "clip", "at", "throw", "move"]
                .iter()
                .filter_map(|k| Some((k.to_string(), j.get_mut(*k)?.take())))
                .collect();
            return Ok(Move { json: Value::Object(j), command, clip });
        }
        if let Some(s) = state {
            set(&mut j, "stance", stances.get(usize::from(s.stance)).copied());
            self.does(&s, needs & 7 == 4, &mut j)?;
            if let Some(t) = self.throw(&s) {
                set(&mut j, "throw", t);
            }
            if let Some(l) = s.cancels.checked_sub(self.f.base).filter(|&l| s.cancels != 0 && l < d.len()) {
                let l = self.list(l)?.into_iter().map(|o| Ok(self.command(o, false)?.json));
                let l = l.collect::<Result<Vec<Value>>>()?;
                // a grab: its throw follows when it has caught someone
                if let Some(t) = l.iter().find_map(|c| c.get("throw")) {
                    set(&mut j, "throw", t.clone());
                }
                set(&mut j, "cancels", l);
            }
        }
        if !self.team && j.get("throw").is_some() {
            set(&mut j, "kind", "throw");
        }
        Ok(Move { json: j, command, clip })
    }

    /// A state's speed, blow and blend, and what its code does.
    fn does(&self, s: &State, air: bool, j: &mut Value) -> Result<()> {
        if s.speed != 0 {
            set(j, "ticks", s.speed);
        }
        if s.hit != 0 && s.hit != 255 {
            let hit = self.hit(s.hit)?;
            // the state's clock starts with the blend (0x80034700): the first tick that hits, from 1
            let from = hit.get("from").and_then(Value::as_i64).unwrap_or(0);
            set(j, "startup", (from + i64::from(s.blend.unsigned_abs()) - i64::from(s.start)).max(1));
            set(j, "hit", hit);
        }
        set(j, "blend", s.blend.unsigned_abs());
        if s.blend < 0 {
            set(j, "stays", true);
        }
        set(j, "start", s.start);
        self.follow(s, air, j)
    }

    /// What a state's own code does.
    fn follow(&self, s: &State, air: bool, j: &mut Value) -> Result<()> {
        if s.code.checked_sub(self.f.base).is_none_or(|o| o >= self.f.data.len()) {
            return Ok(());
        }
        let length = |a| self.lengths.get(&self.clip(a)?).copied();
        let start = code::Start {
            code: s.code,
            argument: s.argument,
            animation: s.animation,
            blend: s.blend,
            start: s.start,
            stance: s.stance,
            air,
        };
        let run = code::run(&self.program, self.f, start, &length);
        let clips = run.clips.iter().filter_map(|&(at, a, from, blend)| {
            let (bank, n) = self.clip(a)?;
            let mut j = json!({"clip": format!("{bank}_{n:03}"), "start": from, "at": at, "blend": blend.abs() % 100});
            if blend < 0 || blend == 0 && from == 0 {
                set(&mut j, "stays", true);
            }
            Some(j)
        });
        let clips: Vec<_> = clips.collect();
        if !clips.is_empty() {
            set(j, "then", clips);
        }
        let hits = run.hits.iter().map(|&(at, n)| Ok(json!({"at": at, "hit": self.hit(n)?})));
        let hits = hits.collect::<Result<Vec<_>>>()?;
        if !hits.is_empty() {
            set(j, "hits", hits);
        }
        let motion = run.motion.iter().map(|(at, step, pull)| {
            let mut j = json!({"at": at, "step": step, "pull": pull});
            if run.straight.contains(at) {
                set(&mut j, "straight", true);
            }
            j
        });
        let motion: Vec<_> = motion.collect();
        if !run.turns.is_empty() {
            set(j, "turns", run.turns.iter().map(|t| json!(t)).collect::<Vec<_>>());
        }
        if !motion.is_empty() {
            set(j, "motion", motion);
        }
        if !run.things.is_empty() {
            let moved = |m: &[(u32, [f64; 3], [f64; 3])]| -> Vec<Value> {
                m.iter().map(|(at, step, pull)| json!({"at": at, "step": step, "pull": pull})).collect()
            };
            let mut things = vec![];
            for t in &run.things {
                let hits = t.hits.iter().map(|&(at, n)| Ok(json!({"at": at, "hit": self.hit(n)?})));
                let hits = hits.collect::<Result<Vec<_>>>()?;
                things.push(json!({"at": t.at, "until": t.until, "bones": t.bones, "place": t.place, "hits": hits,
                    "motion": moved(&t.motion)}));
            }
            set(j, "things", things);
        }
        for (name, tick) in [("end", run.end), ("lands", run.lands)] {
            if let Some(tick) = tick {
                set(j, name, tick);
            }
        }
        Ok(())
    }

    /// The state a pointer names: in the file, or (top byte 0xff) one of the program's.
    fn state(&self, o: usize) -> Result<Option<State>> {
        let p = word(&self.f.data, o)?;
        let program;
        let (d, o) = if p >> 24 == 0xff {
            let at = word(&exe(self.files, 0x8007_fcd8 + (p & 0xffff) * 4, 4)?, 0)?;
            program = exe(self.files, at, HIT)?;
            (program.as_slice(), 0)
        } else {
            match p.checked_sub(self.f.base) {
                Some(t) if t < self.f.data.len() => (self.f.data.as_slice(), t),
                _ => return Ok(None),
            }
        };
        let [blend, start, hit, stance] = array(d, o + 2)?;
        Ok(Some(State {
            animation: u16(d, o)?.into(),
            // three more than it says; 100 added is another way to blend (0x80034968); below zero: without the first step
            blend: ((blend.cast_signed().unsigned_abs() + 3) % 100).cast_signed() * if blend > 127 { -1 } else { 1 },
            start,
            hit,
            stance,
            speed: u16(d, o + 6)?,
            code: word(d, o + 8)?,
            argument: word(d, o + 12)?,
            cancels: word(d, o + 16)?,
        }))
    }

    fn clip(&self, animation: usize) -> Option<(&'static str, usize)> {
        let number = match animation % 1000 {
            n if n % 100 == 0 => n + 1,
            n => n,
        };
        match animation / 1000 {
            1 | 2 if self.team => Some(("team", number)),
            1 | 2 => Some(("own", number)),
            _ if number < 400 => Some(("common", number)),
            _ => None,
        }
    }

    fn hit(&self, index: u8) -> Result<Value> {
        let d = &self.f.data;
        let o = self.f.need(0x10)? + usize::from(index) * HIT;
        let h: [u8; HIT] = array(d, o)?;
        let [start, active, damage, reaction, stun, guard, lift, angle, push, height, bones, boxes, ..] = h;
        let [.., effect, sound, _, gauge, hits, interval] = h;
        let sizes = self.own.need(8)?;
        let mut areas = vec![];
        for shift in [0, 4] {
            let (bone, size) = (usize::from(bones >> shift & 15), usize::from(boxes >> shift & 15));
            if bone < 15 {
                let (d, o) = (&self.own.data, self.own.need(sizes + bone * 4)? + size * 8);
                areas.push(json!({"bone": bone, "radius": u16(d, o)?, "up": u16(d, o + 2)?, "down": u16(d, o + 4)?}));
            }
        }
        let guard = match guard & 0xc0 {
            0xc0 => "none",
            0x80 => "standing",
            0x40 => "crouching",
            _ => "any",
        };
        Ok(json!({"index": index, "from": start, "ticks": active, "damage": damage, "guard": guard, "areas": areas,
            "reaction": reaction, "stun": stun, "push": push, "lift": lift.cast_signed(), "angle": angle,
            "height": height, "effect": effect, "sound": sound, "gauge": gauge, "hits": (hits & 15) + 1,
            "again": hits >> 4, "interval": interval}))
    }

    /// The throw a state is, if its argument names one: the thrown one's clip and a timed script (tick, value, what to
    /// do), of which this keeps the damage.
    fn throw(&self, s: &State) -> Option<Value> {
        let d = &self.f.data;
        let o = s.argument.checked_sub(self.f.base).filter(|_| s.code != 0)?;
        let victim = self.f.need(o).ok()?;
        let mut script = self.f.need(o + 8).ok()?;
        let mut damage = vec![];
        for _ in 0..256 {
            let (tick, value, code) = (i16(d, script).ok()?, u16(d, script + 2).ok()?, u32(d, script + 4).ok()?);
            if tick < 0 {
                let name = |a| self.clip(a).map(|(b, n)| format!("{b}_{n:03}"));
                let victim = name(u16(d, victim).ok()?.into());
                return Some(json!({"clip": name(s.animation), "victim": victim, "damage": damage}));
            }
            match code {
                // (the high byte: how it is shown)
                0xff00_0001 | 0xff00_0005 if value & 255 != 0 => damage.push([tick.cast_unsigned(), value & 255]),
                0xff00_0000..=0xff00_000f => {}
                _ => return None,
            }
            script += 8;
        }
        None
    }

    /// The command in numbers as on a keypad, facing right: 236+HP.
    fn input(&self, kind: u8, steps: u8, value: usize) -> Result<String> {
        let one = |v: usize| join(&[direction(v), buttons(v, "/")]);
        Ok(match kind {
            // held directions; the exact one, or any of them
            0 | 6 => direction(value),
            1 | 4 => join(&[direction(value), buttons(value, "+")]),
            2 => direction(value).repeat(2),
            7 | 8 | 11 => one(value),
            12 => join(&[direction(value), buttons(value, "+")]),
            3 | 5 | 13 => {
                let Some(mut o) = value.checked_sub(self.f.base).filter(|&o| o < self.f.data.len()) else {
                    return Ok(one(value));
                };
                if kind == 5 {
                    o += 2; // the time
                }
                let words = (0..=usize::from(steps)).map(|i| u16(&self.f.data, o + i * 2).map(usize::from));
                let words = words.collect::<Result<Vec<_>>>()?;
                let motion: String = words.iter().take(steps.into()).map(|&w| direction(w)).collect();
                join(&[motion, words.last().map_or(String::new(), |&w| buttons(w, "/"))])
            }
            _ => String::new(),
        })
    }
}

fn join(parts: &[String]) -> String {
    parts.iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join("+")
}

fn direction(v: usize) -> String {
    // up, right, down, left
    let bit = |b: u32| i32::from(v >> b & 1 != 0);
    let n = 5 + bit(13) - bit(15) + 3 * (bit(12) - bit(14));
    if n == 5 { String::new() } else { n.to_string() }
}

fn buttons(v: usize, between: &str) -> String {
    let names = [(0x80, "LP"), (0x10, "HP"), (0x40, "LK"), (0x20, "HK")];
    names.iter().filter(|(b, _)| v & b != 0).map(|(_, n)| *n).collect::<Vec<_>>().join(between)
}

/// The bones that can be hit, and the cylinder about each.
pub fn hurt(files: &Files, f: &Image) -> Result<Value> {
    let o = f.need(0xc)?;
    let size = |i: usize| u16(&f.data, o + i * 2);
    Ok(json!({"bones": exe(files, 0x8007_fed0, 8)?, "radius": size(0)?, "up": size(1)?, "down": size(2)?}))
}

/// How much of each hit a fighter takes off, in 32nds.
pub fn defence(files: &Files, number: usize) -> Result<Option<u8>> {
    Ok(exe(files, 0x8007_f54c + number, 1)?.first().copied())
}

#[test]
fn notation() {
    assert_eq!(join(&[direction(0x6000), buttons(0x20, "/")]), "3+HK");
    assert_eq!([0x4000, 0x8000, 0x9000, 0].map(direction), ["2", "4", "7", ""]);
    assert_eq!(buttons(0x90, "+"), "LP+HP");
}
