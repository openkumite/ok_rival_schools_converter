//! The interface as the game itself puts it together: the files it loads for a screen in an emulated VRAM, and of each piece
//! the texture page, the corner in it, the size and the palette that its draw lists name.
use crate::bytes::u16;
use crate::vram::{self, Vram};
use crate::{disc::Files, pack::Writer};
use anyhow::{Result, ensure};
use serde_json::{Map, json};
use std::collections::BTreeSet;

/// Name, texture page, corner, size, palette's corner; all 4-bit.
type Piece = (&'static str, u16, [usize; 2], [usize; 2], [usize; 2]);

const MENU: &[Piece] = &[
    ("panel", 10, [0, 0], [160, 64], [496, 481]),
    ("panel_on", 10, [0, 0], [160, 64], [0, 481]),
    ("logo", 10, [0, 184], [96, 72], [432, 481]),
    ("arcade", 11, [112, 80], [144, 40], [464, 481]),
    ("disc", 11, [0, 120], [168, 40], [464, 481]),
    ("menu_game", 11, [168, 160], [80, 20], [448, 481]),
    ("menu_versus", 11, [72, 0], [80, 20], [448, 481]),
    ("menu_training", 11, [168, 140], [88, 20], [448, 481]),
    ("icon_game", 10, [0, 64], [48, 40], [480, 481]),
    ("icon_versus", 10, [144, 64], [48, 40], [160, 481]),
    ("icon_training", 10, [48, 64], [48, 40], [416, 481]),
    ("icon_option", 10, [96, 64], [48, 40], [320, 481]),
    ("icon_extra", 10, [0, 104], [48, 40], [384, 481]),
    // letters of 20 by 20, twelve in a row
    ("font", 12, [0, 0], [240, 160], [368, 480]),
    ("font_yellow", 12, [0, 0], [240, 160], [256, 480]),
];
const SELECT: &[Piece] = &[
    ("main_select", 29, [0, 0], [160, 64], [48, 488]),
    ("partner_select", 29, [0, 64], [160, 64], [48, 488]),
    ("frame_1p", 29, [160, 0], [48, 64], [336, 484]),
    ("frame_2p", 29, [208, 0], [48, 64], [352, 484]),
    ("arrow_up", 29, [160, 160], [24, 16], [384, 486]),
    ("arrow_down", 29, [184, 160], [24, 16], [384, 486]),
    ("school_justice", 29, [192, 112], [32, 48], [0, 484]),
    ("school_gedo", 29, [160, 112], [32, 48], [16, 484]),
    ("school_gorin", 29, [192, 64], [32, 48], [64, 484]),
    ("school_taiyo", 29, [160, 64], [32, 48], [32, 484]),
    ("school_pacific", 29, [224, 64], [32, 48], [48, 484]),
    ("school_tamagawa", 29, [224, 112], [32, 48], [80, 484]),
];
const FIGHT: &[Piece] = &[
    // the life bars' frames, left and right
    ("bar_left", 28, [0, 0], [24, 14], [128, 502]),
    ("bar_right", 28, [152, 16], [24, 14], [128, 502]),
    ("bar_left_top", 28, [24, 0], [168, 2], [128, 502]),
    ("bar_left_bottom", 28, [24, 10], [168, 3], [128, 502]),
    ("bar_right_top", 28, [0, 16], [152, 2], [128, 502]),
    ("bar_right_bottom", 28, [0, 26], [152, 3], [128, 502]),
    ("bar_middle", 28, [192, 0], [48, 15], [128, 502]),
    ("bar_middle_top", 28, [240, 0], [15, 2], [128, 502]),
    ("bar_middle_bottom", 28, [240, 10], [15, 3], [128, 502]),
    ("badge_left", 28, [216, 16], [22, 8], [128, 502]),
    ("badge_right", 28, [218, 32], [21, 8], [128, 502]),
    ("clock_left", 28, [0, 49], [47, 14], [128, 502]),
    ("clock_right", 28, [176, 16], [32, 24], [128, 502]),
    ("digits", 28, [0, 112], [160, 22], [16, 500]),
    ("score", 28, [0, 152], [160, 16], [352, 501]),
    // a round to win, and how one was won: a victory, a perfect one, a team's attack, by time, a draw, a burning vigor
    ("round", 28, [240, 200], [16, 16], [192, 500]),
    ("won", 28, [160, 112], [24, 16], [192, 500]),
    ("won_perfect", 28, [184, 112], [24, 16], [192, 500]),
    ("won_team", 28, [160, 128], [24, 16], [192, 500]),
    ("won_time", 28, [184, 128], [24, 16], [192, 500]),
    ("won_draw", 28, [160, 144], [24, 16], [192, 500]),
    ("won_vigor", 28, [184, 144], [24, 16], [192, 500]),
    // the vigor gauge
    ("vigor_left_top", 28, [0, 34], [72, 2], [0, 500]),
    ("vigor_left_bottom", 28, [0, 44], [72, 3], [0, 500]),
    ("vigor_left_end", 28, [72, 34], [15, 13], [0, 500]),
    ("vigor_right_end", 28, [88, 34], [16, 13], [0, 500]),
    ("vigor_right_top", 28, [104, 34], [72, 2], [0, 500]),
    ("vigor_right_bottom", 28, [104, 44], [72, 3], [0, 500]),
    ("levels", 28, [0, 136], [160, 16], [32, 500]),
    // the colors it runs through; and what stands for a partner who cannot come, flickering
    ("ready_0", 28, [176, 184], [80, 12], [48, 500]),
    ("ready_1", 28, [176, 184], [80, 12], [64, 500]),
    ("ready_2", 28, [176, 184], [80, 12], [80, 500]),
    ("ready_3", 28, [176, 184], [80, 12], [96, 500]),
    ("ready_4", 28, [176, 184], [80, 12], [112, 500]),
    ("static_0", 30, [40, 161], [32, 38], [384, 501]),
    ("static_1", 30, [40, 161], [32, 38], [400, 501]),
    ("static_2", 30, [40, 161], [32, 38], [416, 501]),
    ("static_3", 30, [40, 161], [32, 38], [432, 501]),
    ("max", 28, [208, 168], [48, 12], [96, 500]),
    ("badge_justice", 29, [0, 240], [24, 16], [16, 500]),
    ("badge_gedo", 29, [24, 240], [24, 16], [176, 500]),
    ("badge_gorin", 29, [48, 240], [24, 16], [144, 500]),
    ("badge_taiyo", 29, [72, 240], [24, 16], [128, 500]),
    ("badge_pacific", 29, [96, 240], [24, 16], [160, 500]),
    ("badge_tamagawa", 29, [120, 240], [24, 16], [192, 500]),
    ("down_kyosuke", 28, [0, 168], [24, 46], [16, 500]),
    ("down_batsu", 28, [24, 168], [24, 32], [16, 500]),
    ("down_hinata", 28, [0, 216], [24, 40], [16, 500]),
    ("down_shoma", 28, [72, 168], [24, 32], [16, 500]),
    ("down_natsu", 28, [96, 168], [24, 32], [16, 500]),
    ("down_roberto", 28, [120, 168], [24, 48], [16, 500]),
    ("down_roy", 28, [144, 168], [24, 32], [16, 500]),
    ("down_tiffany", 28, [208, 112], [24, 48], [16, 500]),
    ("down_boman", 28, [216, 200], [24, 32], [16, 500]),
    ("down_edge", 28, [48, 200], [24, 32], [16, 500]),
    ("down_akira", 28, [72, 200], [24, 32], [16, 500]),
    ("down_gan", 28, [96, 200], [24, 32], [16, 500]),
    ("down_hideo", 28, [48, 168], [24, 32], [16, 500]),
    ("down_kyoko", 28, [144, 200], [24, 32], [16, 500]),
    ("down_raizo", 28, [168, 200], [24, 32], [16, 500]),
    ("down_hyo", 28, [192, 200], [24, 32], [16, 500]),
    ("down_sakura", 28, [24, 200], [24, 48], [16, 500]),
    ("down_daigo", 28, [232, 80], [24, 32], [16, 500]),
    ("down_hayato", 28, [232, 112], [24, 40], [16, 500]),
];
const VERSUS: &[Piece] = &[
    ("vs", 26, [0, 0], [136, 80], [272, 481]),
    ("vs_frame", 26, [0, 104], [230, 148], [288, 481]),
    ("vs_gan", 26, [136, 0], [40, 32], [256, 481]),
    ("vs_edge", 26, [176, 0], [48, 32], [256, 481]),
    ("vs_hyo", 26, [136, 32], [40, 32], [256, 481]),
    ("vs_akira", 26, [176, 32], [64, 32], [256, 481]),
    ("vs_roy", 26, [136, 64], [40, 32], [256, 481]),
    ("vs_hinata", 26, [176, 64], [64, 32], [256, 481]),
    ("vs_natsu", 27, [0, 0], [64, 32], [256, 481]),
    ("vs_hideo", 27, [64, 0], [64, 32], [256, 481]),
    ("vs_sakura", 27, [128, 0], [80, 32], [256, 481]),
    ("vs_batsu", 27, [0, 32], [64, 32], [256, 481]),
    ("vs_shoma", 27, [64, 32], [64, 32], [256, 481]),
    ("vs_tiffany", 27, [128, 32], [72, 32], [256, 481]),
    ("vs_kyoko", 27, [0, 64], [64, 32], [256, 481]),
    ("vs_boman", 27, [64, 64], [64, 32], [256, 481]),
    ("vs_roberto", 27, [128, 64], [88, 32], [256, 481]),
    ("vs_raizo", 27, [0, 96], [64, 32], [256, 481]),
    ("vs_kyosuke", 27, [64, 96], [88, 32], [256, 481]),
    ("vs_hayato", 27, [152, 96], [80, 32], [256, 481]),
    ("vs_daigo", 27, [0, 128], [64, 32], [256, 481]),
];
/// What fills the bars: a tile of 8 by 8, repeated through a texture window, in the palettes it shimmers in, counted from
/// 0, 502 and each a picture below the last. The vigor gauge has five for each level.
const FILLS: [(&str, [usize; 2], usize, std::ops::Range<usize>); 4] = [
    ("life_left", [248, 40], 168, 5..9),
    ("life_right", [248, 56], 168, 5..9),
    ("vigor_left", [168, 168], 72, 9..59),
    ("vigor_right", [168, 184], 72, 9..59),
];
/// Letters of 8 by 8, sixteen in a row, as ASCII from the space.
const LETTERS: &[Piece] =
    &[("small", 31, [0, 16], [128, 48], [208, 511]), ("small_pink", 31, [0, 16], [128, 48], [288, 511])];

/// What the menu says of its entries: their place in the file, the palette of the picture beside the text, and where the
/// ends of the lines are that do not fit into a page: their first line, and how many.
const ABOUT: [(&str, usize, usize, [usize; 2]); 5] = [
    ("game", 0, 1, [80, 80]),
    ("versus", 1, 9, [57, 25]),
    ("training", 2, 25, [57, 25]),
    ("option", 3, 19, [80, 0]),
    ("extra", 5, 23, [80, 0]),
];

/// The files of each screen, and its pieces.
const SCREENS: [(&str, &[Piece]); 5] =
    [("MENU.BIZ", MENU), ("SELP1.BIZ", SELECT), ("CEFT1.BIZ", FIGHT), ("VSP.BIZ", VERSUS), ("OVER.TIZ", LETTERS)];

/// The schools' colours on the select screen: the word's palette and the banner's.
const SCHOOLS: [(&str, [usize; 2], [usize; 2]); 6] = [
    ("taiyo", [192, 484], [480, 486]),
    ("gorin", [160, 484], [464, 486]),
    ("pacific", [128, 484], [16, 487]),
    ("gedo", [176, 484], [0, 487]),
    ("justice", [144, 484], [496, 486]),
    ("tamagawa", [208, 484], [32, 487]),
];
/// Of each of the 20 people of the select screen, by the fighters' numbers.
const OF: [usize; 20] = [0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 4, 4, 4, 4, 3, 5, 3, 0];
/// How wide each one's name is, and which of the select screen's faces is theirs.
const NAMES: [(usize, usize); 20] = [
    (176, 2),
    (128, 0),
    (128, 1),
    (128, 3),
    (128, 4),
    (176, 5),
    (80, 6),
    (144, 7),
    (128, 8),
    (96, 9),
    (128, 10),
    (80, 11),
    (128, 12),
    (128, 13),
    (128, 16),
    (80, 17),
    (128, 14),
    (160, 15),
    (128, 18),
    (144, 19),
];

/// The sheet's width.
const WIDTH: usize = 512;

fn load(files: &Files, name: &str) -> Result<(Vram, Vec<u8>)> {
    let (d, mut v) = (files.get(name)?, Vram::default());
    for o in crate::pictures::find(&d) {
        v.load(&d, o)?;
    }
    Ok((v, d))
}

fn cut(v: &Vram, page: u16, [x, y]: [usize; 2], [w, h]: [usize; 2], [cx, cy]: [usize; 2]) -> Vec<u8> {
    let clut = (cy << 6 | cx >> 4) as u16;
    (0..w * h).flat_map(|i| vram::rgba(v.texel(page, clut, x + i % w, y + i / w))).collect()
}

/// Puts pieces in rows below each other.
#[derive(Default)]
struct Sheet {
    px: Vec<u8>,
    at: [usize; 2],
    row: usize,
    list: Map<String, serde_json::Value>,
}
impl Sheet {
    fn add(&mut self, name: &str, [w, h]: [usize; 2], px: &[u8]) {
        // (a clear line about each, for smooth edges)
        if self.at[0] + w + 1 > WIDTH {
            self.at = [0, self.at[1] + self.row + 1];
            self.row = 0;
        }
        self.row = self.row.max(h);
        let [x, y] = self.at;
        self.px.resize(self.px.len().max((y + h + 1) * WIDTH * 4), 0);
        for (line, from) in px.chunks_exact(w * 4).enumerate() {
            let o = ((y + line) * WIDTH + x) * 4;
            if let Some(to) = self.px.get_mut(o..o + w * 4) {
                to.copy_from_slice(from);
            }
        }
        self.list.insert(name.into(), json!([x, y, w, h]));
        self.at[0] += w + 1;
    }
}

/// The texts of the menu, one below another in a picture higher than the VRAM: the game copies the entry it needs.
fn about(files: &Files, sheet: &mut Sheet) -> Result<()> {
    const AT: usize = 0x42014;
    const HIGH: usize = 164;
    let (v, d) = load(files, "MENU.BIZ")?;
    let texel = |entry: usize, [x, y]: [usize; 2], [cx, cy]: [usize; 2]| -> Result<[u8; 4]> {
        let four = u16(&d, AT + ((entry * HIGH + y) * 64 + x / 4) * 2)?;
        Ok(vram::rgba(v.at(cx + usize::from(four >> (x % 4 * 4) & 15), cy)))
    };
    for (name, i, clut, [end, lines]) in ABOUT {
        let text: Result<Vec<_>> = (0..336 * 80)
            .map(|p| match (p % 336, p / 336) {
                (x @ 0..256, y) if y < end || lines == 0 => texel(i, [x, y], [16, 482]),
                (x @ 256.., y) if y < lines => texel(i, [x - 256, end + y], [16, 482]),
                _ => Ok([0; 4]),
            })
            .collect();
        sheet.add(&format!("text_{name}"), [336, 80], text?.as_flattened());
        let picture: Result<Vec<_>> =
            (0..104 * 83).map(|p| texel(i, [96 + p % 104, 80 + p / 104], [clut * 16, 481])).collect();
        sheet.add(&format!("picture_{name}"), [104, 83], picture?.as_flattened());
    }
    Ok(())
}

pub fn convert(files: &Files, w: &mut Writer) -> Result<()> {
    let mut sheet = Sheet::default();
    for (file, pieces) in SCREENS {
        let (v, _) = load(files, file)?;
        for &(name, page, at, size, clut) in pieces {
            sheet.add(name, size, &cut(&v, page, at, size, clut));
        }
    }
    about(files, &mut sheet)?;
    let (v, _) = load(files, "CEFT1.BIZ")?;
    for (name, [x, y], wide, palettes) in FILLS {
        let texel = |clut: usize, p: usize| {
            vram::rgba(v.texel(28, (((502 + clut / 32) << 6) | (clut % 32)) as u16, x + p % wide % 8, y + p / wide))
        };
        let px: Vec<_> = palettes.clone().flat_map(|clut| (0..wide * 8).flat_map(move |p| texel(clut, p))).collect();
        sheet.add(name, [wide, 8 * palettes.len()], &px);
    }
    // the fighters' names and schools on the select screen: three pictures for each, the first the portrait
    let (colours, back) = load(files, "SELP1.BIZ")?;
    let d = files.get("SELP2.BIZ")?;
    let found = crate::pictures::find(&d);
    ensure!(found.len() >= OF.len() * 3, "SELP2.BIZ has {} pictures", found.len());
    let mut seen = BTreeSet::new();
    for (n, ((three, &school), (wide, face))) in found.chunks(3).zip(&OF).zip(NAMES).enumerate() {
        // where each piece is loaded: at page 24 and 25, clear of the palettes
        let mut v = colours.clone();
        for (&o, x) in three.iter().skip(1).zip([512, 576]) {
            let (t, _) = v.load(&d, o)?;
            if let Some(im) = t.image {
                v.copy(im, (x, 256));
            }
        }
        sheet.add(&format!("name_{:02}", n + 1), [wide, 64], &cut(&v, 24, [0, 24], [wide, 64], [112, 484]));
        let at = [face / 4 * 48, face % 4 * 64];
        sheet.add(&format!("face_{:02}", n + 1), [48, 64], &cut(&v, 28, at, [48, 64], [face * 16, 492]));
        let Some((name, word, banner)) = SCHOOLS.get(school).copied() else { continue };
        if seen.insert(school) {
            sheet.add(&format!("banner_{name}"), [160, 24], &cut(&v, 24, [0, 0], [160, 24], banner));
            sheet.add(&format!("word_{name}"), [112, 16], &cut(&v, 25, [0, 0], [112, 16], word));
        }
    }
    let high = sheet.px.len() / WIDTH / 4;
    let png = vram::png(WIDTH, high, &sheet.px)?;
    let file = w.save("textures/interface/pieces.png".into(), &png)?;
    let schools: Vec<_> = OF.iter().filter_map(|&s| Some(SCHOOLS.get(s)?.0)).collect();
    w.add(
        "interface",
        json!({"file": file, "name": "Pieces", "size": [WIDTH, high], "pieces": sheet.list, "schools": schools}),
    );

    // what is behind the select screen: 16 by 15 tiles of 32, each its corner in steps of 8, the page after 24, and a palette
    const MAP: usize = 0x27000;
    let mut px = vec![0; 512 * 480 * 4];
    // (its header has a mistake in a length, so it is not among those found)
    let mut v = colours;
    v.load(&back, 0x6800)?;
    for i in 0..16 * 15 {
        let (tile, clut) = (usize::from(u16(&back, MAP + i * 4)?), u16(&back, MAP + i * 4 + 2)?);
        for p in 0..32 * 32 {
            let (x, y) = (p % 32, p / 32);
            let c = v.texel(24 + (tile >> 10 & 3) as u16, clut, (tile & 31) * 8 + x, (tile >> 5 & 31) * 8 + y);
            let o = ((i / 16 * 32 + y) * 512 + i % 16 * 32 + x) * 4;
            if let Some(px) = px.get_mut(o..o + 4) {
                px.copy_from_slice(&vram::rgba(c));
            }
        }
    }
    let file = w.save("textures/interface/select.png".into(), &vram::png(512, 480, &px)?)?;
    w.add("interface", json!({"file": file, "name": "Behind the select screen", "size": [512, 480]}));
    Ok(())
}
