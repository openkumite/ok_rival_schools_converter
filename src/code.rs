//! What a state's own code does with its fighter: the clips it plays after the first, the way it moves the body, and the
//! blows it strikes with. The code is MIPS, in the fighter's file; it is run here tick by tick, alone with a fighter that
//! nothing happens to. Of the program's functions only those that move the body are run; a few are done here, and the
//! rest (sounds, sparks, dust, the camera) do nothing. What it throws or swings, a thing with code of its own, is run too.
use crate::bytes::word;
use crate::disc::{Files, Image, exe};
use anyhow::Result;
use std::collections::BTreeMap;

/// Where the program lies in memory, and how much of it.
const PROGRAM: usize = 0x8001_0000;
const PROGRAM_SIZE: usize = 0x8_5000;
/// Free memory for the fighter, the other one, the stack; and where a call returns to.
const ME: u32 = 0x801d_0000;
const OTHER: u32 = 0x801d_1000;
const STACK: u32 = 0x801f_0000;
const BACK: u32 = 0x801e_0000;
/// The functions a fighter's code finds by its fighter, and by the program's one pointer.
const SHARED: u32 = 0x8007_fddc;
const GLOBAL: (u32, u32) = (0x801f_6360, 0x8007_e540);

// what a fighter's memory holds
const POSITION: u32 = 0x50;
const LEFT: u32 = 0xe0;
const CLIP: u32 = 0x134;
const TICK: u32 = 0x138;
const BLEND: u32 = 0x13a;
const MODE: u32 = 0x13c;
/// It turns to the other one, 230 of 4096 a tick.
const FACES: u32 = 0x13e;
const STANCE: u32 = 0x168;
const SPEED: u32 = 0x17c;
const PULL: u32 = 0x18c;
const CLOCK: u32 = 0x19c;
const HIT: u32 = 0x22c;

/// The program's functions that are run as they are, and their sizes: flags, the stance, moving, the ground, a fall that
/// takes some ticks, the clock.
const RUN: [(u32, u32); 16] = [
    (0x8003_4b8c, 0xc),
    (0x8003_4bb4, 0x18),
    (0x8003_4be4, 0x18),
    (0x8003_4bfc, 0xc),
    (0x8003_6504, 0x34),
    (0x8003_6538, 0x64),
    (0x8003_659c, 0x24),
    (0x8003_6748, 0x44),
    (0x8003_678c, 0x30),
    (0x8003_67bc, 0x30),
    (0x8003_67ec, 0x70),
    (0x8003_7708, 0x94),
    // (flags and moving of a thing)
    (0x8003_6f38, 0x14),
    (0x8003_6f50, 0x14),
    (0x8003_6f68, 0x30),
    (0x8003_6f9c, 0x60),
];
/// Those done here: the state's end, a blow, a clip, a way turned to where the fighter looks.
const END: u32 = 0x8003_5afc;
const STRIKE: u32 = 0x8003_6134;
const PLAY: u32 = 0x8003_4c08;
const TURN: u32 = 0x8006_16dc;
/// Angles made into a matrix, for [`TURN`].
const MATRIX: u32 = 0x8004_27d8;
/// A new thing, its blow, and its end.
const THING: u32 = 0x8004_2510;
const THING_STRIKES: u32 = 0x8003_6e4c;
const THING_ENDS: u32 = 0x8004_26f8;
/// Where things lie, and how many there can be; the code of each kind is named from this word of the file on.
const THINGS: (u32, u32, u32) = (0x801d_4000, 0x400, 24);
const KINDS: u32 = 0x30;
// what a thing's memory holds: its place, whether it can hit, and its hit
const THING_POSITION: u32 = 0x34;
const THING_ARMED: u32 = 0x6c;
const THING_HIT: u32 = 0x58;
/// Gives a bone another of the fighter's models, by its number.
const MODEL: u32 = 0x8003_3634;
/// The bones for [`looks`]: where they lie, the size of one, and what it holds: turn, place, model, the bone it hangs on.
const SKELETON: (u32, u32) = (0x801d_c000, 336);
const BONE_TURN: u32 = 0x80;
const BONE_PLACE: u32 = 0x8a;
const BONE_MODEL: u32 = 0xb4;
const BONE_PARENT: u32 = 0xb8;
/// In a fighter's memory: where its first bone is, and the clip its look was last chosen for.
const FIRST_BONE: u32 = 0x36c;
const LOOK_CLIP: u32 = 0x1aa;
/// The words of a fighter's file, and of a partner's, that name the code of its look and what comes before it.
const LOOK: u32 = 0x14;
/// The bones' places are so far apart here, ahead and up, that a thing's place tells the bone it was made at. (All has
/// to fit into 16 bits, with the height of one who starts in the air.)
const APART: [i32; 2] = [4096, 800];
/// The hands: some things are made between them.
const HANDS: [usize; 2] = [4, 7];
/// No state of the disc runs longer, and no tick takes more instructions.
const TICKS: u32 = 400;
const STEPS: usize = 20_000;

/// How a state starts.
#[derive(Clone, Copy)]
pub struct Start {
    pub code: usize,
    pub argument: usize,
    pub animation: usize,
    pub blend: i8,
    pub start: u8,
    pub stance: u8,
    /// It starts high above the ground.
    pub air: bool,
}

/// Ticks count from the state's start: 1 is its first.
#[derive(Debug, Default, PartialEq)]
pub struct Thing {
    /// Where it appears, ahead, up and to the side: from the middle of these bones of the fighter (the first list for
    /// ahead, the other for up), or where none is named, from the fighter's place. None: it is held and moves with a bone.
    pub bones: [Vec<usize>; 2],
    pub place: Option<[f64; 3]>,
    /// The tick it appears, and the last one it can hit in.
    pub at: u32,
    pub until: u32,
    /// As a fighter's.
    pub hits: Vec<(u32, u8)>,
    pub motion: Vec<(u32, [f64; 3], [f64; 3])>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Run {
    /// The clips after the first: tick, animation, the clip's own tick, blend.
    pub clips: Vec<(u32, usize, u32, i32)>,
    /// Blows: the first tick that hits, and the number of the hit.
    pub hits: Vec<(u32, u8)>,
    /// From a tick on: how far a tick moves it, ahead, up and to the side, and what is added to that each tick, in the
    /// game's units (1000 to 1 of the pack's).
    pub motion: Vec<(u32, [f64; 3], [f64; 3])>,
    /// Of `motion`, those whose way stays as it was even if the fighter turns.
    pub straight: Vec<u32>,
    /// From this tick to that one it turns to the other one; what is left of the last turn it does after that.
    pub turns: Vec<[u32; 2]>,
    /// When it ends by itself, or on the ground after a flight.
    pub end: Option<u32>,
    pub lands: Option<u32>,
    /// What it throws or swings, if that can hit.
    pub things: Vec<Thing>,
}

/// How a bone looks: its model, and where it hangs if the clips do not move it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub model: usize,
    pub parent: usize,
    pub place: [i32; 3],
    pub turn: [i32; 3],
}

/// Runs the code that dresses a fighter: it gives the hands and the head other models while some clips play, and puts what
/// is held into a hand. For each clip (its number in the game's count, its ticks) the looks of all bones, from a tick on.
pub fn looks(
    program: &[u8],
    file: &Image,
    bones: &[Look],
    partner: bool,
    clips: &[(usize, u32)],
) -> Vec<Vec<(u32, Vec<Look>)>> {
    let bone = |i: usize| SKELETON.0 + i as u32 * SKELETON.1;
    let run = |&(clip, ticks): &(usize, u32)| {
        let mut m = Machine::new(program, file);
        m.begin(Start { code: 0, argument: 0, animation: 1, blend: 0, start: 0, stance: 0, air: false });
        m.put(ME + FIRST_BONE, 4, SKELETON.0);
        for (i, b) in bones.iter().enumerate() {
            m.put(ME + 0x80 + 4 * i as u32, 4, bone(i));
            m.put(bone(i) + BONE_MODEL, 4, b.model as u32);
            m.put(bone(i) + BONE_PARENT, 4, bone(b.parent));
            for (n, (place, turn)) in (0..).zip(b.place.iter().zip(b.turn)) {
                m.put(bone(i) + BONE_PLACE + 4 * n, 2, place.cast_unsigned());
                m.put(bone(i) + BONE_TURN + 2 * n, 2, turn.cast_unsigned());
            }
        }
        m.put(ME + LOOK_CLIP, 2, 1);
        let base = file.base as u32;
        if partner {
            m.call(m.whole(base), 0);
        }
        let code = m.whole(base + LOOK);
        // (the first call only makes ready)
        m.call(code, 0);
        m.put(ME + CLIP, 2, clip as u32);
        let mut out: Vec<(u32, Vec<Look>)> = vec![];
        for tick in 0..=ticks {
            m.put(ME + TICK, 2, tick);
            m.put(ME + CLOCK, 4, tick);
            if !m.call(code, 0) {
                break;
            }
            let half = |at: u32| i32::from(m.get(at, 2) as u16 as i16);
            let now: Vec<_> = (0..bones.len())
                .map(|i| Look {
                    model: m.get(bone(i) + BONE_MODEL, 4) as usize,
                    parent: (m.get(bone(i) + BONE_PARENT, 4).wrapping_sub(SKELETON.0) / SKELETON.1) as usize,
                    place: [0, 4, 8].map(|n| half(bone(i) + BONE_PLACE + n)),
                    turn: [0, 2, 4].map(|n| half(bone(i) + BONE_TURN + n)),
                })
                .collect();
            if out.last().is_none_or(|l| l.1 != now) {
                out.push((tick, now));
            }
        }
        out
    };
    clips.iter().map(run).collect()
}

/// Runs a function of a fighter's file once, for the fighter; what a word of the memory holds then.
pub fn memory<'a>(program: &'a [u8], file: &'a Image, code: u32) -> impl Fn(u32) -> u32 + 'a {
    let mut m = Machine::new(program, file);
    m.begin(Start { code: 0, argument: 0, animation: 1, blend: 0, start: 0, stance: 0, air: false });
    m.call(code, 0);
    move |at| m.whole(at & !3) >> (8 * (at & 3)) | m.whole((at & !3) + 4).checked_shl(32 - 8 * (at & 3)).unwrap_or(0)
}

struct Machine<'a> {
    program: &'a [u8],
    file: &'a Image,
    ram: BTreeMap<u32, u32>,
    r: [u32; 32],
    high: u32,
    low: u32,
    tick: u32,
    over: bool,
    /// a hit was just named
    hit: Option<u8>,
    played: bool,
    /// the things: how far each was before, and what is known of it
    things: Vec<([i32; 3], Thing)>,
    struck: Option<u8>,
    /// the matrices made, by their angle about the up axis
    turned: BTreeMap<u32, u32>,
}

/// The program, for [`run`].
pub fn program(files: &Files) -> Result<Vec<u8>> {
    exe(files, PROGRAM, PROGRAM_SIZE)
}

/// Runs a state's code. `clip`: how long an animation lasts, and whether it goes round.
pub fn run(program: &[u8], file: &Image, s: Start, clip: &dyn Fn(usize) -> Option<(u32, bool)>) -> Run {
    let mut out = Run::default();
    let mut m = Machine::new(program, file);
    m.begin(s);
    // (the first clip's end; the pull and the speed the last tick left)
    let mut before = m.motion();
    let mut quiet = 0;
    for tick in 1..=TICKS {
        m.tick = tick;
        let ended = m.advance(clip);
        m.put(ME + LEFT, 2, u32::from(!ended));
        (m.hit, m.played) = (None, false);
        let place = m.vector(POSITION);
        if !m.call(s.code as u32, s.argument as u32) {
            break;
        }
        if m.over {
            out.end = Some(tick);
            m.things();
            break;
        }
        let faces = m.get(ME + FACES, 1);
        m.put(ME + FACES, 1, 0);
        if matches!(faces, 1 | 3 | 5) {
            match out.turns.last_mut() {
                Some([_, to]) if *to + 1 == tick => *to = tick,
                _ => out.turns.push([tick, tick]),
            }
        }
        let before_carry = m.vector(POSITION);
        let landed = m.carry();
        let carried = m.vector(POSITION) != before_carry;
        m.things();
        quiet += 1;
        if m.played {
            let animation = m.get(ME + CLIP, 2) as usize;
            out.clips.push((tick, animation, m.get(ME + TICK, 2), i32::from(m.get(ME + BLEND, 2) as u16 as i16)));
            quiet = 0;
        }
        if let Some(hit) = m.hit {
            out.hits.push((tick + m.get(ME + HIT, 1) + 1, hit));
            quiet = 0;
        }
        // as it moved, not as its speed says: a speed counts only while the code uses it
        let moved: [i32; 3] = std::array::from_fn(|i| diff(m.vector(POSITION), place, i));
        let mut pull = m.vector(PULL);
        let expected: [i32; 3] =
            std::array::from_fn(|i| before.0.get(i).zip(before.1.get(i)).map_or(0, |(a, b)| a.wrapping_add(*b)));
        if moved != expected || pull != before.1 && moved != [0; 3] {
            if moved == [0; 3] {
                pull = [0; 3];
            }
            out.motion.push((tick, units(moved), units(pull)));
            if carried {
                out.straight.push(tick);
            }
            quiet = 0;
        }
        before = (moved, if moved == expected { before.1 } else { pull });
        if landed {
            out.lands = Some(tick);
            break;
        }
        // nothing more comes: the code waits for the other one, or the fighter lies on the ground
        if ended && quiet > 60 && m.vector(POSITION).get(1).is_some_and(|&y| y >= 0 || s.air) {
            break;
        }
    }
    // what was thrown goes on without its fighter, who stands again
    m.put(ME + CLIP, 2, 1);
    for tick in m.tick + 1..=m.tick + TICKS {
        m.tick = tick;
        m.over = false;
        m.things();
    }
    out.things = m.things.into_iter().map(|t| t.1).filter(|t| !t.hits.is_empty()).collect();
    out
}

/// Ahead, up and to the side.
fn units(v: [i32; 3]) -> [f64; 3] {
    let [ahead, down, side] = v.map(|v| f64::from(v) / 65536.);
    [ahead, 0. - down, side]
}

fn diff(a: [i32; 3], b: [i32; 3], i: usize) -> i32 {
    a.get(i).zip(b.get(i)).map_or(0, |(a, b)| a.wrapping_sub(*b))
}

impl<'a> Machine<'a> {
    fn new(program: &'a [u8], file: &'a Image) -> Self {
        Self {
            program,
            file,
            ram: BTreeMap::new(),
            r: [0; 32],
            high: 0,
            low: 0,
            tick: 0,
            over: false,
            hit: None,
            played: false,
            things: vec![],
            struck: None,
            turned: BTreeMap::new(),
        }
    }
    fn begin(&mut self, s: Start) {
        for (at, v) in
            [(0x144, OTHER), (0x148, OTHER), (0x264, SHARED), (0x268, SHARED), (0x26c, SHARED), (0x270, SHARED)]
        {
            self.put(ME + at, 4, v);
        }
        for at in [0x274, 0x278, 0x27c] {
            self.put(ME + at, 4, SHARED);
        }
        self.put(GLOBAL.0, 4, GLOBAL.1);
        self.put(OTHER + 0x144, 4, ME);
        self.put(OTHER + 0x148, 4, ME);
        self.put(OTHER + 0x136, 2, 1);
        // the other one stands far away; who starts in the air is well above the ground (down is up)
        self.put(OTHER + POSITION, 4, 4000 << 16);
        if s.air {
            self.put(ME + POSITION + 4, 4, (-20_000i32 << 16).cast_unsigned());
            self.put(ME + PULL + 4, 4, 9 << 16);
        }
        self.put(ME + STANCE, 1, s.stance.into());
        self.play(s.animation as u32, i32::from(s.blend).cast_unsigned(), s.start.into());
        self.put(ME + CLOCK, 4, u32::from(s.start).wrapping_sub(s.blend.unsigned_abs().into()));
        self.put(ME + 4, 1, 1);
        self.bones();
    }
    fn play(&mut self, animation: u32, blend: u32, from: u32) {
        self.put(ME + CLIP, 2, animation);
        self.put(ME + BLEND, 2, blend);
        self.put(ME + TICK, 2, from);
    }
    /// The clip goes on by a tick; whether it is at its end.
    fn advance(&mut self, clip: &dyn Fn(usize) -> Option<(u32, bool)>) -> bool {
        self.put(ME + CLOCK, 4, self.get(ME + CLOCK, 4).wrapping_add(1));
        // (one below zero blends as long, but leaves out the first pose's step)
        let blend = u32::from((self.get(ME + BLEND, 2) as u16 as i16).unsigned_abs()) % 100;
        if blend > 0 {
            self.put(ME + BLEND, 2, blend - 1);
            return false;
        }
        let tick = self.get(ME + TICK, 2) + 1;
        let (ticks, round) = clip(self.get(ME + CLIP, 2) as usize).unwrap_or((1, false));
        self.put(ME + TICK, 2, if round && ticks > 0 { tick % ticks } else { tick.min(ticks) });
        !round && tick >= ticks
    }
    /// What the program does with a fighter's speed after its code, by the mode that this chose. Whether it lands.
    fn carry(&mut self) -> bool {
        let mode = self.get(ME + MODE, 1);
        if !matches!(mode, 2 | 3 | 4 | 6 | 8 | 10) {
            return false;
        }
        let old = self.vector(SPEED);
        if mode != 3 {
            self.add(SPEED, PULL);
        }
        let new = self.vector(SPEED);
        // a slide is over when it would turn back
        let back = |i: usize| old.get(i).zip(new.get(i)).is_some_and(|(&a, &b)| a != 0 && a.signum() != b.signum());
        if mode == 10 && (back(0) || back(2)) {
            self.put(ME + MODE, 2, 0);
            for at in (SPEED..SPEED + 24).step_by(4) {
                self.put(ME + at, 4, 0);
            }
            return false;
        }
        self.add(POSITION, SPEED);
        let height = ME + POSITION + 4;
        let below = matches!(mode, 2 | 4 | 6 | 8) && self.get(height, 4).cast_signed() >= 0;
        if below {
            self.put(height, 4, 0);
        }
        below && mode != 4
    }
    /// The bones, about where the fighter is.
    fn bones(&mut self) {
        for bone in 0..15 {
            // (each bone's data holds its place from 0x74 on)
            let data = THINGS.0 - 0x800 + bone * 0x80;
            self.put(ME + 0x80 + 4 * bone, 4, data);
            let far = APART.map(|v| (bone.cast_signed() + 1) * v);
            for (i, way) in [(0, far[0]), (4, -far[1]), (8, 0)] {
                let v = self.get(ME + POSITION + i, 4).cast_signed() >> 16;
                self.put(data + 0x74 + i, 4, v.wrapping_add(way).cast_unsigned());
            }
        }
    }
    /// A tick of all things.
    fn things(&mut self) {
        self.bones();
        for n in 0..THINGS.2 {
            let Some((old, mut thing)) = self.things.get_mut(n as usize).map(std::mem::take) else { return };
            let o = THINGS.0 + n * THINGS.1;
            let first = thing.at == 0;
            let kind = self.get(o + 2, 1);
            let code = self.whole(self.file.base as u32 + KINDS + 4 * kind);
            let alive = self.get(o, 1) != 0
                && (code as usize).checked_sub(self.file.base).is_some_and(|c| c < self.file.data.len());
            self.struck = None;
            let place = |m: &Self| [0, 4, 8].map(|i| m.get(o + THING_POSITION + i, 4).cast_signed());
            let before = place(self);
            if alive && !self.call_with(code, [o, ME]) {
                self.put(o, 1, 0);
            }
            let now = place(self);
            if alive && first {
                thing.at = self.tick;
                let me = self.vector(POSITION);
                // (the places are of 16 bits: the difference is right even where they are too high)
                let mut far: [i32; 3] = std::array::from_fn(|i| diff(now, me, i));
                for ((v, bones), (way, apart)) in
                    far.iter_mut().zip(&mut thing.bones).zip([(1, APART[0]), (-1, APART[1])])
                {
                    let at = i32::from((way * (*v >> 16)) as i16).rem_euclid(1 << 16);
                    let between = HANDS.iter().map(|&b| (b as i32 + 1) * apart).sum::<i32>() / 2;
                    let n = (at + apart / 2) / apart;
                    let from = if (at - between).abs() <= apart / 6 {
                        *bones = HANDS.to_vec();
                        between
                    } else if (1..16).contains(&n) {
                        bones.push(n as usize - 1);
                        n * apart
                    } else {
                        continue;
                    };
                    *v = (way * i32::from((at - from) as i16)) << 16;
                }
                thing.place =
                    [0, 8].iter().any(|i| self.ram.contains_key(&(o + THING_POSITION + i))).then(|| units(far));
            }
            if alive && let Some(hit) = self.struck {
                thing.hits.push((self.tick + self.get(o + THING_HIT, 1) + 1, hit));
            }
            if alive && self.get(o + THING_ARMED, 1) != 0 {
                thing.until = self.tick;
            }
            let moved: [i32; 3] = std::array::from_fn(|i| diff(now, before, i));
            if alive && !first && moved != old {
                thing.motion.push((self.tick, units(moved), [0.; 3]));
            }
            if let Some(t) = self.things.get_mut(n as usize) {
                *t = (if first { [0; 3] } else { moved }, thing);
            }
        }
    }
    fn add(&mut self, to: u32, what: u32) {
        for i in [0, 4, 8] {
            let v = self.get(ME + to + i, 4).wrapping_add(self.get(ME + what + i, 4));
            self.put(ME + to + i, 4, v);
        }
    }
    fn vector(&self, at: u32) -> [i32; 3] {
        [0, 4, 8].map(|i| self.get(ME + at + i, 4).cast_signed())
    }
    fn motion(&self) -> ([i32; 3], [i32; 3]) {
        (self.vector(SPEED), self.vector(PULL))
    }

    fn whole(&self, at: u32) -> u32 {
        if let Some(&v) = self.ram.get(&at) {
            return v;
        }
        let at = at as usize;
        let from = |d: &[u8], base: usize| word(d, at.checked_sub(base)?).ok().map(|w| w as u32);
        from(&self.file.data, self.file.base).or_else(|| from(self.program, PROGRAM)).unwrap_or(0)
    }
    /// A value of 1, 2 or 4 bytes, without its sign.
    fn get(&self, at: u32, size: u32) -> u32 {
        let v = self.whole(at & !3) >> (8 * (at & 3));
        match size {
            1 => v & 0xff,
            2 => v & 0xffff,
            _ => v,
        }
    }
    fn put(&mut self, at: u32, size: u32, v: u32) {
        let (shift, mask) = (
            8 * (at & 3),
            if size == 1 {
                0xff
            } else if size == 2 {
                0xffff
            } else {
                u32::MAX
            },
        );
        let old = self.whole(at & !3);
        self.ram.insert(at & !3, old & !(mask << shift) | (v & mask) << shift);
    }
    fn reg(&self, i: u32) -> u32 {
        self.r.get(i as usize & 31).copied().unwrap_or(0)
    }
    fn set(&mut self, i: u32, v: u32) {
        if let Some(r) = self.r.get_mut(i as usize & 31).filter(|_| i & 31 != 0) {
            *r = v;
        }
    }

    /// One call of the state's code. False: it does something this cannot follow.
    fn call(&mut self, code: u32, argument: u32) -> bool {
        self.call_with(code, [ME, argument])
    }
    fn call_with(&mut self, code: u32, [a, b]: [u32; 2]) -> bool {
        self.r = [0; 32];
        for (i, v) in [(4, a), (5, b), (29, STACK), (31, BACK)] {
            self.set(i, v);
        }
        let mut pc = code;
        for _ in 0..STEPS {
            if pc == BACK || self.over {
                return true;
            }
            let inside = (pc as usize).checked_sub(self.file.base).is_some_and(|o| o < self.file.data.len());
            if !inside && self.reg(31) != pc && !self.own(pc) {
                pc = self.reg(31);
                continue;
            }
            let Some(next) = self.instruction(pc) else { return false };
            pc = next;
        }
        false
    }
    /// A function of the program: true, to be run; else it is done.
    fn own(&mut self, f: u32) -> bool {
        // (or inside one: they call nothing)
        if RUN.iter().any(|&(start, size)| (start..start + size).contains(&f)) {
            return true;
        }
        let [a0, a1, a2, a3] = [4, 5, 6, 7].map(|i| self.reg(i));
        match f {
            END => self.over = true,
            PLAY => {
                self.play(a1 & 0xffff, a2 & 0xffff, a3 & 0xffff);
                self.played = true;
            }
            STRIKE => {
                self.hit = Some(a1 as u8);
                let from = self.first(a1);
                self.put(ME + HIT, 1, from);
            }
            THING if self.things.len() < THINGS.2 as usize => {
                let o = THINGS.0 + self.things.len() as u32 * THINGS.1;
                self.things.push(Default::default());
                self.put(o + 0x2c, 4, o + 0x200);
                self.set(2, o);
                return false;
            }
            THING_STRIKES => {
                self.struck = Some(a2 as u8);
                let list = self.whole(self.file.base as u32 + 0x10).wrapping_add((a2 & 0xff) * 0x14);
                for i in (0..0x14).step_by(4) {
                    self.put(a0 + THING_HIT + i, 4, self.whole(list.wrapping_add(i)));
                }
                self.put(a0 + THING_ARMED, 1, 1);
            }
            THING_ENDS => self.put(a0, 1, 0),
            MODEL => self.put(a0.wrapping_add(BONE_MODEL), 4, a2 & 0xff),
            MATRIX => {
                self.turned.insert(a1, self.get(a0.wrapping_add(2), 2) & 0xfff);
            }
            TURN => {
                let angle = f64::from(self.turned.get(&a0).copied().unwrap_or(0)) * std::f64::consts::TAU / 4096.;
                let (sin, cos) = angle.sin_cos();
                let [x, y, z] = [0, 4, 8].map(|i| self.get(a1.wrapping_add(i), 4).cast_signed());
                let [a, b] = [x, z].map(f64::from);
                let around = [(a * cos + b * sin).round() as i32, y, (b * cos - a * sin).round() as i32];
                for (i, v) in [0, 4, 8].into_iter().zip(around) {
                    self.put(a2.wrapping_add(i), 4, v.cast_unsigned());
                }
            }
            _ => {}
        }
        self.set(2, 0);
        false
    }
    /// The first tick of a hit.
    fn first(&self, hit: u32) -> u32 {
        let list = self.whole(self.file.base as u32 + 0x10);
        self.get(list.wrapping_add((hit & 0xff) * 0x14), 1)
    }

    /// Runs what is at `pc` (and what follows a jump); where it goes on.
    fn instruction(&mut self, pc: u32) -> Option<u32> {
        let w = self.whole(pc);
        let (s, t) = (self.reg(w >> 21), self.reg(w >> 16));
        let there = pc.wrapping_add(4).wrapping_add_signed(i32::from(w as u16 as i16) * 4);
        let far = pc & 0xf000_0000 | (w & 0x3ff_ffff) << 2;
        let sign = s.cast_signed();
        let (jumps, to) = match (w >> 26, w & 63) {
            (0, 8) => (true, s),
            (0, 9) => {
                self.set(w >> 11, pc + 8);
                (true, s)
            }
            (1, _) => ((sign < 0) != (w >> 16 & 1 != 0), there),
            (2, _) => (true, far),
            (3, _) => {
                self.set(31, pc + 8);
                (true, far)
            }
            (4, _) => (s == t, there),
            (5, _) => (s != t, there),
            (6, _) => (sign <= 0, there),
            (7, _) => (sign > 0, there),
            _ => {
                self.plain(w)?;
                return Some(pc + 4);
            }
        };
        self.plain(self.whole(pc + 4))?;
        Some(if jumps { to } else { pc + 8 })
    }
    /// An instruction that does not jump.
    fn plain(&mut self, w: u32) -> Option<()> {
        let (s, t, low) = (self.reg(w >> 21), self.reg(w >> 16), w & 0xffff);
        let signed = i32::from(low as u16 as i16).cast_unsigned();
        let (shift, at) = (w >> 6 & 31, s.wrapping_add(signed));
        let (a, b) = (s.cast_signed(), t.cast_signed());
        let (to, v) = match (w >> 26, w & 63) {
            (8 | 9, _) => (w >> 16, at),
            (10, _) => (w >> 16, u32::from(a < signed.cast_signed())),
            (11, _) => (w >> 16, u32::from(s < signed)),
            (12, _) => (w >> 16, s & low),
            (13, _) => (w >> 16, s | low),
            (14, _) => (w >> 16, s ^ low),
            (15, _) => (w >> 16, low << 16),
            (32, _) => (w >> 16, i32::from(self.get(at, 1) as u8 as i8).cast_unsigned()),
            (33, _) => (w >> 16, i32::from(self.get(at, 2) as u16 as i16).cast_unsigned()),
            (35, _) => (w >> 16, self.get(at, 4)),
            (36, _) => (w >> 16, self.get(at, 1)),
            (37, _) => (w >> 16, self.get(at, 2)),
            (40 | 41 | 43, _) => {
                self.put(at, [1, 2, 0, 4].get(w as usize >> 26 & 3).copied().unwrap_or(4), t);
                return Some(());
            }
            (0, f) => (
                w >> 11,
                match f {
                    0 => t << shift,
                    2 => t >> shift,
                    3 => (b >> shift).cast_unsigned(),
                    4 => t << (s & 31),
                    6 => t >> (s & 31),
                    7 => (b >> (s & 31)).cast_unsigned(),
                    // (a division by zero stops the console: `break`)
                    13 => return None,
                    16 => self.high,
                    18 => self.low,
                    24..=27 => {
                        (self.high, self.low) = match f {
                            24 => parts((i64::from(a) * i64::from(b)).cast_unsigned()),
                            25 => parts(u64::from(s) * u64::from(t)),
                            26 if b != 0 => (a.wrapping_rem(b).cast_unsigned(), a.wrapping_div(b).cast_unsigned()),
                            27 if t != 0 => (s % t, s / t),
                            _ => (s, u32::MAX),
                        };
                        return Some(());
                    }
                    32 | 33 => s.wrapping_add(t),
                    34 | 35 => s.wrapping_sub(t),
                    36 => s & t,
                    37 => s | t,
                    38 => s ^ t,
                    39 => !(s | t),
                    42 => u32::from(a < b),
                    43 => u32::from(s < t),
                    _ => return None,
                },
            ),
            _ => return None,
        };
        self.set(to, v);
        Some(())
    }
}

fn parts(v: u64) -> (u32, u32) {
    ((v >> 32) as u32, v as u32)
}

#[test]
fn a_jump_lands() {
    // at its first tick: up by 100, down by 50 more each tick, and the program carries it until it lands
    let code: [u32; 14] = [
        0x9082_0005, // lbu v0, 5(a0)
        0,
        0x1440_0009, // bnez v0, the end
        0x2442_0001, // addiu v0, v0, 1
        0xa082_0005, // sb v0, 5(a0)
        0x3c02_ff9c, // lui v0, -100
        0xac82_0180, // sw v0, 0x180(a0)
        0x3c02_0032, // lui v0, 50
        0xac82_0190, // sw v0, 0x190(a0)
        0x2402_0006, // li v0, 6
        0x03e0_0008, // jr ra
        0xa482_013c, // sh v0, 0x13c(a0)
        0x03e0_0008, // jr ra
        0,
    ];
    let file = Image { data: code.iter().flat_map(|w| w.to_le_bytes()).collect(), base: 0x800c_e000 };
    let start = Start { code: 0x800c_e000, argument: 0, animation: 1108, blend: 3, start: 0, stance: 0, air: false };
    let r = run(&[], &file, start, &|_| Some((30, false)));
    assert_eq!(r.motion, [(1, [0., 50., 0.], [0., -50., 0.])]);
    assert_eq!((r.lands, r.end, r.clips.len()), (Some(3), None, 0));
}

#[test]
fn a_shot_flies() {
    // the state's: at its first tick a thing of kind 0
    let state: [u32; 14] = [
        0x9082_0005, // lbu v0, 5(a0)
        0,
        0x1440_000a, // bnez v0, the end
        0x03e0_8021, // move s0, ra
        0x2402_0001, // li v0, 1
        0xa082_0005, // sb v0, 5(a0)
        0x0c01_0944, // jal THING
        0,
        0x2403_0001, // li v1, 1
        0xa043_0000, // sb v1, 0(v0)
        0x0200_0008, // jr s0
        0,
        0x03e0_0008, // jr ra
        0,
    ];
    // the thing's: hit 0 at the first tick, at the hand (bone 4), then ahead by 100 a tick
    let thing: [u32; 20] = [
        0x03e0_8021, // move s0, ra
        0x9082_0005, // lbu v0, 5(a0)
        0,
        0x1440_000b, // bnez v0, the way
        0x2442_0001, // addiu v0, v0, 1
        0xa082_0005, // sb v0, 5(a0)
        0x8ca2_0090, // lw v0, 0x90(a1)
        0,
        0x8c43_0074, // lw v1, 0x74(v0)
        0x8c42_0078, // lw v0, 0x78(v0)
        0xa483_0036, // sh v1, 0x36(a0)
        0xa482_003a, // sh v0, 0x3a(a0)
        0x0c00_db93, // jal THING_STRIKES
        0x0000_3021, // move a2, zero
        0x0200_0008, // jr s0
        0,
        0x9482_0036, // the way: lhu v0, 0x36(a0)
        0x2442_0064, // addiu v0, v0, 100
        0x0200_0008, // jr s0
        0xa482_0036, // sh v0, 0x36(a0)
    ];
    // the file: the hits' and the first kind's address, a hit from its tick 5 on, the code
    let base = 0x800c_e000u32;
    let mut words: Vec<u32> = (0..32)
        .map(|i| match i {
            4 => base + 0x40,
            12 => base + 0x80 + 4 * state.len() as u32,
            16 => 5,
            _ => 0,
        })
        .collect();
    words.extend(state.iter().chain(&thing));
    let file = Image { data: words.iter().flat_map(|w| w.to_le_bytes()).collect(), base: base as usize };
    let start =
        Start { code: base as usize + 0x80, argument: 0, animation: 1107, blend: 3, start: 0, stance: 0, air: false };
    let r = run(&[], &file, start, &|_| Some((30, false)));
    let place = Thing {
        bones: [vec![4], vec![4]],
        place: Some([0.; 3]),
        at: 1,
        until: 0,
        hits: vec![(7, 0)],
        motion: vec![(2, [100., 0., 0.], [0.; 3])],
    };
    assert_eq!(
        r.things.iter().map(|t| (t.at, &t.bones, t.place, &t.hits)).collect::<Vec<_>>(),
        [(place.at, &place.bones, place.place, &place.hits)]
    );
    assert_eq!(r.things.first().map(|t| &t.motion), Some(&place.motion));
}
