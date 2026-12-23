//! The file types that Debian's own libraries read and write: `native.c` is what stands between.
//! And colour profiles, by Little CMS: `color.c`.
fn main() {
    println!("cargo::rerun-if-changed=src/files/native.c");
    let mut c = cc::Build::new();
    for (name, least) in [("libheif", "1.20"), ("libjxl", "0.11"), ("libjxl_threads", "0.11"), ("libjxl_cms", "0.11"), ("libwebp", "1.3"), ("libwebpmux", "1.3"), ("libwebpdemux", "1.3"), ("libtiff-4", "4.4"), ("libjpeg", "2.0"), ("libjxr", "1.1")] {
        match pkg_config::Config::new().atleast_version(least).cargo_metadata(false).probe(name) {
            Ok(l) => {
                c.includes(l.include_paths);
                // jxrlib's headers want to be told they are not on Windows.
                for (k, v) in l.defines {
                    c.define(&k, v.as_deref());
                }
            }
            Err(e) => panic!("{e}"),
        }
    }
    c.file("src/files/native.c").flag("-std=c11").flag("-Wextra").compile("thrivepaint_native");
    // Colour profiles, by Little CMS.
    println!("cargo::rerun-if-changed=src/color.c");
    let mut cms = cc::Build::new();
    match pkg_config::Config::new().atleast_version("2.16").cargo_metadata(false).probe("lcms2") {
        Ok(l) => {
            cms.includes(l.include_paths);
        }
        Err(e) => panic!("{e}"),
    }
    cms.file("src/color.c").flag("-std=c11").flag("-Wextra").compile("thrivepaint_color");
    // After the part above, which needs them.
    for l in ["heif", "jxl", "jxl_threads", "jxl_cms", "webpmux", "webpdemux", "webp", "tiff", "jpeg", "jxrglue", "jpegxr", "lcms2"] {
        println!("cargo::rustc-link-lib={l}");
    }
}
