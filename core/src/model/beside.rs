//! What only large libraries know: most kinds of model, and joining solids. Those are linked to small programs of
//! their own: they take no time when thrivePaint starts, and a damaged file that ends one of them
//! ends nothing else.

use super::{Kind, Look, Model, More, Skin, Up, P3};
use crate::effect::Stop;
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};

/// Where they are: beside this program while it is being worked on, in a folder of their own
/// once it is installed.
fn program(name: &str) -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?;
    let dir = me.parent()?;
    [dir.join(name), dir.join("../lib/thrivepaint").join(name), dir.join("..").join(name)].into_iter().find(|p| p.is_file())
}

/// What one of them said: whether it went well, what it wrote, and its words.
pub(super) struct Said {
    pub well: bool,
    pub data: Vec<u8>,
    pub words: String,
}

impl Said {
    /// Its own last word, if it had one.
    pub fn why(&self) -> Option<&str> {
        self.words.lines().rev().find_map(|l| l.strip_prefix("wrong: ")).map(str::trim).filter(|l| !l.is_empty())
    }
}

/// Runs one of them to its end, or until it is stopped. `Err` if it isn't there.
pub(super) fn run(name: &str, arg: Option<&Path>, input: &[u8], stop: &Stop) -> Result<Said, String> {
    let program = program(name).ok_or("the part of thrivePaint for that isn't installed")?;
    let mut child = Command::new(program).args(arg).stdin(if input.is_empty() { Stdio::null() } else { Stdio::piped() }).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let (mut out, mut err, to) = (child.stdout.take().expect("piped"), child.stderr.take().expect("piped"), child.stdin.take());
    let most = super::files::memory() / 3;
    Ok(std::thread::scope(|s| {
        if let Some(mut to) = to {
            // If it ends before it has heard everything it says why.
            s.spawn(move || drop(to.write_all(input)));
        }
        let data = s.spawn(move || {
            let mut v = vec![];
            out.by_ref().take(most).read_to_end(&mut v).map(|_| v)
        });
        let words = s.spawn(move || {
            let mut v = vec![];
            let _ = err.by_ref().take(1 << 16).read_to_end(&mut v);
            // Whatever more it says is heard, or it would wait for that.
            let _ = std::io::copy(&mut err, &mut std::io::sink());
            v
        });
        let mut wait = 1;
        let status = loop {
            if stop.on() {
                let _ = child.kill();
            }
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if data.is_finished() && !stop.on() => {
                    // It has said all it had, or more than there is room for.
                    std::thread::sleep(Duration::from_millis(300));
                    let _ = child.kill();
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(wait)),
                Err(_) => break None,
            }
            wait = (wait + 1).min(15);
        };
        Said { well: status.is_some_and(|s| s.success()), data: data.join().ok().and_then(Result::ok).unwrap_or_default(), words: String::from_utf8_lossy(&words.join().unwrap_or_default()).into_owned() }
    }))
}

pub fn read(path: &Path, kind: Kind, stop: &Stop) -> Result<Model, String> {
    let cad = matches!(kind, Kind::Step | Kind::Iges | Kind::Vrml);
    let said = run(if cad { "read-cad" } else { "read-scene" }, Some(path), &[], stop)?;
    if stop.on() {
        return Err("stopped".into());
    }
    if said.well {
        return model(&said.data, path.parent(), kind).ok_or_else(|| "the file is damaged".into());
    }
    if said.words.contains("error while loading shared libraries") {
        return Err(if cad { "that needs one more package, libocct-data-exchange-7.8" } else { "that needs one more package, libassimp5" }.into());
    }
    if kind == Kind::Blender && new_blender(path) {
        return Err("it is from Blender 3 or later, and thrivePaint only reads older ones. Exported from Blender as glTF (.glb) it opens".into());
    }
    const DAMAGED: &str = "the file is damaged, or it can't be read";
    Err(said.why().map_or(DAMAGED.into(), |s| {
        let mut s = s.trim_end_matches('.').to_string();
        if s.chars().count() > 140 {
            s = s.chars().take(140).chain("…".chars()).collect();
        }
        // A library's words alone say little to anyone else.
        if ["the ", "it ", "there "].iter().any(|w| s.starts_with(w)) { s } else { format!("{DAMAGED} ({s})") }
    }))
}

/// From version 3 on they are packed in another way, and then hold their points in another one.
fn new_blender(path: &Path) -> bool {
    let mut d = [0; 17];
    let n = std::fs::File::open(path).and_then(|mut f| f.read(&mut d)).unwrap_or(0);
    let version = |at: usize| d.get(at..).map_or(0, |v| v.iter().take_while(|b| b.is_ascii_digit()).fold(0, |n, b| n * 10 + (b - b'0') as u32));
    // "BLENDER-v279"; since 5 "BLENDER17-01v0500".
    n >= 12 && (d.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) || d.starts_with(b"BLENDER") && (version(9) >= 300 || d[12] == b'v' && version(13) >= 300))
}

/// What they write: numbers with the low byte first, each list after how long it is.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn list(&mut self) -> Option<&'a [u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }
    /// `n` times `K` numbers.
    fn floats<const K: usize>(&mut self, n: usize) -> Option<Vec<[f32; K]>> {
        let b = self.take(n.checked_mul(4 * K)?)?;
        Some(b.chunks_exact(4 * K).map(|c| std::array::from_fn(|i| f32::from_le_bytes([c[4 * i], c[4 * i + 1], c[4 * i + 2], c[4 * i + 3]]))).collect())
    }
}

pub(super) fn model(d: &[u8], beside: Option<&Path>, kind: Kind) -> Option<Model> {
    let mut b = Bytes(d);
    if b.take(4)? != b"TPM1" {
        return None;
    }
    let mut m = Model { up: if matches!(kind, Kind::Step | Kind::Iges | Kind::Blender) { Up::Z } else { Up::Y }, ..Model::default() };
    if matches!(kind, Kind::Step | Kind::Iges) {
        m.unit = "mm";
    }
    // That is how it is meant, whatever some write.
    if kind == Kind::Gltf {
        m.unit = "m";
    }
    // Pictures: 0 a name, 1 a whole file, 2 pixels.
    let mut skins: Vec<Option<Arc<Skin>>> = vec![];
    for _ in 0..b.u32()? {
        let (how, w, h, data) = (b.u32()?, b.u32()?, b.u32()?, b.list()?);
        skins.push(match how {
            0 => {
                let name = String::from_utf8_lossy(data).into_owned();
                let found = super::find(beside, &name).and_then(|f| Skin::read(&f));
                if found.is_none() {
                    m.missing.push(name);
                }
                found
            }
            1 => Skin::read(data),
            _ if w > 0 && h > 0 && data.len() as u64 == w as u64 * h as u64 * 4 => Some(Arc::new(Skin::new(w, h, data.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect()))),
            _ => None,
        });
    }
    for _ in 0..b.u32()? {
        let (has, c, skin) = (b.u32()?, b.take(4)?, b.u32()?);
        let color = (has != 0).then(|| [c[0], c[1], c[2], 255]);
        m.look(Look { color, skin: skins.get(skin as usize).cloned().flatten() });
    }
    if m.looks.is_empty() {
        m.look(Look::default());
    }
    // One part after the other, each with its own points.
    for _ in 0..b.u32()? {
        let (look, flags, points, faces) = (b.u32()?, b.u32()?, b.u32()? as usize, b.u32()? as usize);
        let look = if (look as usize) < m.looks.len() { look } else { 0 };
        let first = u32::try_from(m.points.len()).ok()?;
        m.points.extend(b.floats::<3>(points)?);
        let dirs: Vec<P3> = if flags & 1 != 0 { b.floats(points)? } else { vec![] };
        let uv: Vec<[f32; 2]> = if flags & 2 != 0 { b.floats(points)? } else { vec![] };
        let colors = if flags & 4 != 0 { b.take(points.checked_mul(4)?)? } else { &[] };
        for f in b.take(faces.checked_mul(12)?)?.chunks_exact(12) {
            let p: [u32; 3] = std::array::from_fn(|i| u32::from_le_bytes([f[4 * i], f[4 * i + 1], f[4 * i + 2], f[4 * i + 3]]));
            if p.iter().any(|i| *i as usize >= points) {
                continue;
            }
            let at = p.map(|i| i as usize);
            let more = More {
                uv: (!uv.is_empty()).then(|| at.map(|i| uv[i])),
                tint: (!colors.is_empty()).then(|| at.map(|i| [colors[4 * i], colors[4 * i + 1], colors[4 * i + 2], 255])),
                normal: (!dirs.is_empty()).then(|| at.map(|i| dirs[i])),
            };
            m.face(p.map(|i| i + first), look, more);
        }
    }
    Some(m)
}
