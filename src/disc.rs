//! The disc's files, read once and shared by the conversion's threads. The XA sound and the movies are streams of whole
//! sectors and stay on the disc until they are asked for.
use crate::bytes::{at, u16, word};
use anyhow::{Context, Result, bail, ensure};
use ok_converter_common::disc::{Disc, Iso, Track, sector::RAW};
use ok_converter_common::io::DiscFile;
use std::collections::BTreeMap;

pub const PRODUCT: &str = "SLUS-00681";
pub const EXE: &str = "SLUS_006.81";

pub struct Files<'a> {
    track: &'a Track,
    files: BTreeMap<String, Vec<u8>>,
    /// The streams' names, without the folder.
    streams: Vec<String>,
}

impl<'a> Files<'a> {
    /// Opens the disc's files, if it is this game's.
    pub fn open(disc: &'a Disc) -> Result<Files<'a>> {
        let track = disc.data()?;
        let mut iso = Iso::open(track)?;
        ensure!(iso.find(EXE).is_some(), "not Rival Schools USA ({PRODUCT}): the disc has no {EXE}");
        ensure!(track.whole_sectors(), "this image keeps no movies and music: use a .cue with its .bin, or a .chd");
        let (mut files, mut streams) = (BTreeMap::new(), vec![]);
        for (name, lba, size) in iso.files.clone() {
            // the names become output paths
            let plain = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'.';
            let safe = name.split('/').all(|part| !part.starts_with('.') && part.bytes().all(plain));
            ensure!(safe, "unexpected file name {name:?} on the disc");
            let short = name.rsplit('/').next().unwrap_or(&name).to_string();
            if name.starts_with("DAT3/") || name.starts_with("DAT4/") {
                streams.push(short);
                continue;
            }
            // (padding at the disc's end)
            if short == "ZNULL.DAT" {
                continue;
            }
            ensure!(size <= 20_000_000, "{name} is too large ({size} bytes)");
            let data = iso.read_file(lba, size)?;
            ensure!(data.len() == size as usize, "{name} is cut short: the image may be incomplete");
            files.insert(short, data);
        }
        Ok(Files { track, files, streams })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }
    pub fn streams(&self) -> &[String] {
        &self.streams
    }
    /// A file as it is on the disc.
    pub fn raw(&self, name: &str) -> Result<&[u8]> {
        self.files.get(name).map(Vec::as_slice).with_context(|| format!("the disc has no {name}"))
    }
    /// A file, unpacked if it is a packed one (.BIZ and .TIZ, but for the sound banks).
    pub fn get(&self, name: &str) -> Result<Vec<u8>> {
        let d = self.raw(name)?;
        if name.ends_with("IZ") && !name.ends_with("S.BIZ") && name != "COMSND.BIZ" {
            unpack(d).with_context(|| name.to_string())
        } else {
            Ok(d.to_vec())
        }
    }
    /// Puts a file in place of the disc's (the tests' damaged ones).
    pub fn replace(&mut self, name: &str, data: Vec<u8>) {
        self.files.insert(name.into(), data);
    }

    /// The whole sectors of a stream.
    pub fn sectors(&self, name: &str) -> Result<Vec<Vec<u8>>> {
        let mut iso = Iso::open(self.track)?;
        let dir = if name.ends_with(".STR") { "DAT4" } else { "DAT3" };
        let (lba, size) = iso.find(&format!("{dir}/{name}")).with_context(|| format!("the disc has no {name}"))?;
        ensure!(size <= 200_000_000, "{name} is too large ({size} bytes)");
        let raw = iso.raw(lba.into(), size.div_ceil(2048).into())?;
        Ok(raw.as_chunks::<RAW>().0.iter().map(|s| s.to_vec()).collect())
    }
}

/// `n` bytes of the program at an address (it is loaded at 0x80010000, after a header of 0x800).
pub fn exe(files: &Files, address: usize, n: usize) -> Result<Vec<u8>> {
    Ok(at(files.raw(EXE)?, address.wrapping_sub(0x8001_0000).wrapping_add(0x800), n)?.to_vec())
}

/// The game's LZ on 16-bit units: a flag word, then per bit (from the top) a unit as it is, or a copy.
pub fn unpack(d: &[u8]) -> Result<Vec<u8>> {
    /// More than any file of the disc.
    const MOST: usize = 4 << 20;
    let (mut out, mut o) = (Vec::with_capacity(d.len() * 3), 0);
    let mut next = || {
        o += 2;
        u16(d, o - 2).map(usize::from)
    };
    loop {
        let flags = next()?;
        for bit in (0..16).rev() {
            let t = next()?;
            if flags >> bit & 1 == 0 {
                out.extend((t as u16).to_le_bytes());
                continue;
            }
            let (mut count, back) = (t >> 11, (t & 0x7ff) * 2);
            if count == 0 {
                count = next()?;
                if (count, back) == (0, 0) {
                    return Ok(out);
                }
            }
            ensure!(out.len() + count * 2 <= MOST, "the packed data does not end");
            if back == 0 {
                out.resize(out.len() + count * 2, 0);
                continue;
            }
            let Some(from) = out.len().checked_sub(back) else { bail!("a copy from before the data's start") };
            for i in from..from + count * 2 {
                out.push(out.get(i).copied().unwrap_or(0));
            }
        }
    }
}

/// A file that refers to itself by the addresses it is loaded at.
pub struct Image {
    pub data: Vec<u8>,
    pub base: usize,
}

impl Image {
    /// The offset an address or a pointer at `o` names; None for null.
    pub fn pointer(&self, o: usize) -> Result<Option<usize>> {
        let p = word(&self.data, o)?;
        if p == 0 {
            return Ok(None);
        }
        let t = p.wrapping_sub(self.base);
        ensure!(t < self.data.len(), "the pointer {p:#x} at {o:#x} leaves the file");
        Ok(Some(t))
    }
    pub fn need(&self, o: usize) -> Result<usize> {
        self.pointer(o)?.with_context(|| format!("no pointer at {o:#x}"))
    }
}

#[test]
fn unpacks() -> Result<()> {
    // two units, a copy of three from two back, a zero run of one, the end
    let words = [0b0011_1000_0000_0000u16, 0x1111, 0x2222, 3 << 11 | 2, 1 << 11, 0, 0];
    let d: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let want = [0x1111u16, 0x2222, 0x1111, 0x2222, 0x1111, 0];
    assert_eq!(unpack(&d)?, want.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
    assert!(unpack(d.get(..10).unwrap_or_default()).is_err());
    Ok(())
}
