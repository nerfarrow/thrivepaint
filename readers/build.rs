//! The programs are C++ all through, as the libraries are; cargo only puts them together.
fn main() {
    let cad = ["TKDESTEP", "TKDEIGES", "TKDEVRML", "TKRWMesh", "TKXSBase", "TKDE", "TKXCAF", "TKLCAF", "TKCDF", "TKMesh", "TKTopAlgo", "TKBRep", "TKG3d", "TKMath", "TKernel"];
    // Manifold isn't in Debian: the Dockerfile builds it, and it becomes part of the program. Elsewhere (the
    // Flatpak) both can be in other places.
    let env = |k: &str, or: &str| {
        println!("cargo::rerun-if-env-changed={k}");
        std::env::var(k).unwrap_or_else(|_| or.into())
    };
    let (occt, manifold) = (env("THRIVEPAINT_OCCT_INCLUDE", "/usr/include/opencascade"), env("THRIVEPAINT_MANIFOLD", "/opt/manifold"));
    for (name, bin, libs) in [("read-scene", "scene", &["assimp"][..]), ("read-cad", "cad", &cad[..]), ("join-solids", "solid", &["manifold", "tbb"][..])] {
        println!("cargo::rerun-if-changed=src/{bin}.cpp");
        let o = cc::Build::new().cpp(true).std("c++17").file(format!("src/{bin}.cpp")).include(&occt).include(format!("{manifold}/include")).flag("-Wextra").compile_intermediates();
        let arg = |a: &str| println!("cargo::rustc-link-arg-bin={name}={a}");
        o.iter().for_each(|o| arg(&o.display().to_string()));
        arg(&format!("-L{manifold}/lib"));
        libs.iter().for_each(|l| arg(&format!("-l{l}")));
        ["-lstdc++", "-lm"].iter().for_each(|l| arg(l));
    }
    println!("cargo::rerun-if-changed=src/out.h");
}
