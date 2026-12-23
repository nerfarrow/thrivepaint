//! Writes a picture in every kind there is, with every way to say it, and reads other programs' files.
//! `kinds out DIR FILE.png…` or `kinds in FILE…`, which writes what it read beside it as `.read.png`.
use std::path::Path;
use thrivepaint_core::files::{self, Chroma, Kind, Options};

fn main() {
    let mut a = std::env::args().skip(1);
    match a.next().as_deref() {
        Some("out") => {
            let dir = a.next().expect("where to");
            for from in a {
                let d = files::open(Path::new(&from)).expect("a picture").doc;
                let name = Path::new(&from).file_stem().unwrap().to_string_lossy().into_owned();
                for kind in Kind::ALL {
                    let o = Options::of(kind);
                    let mut all = vec![("", o)];
                    all.extend(Options::depths(kind).iter().map(|d| (d.label(), Options { depth: *d, ..o })));
                    match kind {
                        Kind::Png => all.push(("interlaced", Options { interlaced: true, ..o })),
                        Kind::Tga => all.push(("norle", Options { rle: false, ..o })),
                        Kind::JpegXr => all.extend([1, 10, 50, 99, 100].map(|q| (&*format!("q{q}").leak(), Options { quality: q, ..o }))),
                        Kind::Jpeg | Kind::Avif | Kind::Heic => all.extend(Chroma::ALL.map(|c| (&c.label()[..5], Options { chroma: c, ..o }))),
                        // Each format, numbered as offered, and one with mip maps.
                        Kind::Dds => {
                            all = (0..files::dds::FORMATS.len()).map(|i| (&*format!("d{:02}", i + 1).leak(), Options { dds: i as u8, ..o })).collect();
                            all.push(("d20mips", Options { dds: 19, mips: true, ..o }));
                        }
                        _ => {}
                    }
                    if matches!(kind, Kind::WebP | Kind::Avif | Kind::Heic | Kind::JpegXl) {
                        all.push(("lossless", Options { lossless: true, ..o }));
                    }
                    for (how, o) in all {
                        let t = std::time::Instant::now();
                        match files::encode(&d, kind, &o) {
                            Ok(b) => {
                                let to = format!("{dir}/{name}-{}.{}", how.replace([':', ' '], ""), kind.endings()[0]);
                                println!("{:>9} bytes {:>6} ms  {to}", b.len(), t.elapsed().as_millis());
                                std::fs::write(to, b).unwrap();
                            }
                            Err(e) => println!("{kind:?} {how}: {e}"),
                        }
                    }
                }
            }
        }
        _ => {
            for from in a {
                let t = std::time::Instant::now();
                match files::open(Path::new(&from)) {
                    Ok(o) => {
                        let ms = t.elapsed().as_millis();
                        let ids: Vec<String> = o.doc.notes.iter().map(|(k, v)| files::exif::tag(k, v).map_or(k.clone(), |t| t.id.to_string())).collect();
                        println!("ok   {:?} {}x{} {} dpi, {} pages, {ms} ms, notes {}  {from}", o.kind, o.doc.w, o.doc.h, o.doc.dpi, o.pages, ids.join(" "));
                        if std::env::var_os("QUIET").is_none() {
                            std::fs::write(format!("{from}.read.png"), files::encode(&o.doc, Kind::Png, &Options::of(Kind::Png)).unwrap()).unwrap();
                        }
                    }
                    Err(e) => println!("FAIL {e}  {from}"),
                }
            }
        }
    }
}
