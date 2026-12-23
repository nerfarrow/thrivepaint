//! Palettes, in Paint.NET's files: plain text, a colour a line as eight hexadecimal digits
//! (alpha, red, green, blue), a line starting with `;` a comment. 96 colours: a file with fewer
//! has the rest white, one with more has the rest left out. So Paint.NET's palettes open here,
//! and these in Paint.NET.

use gtk::glib;
use std::path::PathBuf;
use thrivepaint_core::Px;

pub const MANY: usize = 96;

/// Where saved palettes are, and where more can be put.
pub fn folder() -> PathBuf {
    glib::user_config_dir().join("thrivepaint").join("palettes")
}

/// The palette in the Colors window, kept between runs.
fn current() -> PathBuf {
    glib::user_config_dir().join("thrivepaint").join("palette.txt")
}

pub fn read(text: &str) -> Vec<Px> {
    let mut out: Vec<Px> = text
        .lines()
        .map(|l| l.split(';').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .filter_map(|l| {
            let n = u32::from_str_radix(l, 16).ok()?;
            let [a, r, g, b] = n.to_be_bytes();
            match l.len() {
                8 => Some([r, g, b, a]),
                // Six digits: the colour, not see-through at all.
                6 => Some([r, g, b, 255]),
                _ => None,
            }
        })
        .take(MANY)
        .collect();
    out.resize(MANY, [255; 4]);
    out
}

pub fn write(list: &[Px]) -> String {
    let mut s = String::from(
        "; thrivePaint palette (Paint.NET reads it too)\n; One color a line: alpha, red, green and blue as eight hexadecimal digits.\n; A line starting with a semicolon is a comment. The first 96 colors count.\n",
    );
    for [r, g, b, a] in list {
        s += &format!("{a:02X}{r:02X}{g:02X}{b:02X}\n");
    }
    s
}

/// The saved palettes, by name.
pub fn saved() -> Vec<(String, PathBuf)> {
    let mut all: Vec<(String, PathBuf)> = std::fs::read_dir(folder())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("txt")))
        .filter_map(|p| Some((p.file_stem()?.to_string_lossy().into_owned(), p)))
        .collect();
    all.sort_by_key(|(n, _)| n.to_lowercase());
    all
}

pub fn open(path: &std::path::Path) -> Option<Vec<Px>> {
    std::fs::read_to_string(path).ok().map(|t| read(&t))
}

/// A name that is a file name and nothing more.
pub fn file_name(name: &str) -> Option<String> {
    let n: String = name.trim().chars().map(|c| if c == '/' || c == '\\' || c.is_control() { '-' } else { c }).collect();
    (!n.is_empty() && n != "." && n != "..").then_some(n)
}

pub fn save(name: &str, list: &[Px]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder())?;
    let path = folder().join(format!("{name}.txt"));
    std::fs::write(&path, write(list))?;
    Ok(path)
}

pub fn last() -> Option<Vec<Px>> {
    open(&current())
}

pub fn keep(list: &[Px]) {
    let path = current();
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(path, write(list));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paint_net_files() {
        let text = "; a comment\n\nFF000000\n80FF8000 ; half see-through orange\n00ff00\nnot a colour\n";
        let p = read(text);
        assert_eq!(p.len(), MANY);
        assert_eq!(&p[..4], &[[0, 0, 0, 255], [255, 128, 0, 128], [0, 255, 0, 255], [255; 4]]);
        assert_eq!(read(&write(&p)), p);
        let many = "FF102030\n".repeat(120);
        assert_eq!(read(&many), vec![[0x10, 0x20, 0x30, 255]; MANY]);
        assert_eq!((file_name(" Pastels "), file_name("a/b"), file_name(".."), file_name("  ")), (Some("Pastels".into()), Some("a-b".into()), None, None));
    }
}
