use std::{env, fs, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    for name in ["synth", "plain"] {
        let source = format!("fixtures/{name}.wat");
        println!("cargo:rerun-if-changed={source}");
        let wasm = wat::parse_file(&source).unwrap_or_else(|e| panic!("{source}: {e}"));
        fs::write(out.join(format!("{name}.wasm")), wasm).expect("OUT_DIR is writable");
    }
}
