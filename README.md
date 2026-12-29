# ok_rival_schools_converter

Converts your own Rival Schools: United by Fate disc (PlayStation, USA, SLUS-00681, disc 1) into a pack of its fighters,
moves, arenas, effects, pictures, sounds, music, voices and movies in modern formats (glTF, PNG, WAV, FLAC, AVI), for
OpenKumite (an open-source 3D fighting game engine, a separate project), with an offline HTML5 gallery to look at them.

> **Unofficial.** ok_rival_schools_converter is not affiliated with, endorsed or sponsored by the game's developers or
> publishers. Rival Schools is a trademark of its owner. This repository contains no game data: you need your own legally
> obtained disc, which the converter reads on your computer. Do not ask for, or share, game files here.

## Use

```sh
cargo run --release -- gallery "Rival Schools (Disc 1).zip" out   # the pack and its gallery, about 1.2 GB
cargo run --release -- pack DISC out                              # the pack alone
cargo run --release -- gallery out                                # the gallery of a pack made before
```

Then open `out/index.html` with a double-click: it needs no server. The gallery's movies (MP4) need
[FFmpeg](https://ffmpeg.org) with H.264 (libx264) and AAC; the pack needs nothing.

DISC is any image `ok_converter_common` reads that keeps whole sectors: `.cue` / `.bin`, `.chd`, or one in a `.zip` or
`.7z`. The output folder is emptied first; one that holds anything but a finished pack of this game is refused.

## The pack

| Path | Content |
|---|---|
| `manifest.json` | `{"pack": "rival_schools", "format", "source", "fingerprint", ...}` and the lists of what follows, written last |
| `models/fighters/<id>.glb` | a fighter: its skeleton, every move as a clip, 4 costumes (`KHR_materials_variants`) |
| `models/arenas/<id>.glb` | an arena: its floor and its backdrop |
| `textures` | PNG: costumes, faces, floors, backdrops, effects, menus, portraits, loading screens, story pictures |
| `textures/interface` | the menus', the select screen's and the fight's pieces in one picture, with the manifest's `interface` naming them; what is behind the select screen |
| `sounds/<bank>` | effects and the voices of a fight, WAV |
| `music`, `music/tunes` | the streamed music, and the story's sequences rendered, FLAC |
| `voices` | the story's and the endings' speech, FLAC |
| `movies` | pictures as Motion-JPEG AVI, sound as FLAC |

The USA disc gives 24 fighters with 3,855 clips, 12 arenas, 29 effect sheets, 320 pictures, 1,415 story pictures, 752
sounds, 26 pieces of music, 25 tunes, 1,076 voice lines and 12 movies. The fields are in [src/pack.rs](src/pack.rs), the
disc's formats and the meaning of the move data in [docs/FORMATS.md](docs/FORMATS.md).

1 unit is 1000 of the game's; times are in ticks of 1/60 second. A fighter's node `travel` holds what a clip moves it over
the floor, its child `hip` the body; `bone_NN` are the game's bones, `cloth_NN` the pieces of skirts, coats, ties and
scarves, `soft` a skinned mesh of all that and the joints, `extra_N` other hands or faces, hidden by a scale of 0
(`extras.replaces` names the bone whose model gives way). A clip's `extras` hold `models` (`[tick, [names]]`: the `extra_N`
worn from that tick on), `sounds` (`[tick, id]`: below 32 an id of the bank `common`, from 32 on, less 32, one of the fighter's
`voice`), `hits` (when, where and how it hits) and `then` (the clip that follows by itself). A material's
`extras.psxBlend` is the console's blending, as glTF only has one kind.

The pack is the same bytes with any number of threads. Float maths beyond the basic operations goes through a pinned
`libm`, so that it is the same on every platform too.

Cloth and hair swing by the game's own rules, not by clips: a node that does has `extras.swing`, in metres, radians and
ticks. It turns by `Ry(y) * Rx(x)` on its parent, and goes on once a tick, parents first, `at` its angles and `v` their
speeds, 0 at first:

1. `a` is how much the step of its place (`swing.place` on its parent, or else its translation) grew since the last tick,
   times `inertia`; X and Y are its axes in the world.
2. `v.x += -a·Y - v.x * damp`, `at.x += v.x`; at an end of `x` (`[least, most]`) it stops there with a `v.x` of 0. Then
   `v.x -= at.x * spring`.
3. The same about y if there is a `y`, with `+a·X`.
4. With the axes it has now, `v.x -= gravity * Y.up`, and if there is a `y`, `v.y += gravity * X.up`.

With `thigh`, a bone, the least x is `-(π/2 + the thigh's own turn about x)` instead: a leg lifts the skirt. With `straight`
it is 0 while the piece above is at its least.

## As a library

For a pak builder (`ok_*_pak_builder`), without this crate's command line:

```toml
ok_rival_schools_converter = { git = "https://github.com/openkumite/ok_rival_schools_converter", branch = "main" }
```

```rust
pack::convert(&ctx, &disc)?; // ok_converter_common's io::Ctx and disc::Disc
```

It writes through `ok_converter_common::io::Vfs` and starts no thread when `Ctx::jobs` is 1.

## Not done yet

- Clips do not move cloth and hair: the gallery shows them at rest, and what plays the clips has to swing them (above).
- Projectiles and what else a move's own code does are not in its data: such moves have no `hit`.
- Effects are only pictures: their animation is in the program and the fighters' code.
- Arenas do not move: birds, rain, snow, passing signs, lens flare, blinking lights and the front fences are left out. The
  last arena's sprites hang still.
- The game's floor has no end; here it is 123 metres square. The backdrop stands on its edge, some pixels off the game's
  height.
- Akira's visor has no mirrored shine.
- Story scenes are their pictures, tunes and voices, not the scenes themselves: which line belongs to which scene is not
  worked out, nor are the texts.
- Tunes have no console reverb. They repeat once, then fade. All are 12 dB louder than the console plays them.
- Some interface pictures (names, school signs, HERE COMES A NEW CHALLENGER) are grey: the program sets their colours.
- What a move's own code does (`then`, `hits`, `motion`, `things`) is found by running it alone: with nobody hit, and the
  sparks and sounds it calls for left out. A move that starts in the air is run from far above the ground.
- 19 throws have no `damage`: their own code deals it.
- Moves have no names in the files read so far: they are listed by their command.
- The second disc (Evolution), and other releases of the game.

## Checks

`sh check.sh` runs formatting, clippy, the tests and `cargo deny`; the git hooks and CI run it. The library has no
`unsafe`, and clippy denies `unwrap`, `expect` and `panic!` in it: the disc is untrusted data. The tests that need the disc
do nothing without it:

```sh
RIVAL_SCHOOLS_DISC="/path/to/game.cue" sh check.sh   # also: the whole disc, 3 threads and 8, and damaged files
```

## Releases

A tag `vX.Y.Z` (Cargo.toml's version) publishes a release: `rivalschools_convert` for Linux (amd64, arm64), Windows and
macOS (universal), with SHA256SUMS (`.github/workflows/release.yml`).

## License

MIT ([LICENSE](LICENSE)). `gallery/three/three.js` is [three.js](https://threejs.org) 0.188 with its GLTFLoader and
OrbitControls, bundled by esbuild, MIT ([its licence](gallery/three/LICENSE)). The repository contains no data from Rival
Schools.
