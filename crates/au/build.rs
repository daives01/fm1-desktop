fn main() {
    println!("cargo:rerun-if-changed=src/factory.m");
    cc::Build::new()
        .file("src/factory.m")
        .flag("-fobjc-arc")
        .compile("fm1_au_factory");
    println!("cargo:rustc-link-lib=framework=AppKit");
}
