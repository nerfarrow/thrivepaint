//! Says what is in `.pdn` files. With `--objects`, everything the file holds, as it is written.
//! `PNG=out.png` also writes the (last) picture there, flattened.
use thrivepaint_core::{files::{self, Kind, Options}, pdn::{self, nrbf}};

fn main() {
    let mut objects = false;
    for a in std::env::args().skip(1) {
        if a == "--objects" {
            objects = true;
            continue;
        }
        let data = std::fs::read(&a).expect("readable");
        if objects {
            let n = u32::from_le_bytes([data[4], data[5], data[6], 0]) as usize;
            println!("{}", String::from_utf8_lossy(&data[7..7 + n.min(600)]));
            let mut r = nrbf::Reader::new(&data, 7 + n + 2);
            let g = r.read().expect("objects");
            let mut ids: Vec<_> = g.objects.keys().collect();
            ids.sort();
            println!("root {}, {} objects, pixels from {}", g.root, ids.len(), r.at);
            for id in ids {
                println!("{id}: {:?}", g.objects[id]);
            }
            continue;
        }
        match pdn::read(&data) {
            Ok(d) => {
                if let Some(to) = std::env::var_os("PNG") {
                    std::fs::write(to, files::encode(&d, Kind::Png, &Options::of(Kind::Png)).unwrap()).unwrap();
                }
                println!("ok   {}x{} {} dpi, {} layers, {} notes  {a}", d.w, d.h, d.dpi, d.layers.len(), d.notes.len());
            }
            Err(e) => println!("FAIL {e}  {a}"),
        }
    }
}
