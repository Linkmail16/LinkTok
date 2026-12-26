use std::path::Path;

fn main() {
    let texts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../i18n");
    let out = std::env::var_os("OUT_DIR").unwrap();
    for file in std::fs::read_dir(&texts).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "json")) {
        std::fs::copy(&file, Path::new(&out).join(file.file_name().unwrap())).unwrap();
    }
    println!("cargo::rerun-if-changed={}", texts.display());
    println!("cargo::rerun-if-changed=build.rs");
}
