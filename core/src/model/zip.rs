//! The files inside a ZIP, which is what a 3MF is.

use flate2::read::DeflateDecoder;
use std::io::Read;

pub struct Zip<'a> {
    d: &'a [u8],
    files: Vec<File>,
}

struct File {
    name: String,
    packed: bool,
    at: usize,
    n: usize,
    size: usize,
}

fn two(d: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(d.get(at..at.checked_add(2)?)?.try_into().ok()?) as usize)
}

fn four(d: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

fn eight(d: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u64::from_le_bytes(d.get(at..at.checked_add(8)?)?.try_into().ok()?)).ok()
}

impl<'a> Zip<'a> {
    pub fn is(d: &[u8]) -> bool {
        d.starts_with(b"PK\x03\x04")
    }

    pub fn open(d: &'a [u8]) -> Result<Zip<'a>, String> {
        Zip::list(d).ok_or_else(|| "the file is damaged".into())
    }

    fn list(d: &'a [u8]) -> Option<Zip<'a>> {
        // The list stands at the end, and where it begins stands behind it.
        let from = d.len().saturating_sub(66_000);
        let end = from + d[from..].windows(4).rposition(|w| w == b"PK\x05\x06")?;
        let (mut n, mut at) = (two(d, end + 10)?, four(d, end + 16)?);
        if (n == 0xffff || at == 0xffff_ffff) && end >= 20 && d[end - 20..].starts_with(b"PK\x06\x07") {
            let far = eight(d, end - 12)?;
            (n, at) = (eight(d, far.checked_add(32)?)?, eight(d, far.checked_add(48)?)?);
        }
        let mut files = vec![];
        for _ in 0..n {
            if !d.get(at..)?.starts_with(b"PK\x01\x02") {
                return None;
            }
            let (how, mut packed, mut size) = (two(d, at + 10)?, four(d, at + 20)?, four(d, at + 24)?);
            let (names, more, words, mut there) = (two(d, at + 28)?, two(d, at + 30)?, two(d, at + 32)?, four(d, at + 42)?);
            let name = String::from_utf8_lossy(d.get(at + 46..at + 46 + names)?).into_owned();
            // Sizes beyond four bytes stand in a note of their own.
            let mut x = at + 46 + names;
            let end = x + more;
            while x + 4 <= end {
                let (id, len) = (two(d, x)?, two(d, x + 2)?);
                if id == 1 {
                    let mut y = x + 4;
                    for v in [&mut size, &mut packed, &mut there] {
                        if *v == 0xffff_ffff {
                            *v = eight(d, y)?;
                            y += 8;
                        }
                    }
                }
                x += 4 + len;
            }
            at = end + words;
            // What stands before the contents can be longer there than it is here.
            if !d.get(there..)?.starts_with(b"PK\x03\x04") {
                return None;
            }
            let start = there.checked_add(30 + two(d, there + 26)? + two(d, there + 28)?)?;
            d.get(start..start.checked_add(packed)?)?;
            files.push(File { name, packed: how == 8, at: start, n: packed, size });
            if how != 8 && how != 0 {
                files.pop();
            }
        }
        Some(Zip { d, files })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(|f| f.name.as_str())
    }

    /// Names are looked for without regard to large and small letters, as 3MF wants it.
    pub fn get(&self, name: &str) -> Option<Vec<u8>> {
        let name = name.trim_start_matches('/');
        let f = self.files.iter().find(|f| f.name.trim_start_matches('/').eq_ignore_ascii_case(name))?;
        let d = &self.d[f.at..f.at + f.n];
        if !f.packed {
            return Some(d.to_vec());
        }
        // What it says it will be is no reason to make room for it.
        let most = crate::files::memory() / 4;
        let mut out = Vec::with_capacity(f.size.min(d.len().saturating_mul(20)).min(1 << 30));
        DeflateDecoder::new(d).take(most).read_to_end(&mut out).ok()?;
        Some(out)
    }
}

/// Packs files into one.
pub fn zipped(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    use rayon::prelude::*;
    use std::io::Write;
    let long = |n: usize| u32::try_from(n).map(u32::to_le_bytes).map_err(|_| "it has too much in it for this kind of file".to_string());
    // How much it is when nothing is packed, what it adds up to, and itself.
    let packed: Vec<(u32, Vec<u8>)> = files.par_iter().map(|(name, d)| {
        let mut crc = flate2::Crc::new();
        crc.update(d);
        // Those are packed already.
        let how = if name.ends_with(".png") { flate2::Compression::none() } else { flate2::Compression::new(5) };
        let mut e = flate2::write::DeflateEncoder::new(Vec::with_capacity(d.len() / 4 + 100), how);
        e.write_all(d).and_then(|_| e.finish()).map(|p| (crc.sum(), p))
    }).collect::<Result<_, _>>().map_err(|e| e.to_string())?;
    let (mut out, mut list) = (vec![], vec![]);
    for ((name, d), (crc, p)) in files.iter().zip(&packed) {
        let at = long(out.len())?;
        let mut both = vec![20, 0, 0, 8, 8, 0];
        // Midnight on the first day such a date can be: the same model gives the same file.
        both.extend([0, 0, 0x21, 0]);
        both.extend(crc.to_le_bytes());
        both.extend(long(p.len())?);
        both.extend(long(d.len())?);
        both.extend((name.len() as u16).to_le_bytes());
        both.extend([0, 0]);
        out.extend(b"PK\x03\x04");
        out.extend(&both);
        out.extend(name.as_bytes());
        out.extend(p);
        list.extend(b"PK\x01\x02\x14\0");
        list.extend(&both);
        list.extend([0; 10]);
        list.extend(at);
        list.extend(name.as_bytes());
    }
    let (n, at) = ((files.len() as u16).to_le_bytes(), long(out.len())?);
    let size = long(list.len())?;
    out.extend(list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([n, n].concat());
    out.extend(size);
    out.extend(at);
    out.extend([0, 0]);
    Ok(out)
}
