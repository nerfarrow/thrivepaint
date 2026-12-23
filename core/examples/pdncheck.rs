//! Checks this program against real `.pdn` files: the picture against the thumbnail Paint.NET
//! put in the file, and what would be written against what Paint.NET wrote.
use thrivepaint_core::{files, pdn};

fn main() {
    let (mut n, mut same, mut worst) = (0, 0, vec![]);
    for a in std::env::args().skip(1) {
        let data = std::fs::read(&a).expect("readable");
        let doc = match pdn::read(&data) {
            Ok(d) => d,
            Err(e) => {
                println!("FAIL {e} {a}");
                continue;
            }
        };
        n += 1;
        if let Some((real, ours)) = pdn::rewritten(&data) {
            if real == ours {
                same += 1;
            } else {
                let at = real.iter().zip(&ours).position(|(a, b)| a != b).unwrap_or(real.len().min(ours.len()));
                println!("differs at {at} of {} / {}: {a}", real.len(), ours.len());
            }
        }
        // Once round through our own writer.
        let back = pdn::read(&pdn::write(&doc)).expect("reads its own");
        assert!(doc.layers.iter().zip(&back.layers).all(|(a, b)| {
            let seen = |r: &thrivepaint_core::raster::Raster| -> Vec<_> { r.to_pixels().into_iter().filter(|p| p[3] > 0).collect() };
            a.name == b.name && a.opacity == b.opacity && a.visible == b.visible && a.mode == b.mode && seen(&a.px) == seen(&b.px)
        }));
        assert_eq!((doc.layers.len(), doc.dpi), (back.layers.len(), back.dpi));

        let head = String::from_utf8_lossy(&data[7..]);
        let Some(b64) = head.split("png=\"").nth(1).and_then(|s| s.split('"').next()) else { continue };
        let thumb = files::read(&unbase64(b64)).expect("a thumbnail").doc;
        let (w, h, px) = if (thumb.w, thumb.h) == (doc.w, doc.h) {
            (doc.w, doc.h, doc.flat().to_pixels())
        } else {
            let r = thrivepaint_core::ops::resized(&doc.flat(), thumb.w, thumb.h, thrivepaint_core::transform::Sampling::Bilinear, false);
            (thumb.w, thumb.h, r.to_pixels())
        };
        let exact = (doc.w, doc.h) == (thumb.w, thumb.h);
        let t = thumb.layers[0].px.to_pixels();
        // Over grey, so that see-through and colour both count.
        let on = |p: [u8; 4], c: usize| (p[c] as f64 * p[3] as f64 + 128.0 * (255.0 - p[3] as f64)) / 255.0;
        let sum: f64 = px.iter().zip(&t).map(|(a, b)| (0..3).map(|c| (on(*a, c) - on(*b, c)).abs()).sum::<f64>() / 3.0).sum();
        let most = px.iter().zip(&t).flat_map(|(a, b)| (0..3).map(move |c| (on(*a, c) - on(*b, c)).abs())).fold(0.0, f64::max);
        worst.push((sum / (w * h) as f64, most, exact, a));
    }
    println!("{n} files read; {same} of them come out byte for byte as Paint.NET wrote their objects");
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    let exact: Vec<_> = worst.iter().filter(|w| w.2).collect();
    println!("{} thumbnails at full size, biggest difference in any pixel {:.1} of 255", exact.len(), exact.iter().map(|w| w.1).fold(0.0, f64::max));
    println!("all thumbnails, average difference, worst five:");
    for (avg, most, exact, a) in worst.iter().take(5) {
        println!("  {avg:.2} (most {most:.0}, full size {exact}) {a}");
    }
}

fn unbase64(s: &str) -> Vec<u8> {
    let abc = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut bits, mut n, mut out) = (0u32, 0, vec![]);
    for v in s.chars().filter_map(|c| abc.find(c)) {
        bits = bits << 6 | v as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    out
}
