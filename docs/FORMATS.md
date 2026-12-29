# The disc's formats

What the converter knows of the files of Rival Schools: United by Fate, disc 1 (PlayStation, USA, SLUS-00681), worked out
from the data and from the program `SLUS_006.81` (loaded at 0x80010000, after a header of 0x800 bytes). Everything is
little-endian unless it says otherwise, offsets are in bytes, addresses are the program's, 4096 is a full turn, y points
down, a tick is 1/60 second.

`NN` is a fighter's number, 01 to 24 (`FIGHTERS` in `fighter.rs`; 21 to 24 are 3, 5, 8 and 14 in other clothes), `SS` an
arena's, 01 to 12.

| File | Content |
|---|---|
| `PLNN0.BIZ` | textures: the body (0), effects (0x5800), two faces (0xe000, 0xe800) |
| `PLNN1.BIZ` | the fighter: data, clips (0xc000), models (0x24000), its own code (0x37000); loaded at 0x800ce000 |
| `PLNN3.BIZ` | what it does as a partner: team-up attacks, clips (0x4000); loaded at 0x8014c000 |
| `COMMOT.BIZ` | the clips all fighters share |
| `PLNNS.BIZ`, `PPNNS.BIZ`, `PQNNS.BIZ`, `COMSND.BIZ` | sounds: a table and banks |
| `CSTSS.BIZ` | an arena: a sound bank (0), the backdrop's tiles (0x11800), its texture (0x13000) |
| `CEFT*.BIZ`, `CHGKAO.BIZ` | effect sheets; faces |
| `EV*P.BIZ`, `ED*.BIZ` | the story's scenes and the endings: a SEP file, then pictures |
| `EV.VAB`, `ED.VAB` | the instruments of their tunes |
| `ALOAD*`, `CDD*`, `VS*`, `VE*`, `SELP*`, `MENU`, `TITLE`, ... | pictures of the interface |
| `DAT3/*.XAS` | XA sound, 8 or 16 channels a file, one track each: `COMN*` music, `EV*` and `END*` speech |
| `DAT4/*.STR` | movies: 20 pictures a second, 15 in `MOVIE0` |

## Packed files (`disc.rs`)

`.BIZ` and `.TIZ` are packed, but for the sound banks (`*S.BIZ`, `COMSND.BIZ`). A u16 of flags, then for each of its bits,
from the top, one u16: as it is (0), or a copy (1): the top 5 bits how many units (0: the next u16 says), the low 11 how
many units back (0: that many zeros). A copy of 0 units from 0 back is the end.

Pictures are standard TIM blocks between other data; the converter searches every file for them (`pictures.rs`).

## Models (`model.rs`)

A u32 count, u32 offsets from there; one model per bone (15 to 20), then those the game puts in their place at times
(hands, faces). A model is eight lists, each a u32 count and records: textured flat triangles and quads, smooth ones, then
the same untextured. A record begins with two ready GPU packets (one per frame buffer), then its vertices (4 x i16; a
quad's fourth follows the third) and normals. The sizes are in `KINDS`. The body's four costumes are the four rows of its
palette (y 496 to 499).

What lies between the bones (elbows, knees, skirts, coats, ties, hair) is drawn by each fighter's own code from tables of
points in its file: the addresses are in `soft.rs`.

### What swings (`soft.rs`)

Each cloth has a setup function and one that goes on by a tick, in the fighter's file. `soft.rs` runs the setup and reads
the pieces it leaves: a word of state, then for each piece 96 or 140 bytes (as chains, a piece hanging on the one before it).

| At | |
|---|---|
| +20 | its place on its parent, 3 words |
| +64 | speed about x and y; angles about x and y, in 1/65536 turn |
| +72 | its number; whether it hangs on the one before; the angle about y it starts with |
| +78 | length; the weight's divisor; the push for a unit of speed |
| +84 | spring; damping in 1/256 |
| +88 | the most x, the least x (negated), the same for y, counted from its first angle |

The README has the rules. The weight's push is 7524 over the divisor. Tiffany's ribbon has no weight, and springs of 1/256;
Hyo's ponytail twice the weight, a sixteenth of the push, and springs of 1/4096. The first two chains of Hinata's and
Sakura's skirts are lifted by bones 12 and 9; they and Kyosuke's coat keep the second piece of those chains straight while
the first is at its limit. Sakura's skirt also ties each chain to the next, with a strength of `96 / length`: 0 in whole
numbers, so they are not tied.

### What a fighter holds and wears (`code.rs`)

Word 0x14 of a fighter's own file, and of its partner file, is a function that looks at the clip and its tick and gives a
bone another model (0x80033634 of the program), or hangs a weapon on another bone, at another place. `code::looks` runs it
for each tick of each clip.

## Clips (`anim.rs`)

A bank is a table of up to 64 categories, each a table of offsets of up to 100 clips: an animation number is bank x 1000 +
category x 100 + place, with bank 0 common, 1 the fighter's (or the partner's in `PLNN3`), 2 the opponent's use of it.

A clip is two offsets. **Steps**, 8 bytes: u32 pose, u8 ticks in the low 6 bits, the top 2: 0 a step, 1 the end, 2 another
clip follows (the u32 is its offset). The first pose is absolute, the others are added over their ticks. **Events**, 2
bytes: a code, then ticks since the last (6 bits; 0x40 the last). Codes with the top bit play sound `code & 63`: below 32
one of the common table, else, less 32, one of the fighter's.

A **pose** is six i16 (the step ahead, up and sideways; the hip's place) and 45 values of 12 bits, from the top bit, whose
lowest is not used (so 11): x, y, z for each of 15 bones. A bone is turned by Rx·Ry·Rz.

**Portraits**, by the life bar (`PLNN0`) and in `CHGKAO.BIZ` (two for each of 26 people), come without colours. Those are
16-colour palettes in `CEFT1.BIZ` (0x10800, from y 500): 15 + the fighter's number, up to 18; then 37, 36, 42, 44, 41, 43
and, for the two who do not fight, 40 and 39. These eight were matched by eye.

## Moves (`moves.rs`)

`PLNN1` begins with u32 addresses: 1 the command list, 2 sizes of blows, 3 the size of what can be hit, 4 the hits.

**Command**, 0x24 bytes; -1 ends the list:

| Offset | Content |
|---|---|
| 0x00 | i16 id |
| 0x02 | u16 flags: 0x100 the list at 0x1c is part of this one, 0x800 out of a guard, 0x8000 movement |
| 0x06 | u16 priority |
| 0x08 | u32 the input's value: a bit a button and direction, or the address of a motion |
| 0x0c | u8 kind of input; u8 length of the motion; for a cancel, u8 first tick (255: at the end) and u8 how many |
| 0x10 | u32 conditions: bits 0-3 own stance (standing, crouching, airborne, down), 8-11 the opponent's, 29 and 31 one and two levels of the gauge |
| 0x1c | u32 state (top byte 0xff: one of the program's, table 0x8007fcd8) |

**State**, 0x14 bytes: u16 animation, i8 blend (its size + 3 ticks to the clip's first pose; 100 added: another way), u8 the
clip's tick to start from, u8 hit (0, 255: none), u8 stance, u16 speed, u32 code and u32 its argument, u32 the list of
cancels. A hit's clock starts with the blend, so the first tick that hits is the hit's first tick + blend - start: the
manifest's `startup`. (After a few common states the blend is as written, without the 3.)
A clip's first pose has a step of its own (and one started midway all the steps up to there): it is walked during the blend,
unless the blend is below zero, or is 0 from tick 0 (0x8004431c). The manifest marks those clips `stays`.

**A state's code** is called once a tick with the fighter and the argument. `code.rs` runs it, and the manifest gives what
it does by ticks from the state's start (1 is the first): `then`, the clips after the first ({`clip`, its tick to `start`
from, `at`, `blend`}); `hits`, more blows ({`at`: the first tick that hits, `hit`}); `motion`, how far each tick moves the
fighter ({`at`, `step`, `pull`: what each tick adds to the step}; ahead, up, to the side, 1000 to a metre;
`straight`: the way it had at first, even if the fighter turns); `turns`, the ticks [from, to] in which it turns to the
other one, by 230 of 4096 a tick (+0x13e); `end`, when it ends by itself, or `lands`, when it comes down and common clip 110 follows. Of the fighter's memory: +0x05 the code's own
step, +0x50 the place (16.16, y down), +0xe0 0 when the clip has ended, +0x134 the animation, +0x138 its tick, +0x13a the blend,
+0x13c how the program moves it (3 as its speed says; 4 falling, and stopped by the ground; 2, 6 and 8 falling until it
lands; 10 sliding to a stop), +0x168 the stance, +0x17c the speed, +0x18c what is added to it, +0x19c the clock, +0x22c
the hit.

**Things**, what a move throws or swings (a ball, a bat), are made by 0x80042510 and have code of their own: a function for
each kind, from the file's word 0x30 on, called once a tick with the thing and its fighter. The manifest's `things` have
the tick each appears `at` and the last one it can hit in if it meets nothing (`until`); its `place` there, ahead, up and to
the side of the fighter's, or from the middle of the `bones` named for ahead and for up (null: it is held, and moves
with a bone); and `hits` and `motion` as a state has them. Their hits' bone 0 is the thing itself. Of a thing's memory:
+0x02 the kind, +0x34 the place, +0x40 the speed, +0x4c what is added to it, +0x58 the hit, +0x6c whether it can hit.

The program's functions are in tables at 0x8007fddc (+0 end, +4 a hit, +0x5c a clip, +0x2c move) and 0x8007e540.

Where the argument is a throw: u32 address of the thrown one's state, u32, u32 address of a script of {i16 tick,
i16 value, u32 what}, -1 at the end; 0xff000001 and 0xff000005 are damage, in the value's low byte. A grab is a move with
a throw among its cancels, taken when it has caught someone.

A cancel without a command that is not a throw is taken by itself when the blow has landed (a combination that goes on
alone): what it does is its `move`, with a move's names.

**Hit**, 0x14 bytes: first tick, ticks, damage, reaction, stun, guard (0x80 only standing, 0x40 only crouching, both:
none), lift (signed), angle, push, height, two bones (4 bits each, 15 none), a size for each, ..., at 0x0e effect, sound,
-, gauge, hits (low 4 bits + 1; high 4: again), interval. A size is u16 radius, up and down: an upright cylinder about the bone.
The meaning of `reaction`, `angle`, `height`, `effect` and `gauge` beyond their names is not worked out: they are the raw
values.

In the manifest, `hurt` is the cylinder about each of the bones that can be hit, and `defence` how much of each hit a
fighter takes off, in 32nds (0x8007f54c). `common`, `own` and `team` are the banks of clips.

## Arenas (`arena.rs`)

The **floor** is 12 x 12 cells of 2048 units, repeated without end: tables of {u8 tile, u8 palette} at 0x80080734, for
arenas 2 to 4 at 0x80080854, 0x80080974 and 0x80080a94. A tile is 64 x 64 pixels at u 192, v 64 x tile of texture page 27;
the palette is at x 16 x (palette + 16), y 487. Arenas 6, 8, 10 and 11 have six palettes a tile, by distance.

The **backdrop** (0x800806fc: address of u16 width, height, i16 offsets) is 32 x 8 tiles of 32 x 32 pixels, 4 bytes each:
bits 2-7 u, 7-9 v, 10-14 the texture page, then a u16 palette; 0 is empty. A full turn of the camera is 2048 pixels: the
picture is seen twice.

**Objects** (0x80082e70: count, then slot, kind, argument). Kind 37 are signs that stand on the backdrop (0x8008278c), drawn
into it here. Not converted: 7 fence, 8 birds, 9 snow, 10 lines, 13 hovering sprites, 15 rain, 18 lens flare, 35 palette
cycling (0x800824e8), 36 timed sprites. Kind 34, the last arena's falling sprites, stands still here.

The names are those of the versus screens, in the files' order.

## Interface (`interface.rs`)

A screen loads its file's TIMs into VRAM, and its draw lists name for each sprite the texture page, the corner in it, the
size and the palette. The converter does the same and puts the pieces into one picture, with a clear line about each; the
manifest's `interface` has their corners and sizes. The places and palettes were read from the draw lists of the running
game.

| File | Holds |
| --- | --- |
| `MENU.BIZ` | The main menu, and the font of 20 by 20. At 0x42000 a picture of 256 by 984, higher than the VRAM: for each of the six entries 164 lines with its text and, at 96, 80, its picture of 104 by 83. Lines too long for a page go on below: from line 80 for the first entry, from line 57 for the next ones |
| `SELP1.BIZ` | The select screen: faces, words, badges; at 0x6800 the tiles behind it, at 0x27000 where they go: 16 by 15 pairs of the tile (bits 0-4 and 5-9 its corner in steps of 8, bits 10-11 the page after 24) and its palette |
| `SELP2.BIZ` | Three pictures for each of the 20 fighters: the portrait, the name with the school's banner above it, the school's name. The last two take their colors from `SELP1.BIZ` |
| `CEFT1.BIZ` | The bars, gauges, digits, badges and names of a fight. What fills the bars is a tile of 8 by 8, repeated through the GPU's texture window; it shimmers in four palettes, in five for each level of the vigor gauge |
| `VSP.BIZ`, `VSnn.TIZ` | The two teams before a fight; each fighter's picture is used for the main one and for the partner |
| `OVER.TIZ` | The small letters, as ASCII from the space |

## Sound (`audio.rs`)

Banks are the console's standard VAB (version 7). A **table of effects** has 256 entries of two u32: bits 0-11 the bank's
place (0 common, 1 arena or menu, 2 fighter, 4 partner, 6 more of either), 12-15 what to do (0 play, 11 stop, 15 nothing), 16-22 pan,
24-31 program; then 0-6 volume, 7-11 voice, 12-15 tone, 16-22 priority, 23 the next entry plays too, 24-30 note. Place 6 of
a `PLNNS` file is either of its two last banks: the pack has both (`_a`, `_b`).

A scene's file begins with **SEP** (big-endian): `pQES`, u16 version, then sequences: u16 number, u16 ticks per quarter,
u24 microseconds per quarter, u16 measure, u32 length, and MIDI events; controller 99 marks the repeated part (20 start, 30
end). The console plays them far below the streamed music; the pack's are 12 dB louder than that. The 215 files hold 645 sequences, 25 of them different.
