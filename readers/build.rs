//! The programs are C++ all through, as the libraries are; cargo only puts them together.
fn main() {
    let cad = ["TKDESTEP", "TKDEIGES", "TKDEVRML", "TKRWMesh", "TKXSBase", "TKDE", "TKXCAF", "TKLCAF", "TKCDF", "TKMesh", "TKTopAlgo", "TKBRep", "TKG3d", "TKMath", "TKernel"];
    // Manifold isn't in Debian: the Dockerfile builds it, and it becomes part of the program.
    for (name, bin, libs) in [("read-scene", "scene", &["assimp"][..]), ("read-cad", "cad", &cad[..]), ("join-solids", "solid", &["manifold", "tbb"][..])] {
        println!("cargo::rerun-if-changed=src/{bin}.cpp");
        let o = cc::Build::new().cpp(true).std("c++17").file(format!("src/{bin}.cpp")).include("/usr/include/opencascade").include("/opt/manifold/include").flag("-Wextra").compile_intermediates();
        let arg = |a: &str| println!("cargo::rustc-link-arg-bin={name}={a}");
        o.iter().for_each(|o| arg(&o.display().to_string()));
        arg("-L/opt/manifold/lib");
        libs.iter().for_each(|l| arg(&format!("-l{l}")));
        ["-lstdc++", "-lm"].iter().for_each(|l| arg(l));
    }
    println!("cargo::rerun-if-changed=src/out.h");
}
