fn main() {
    println!("cargo::rerun-if-env-changed=FFMPEG_DIR");
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    match std::env::var("FFMPEG_DIR") {
        Ok(dir) => println!("cargo::rustc-link-search=native={dir}/lib"),
        Err(_) => println!("cargo::warning=sin FFMPEG_DIR no se podrá enlazar: antes, tools/ffmpeg_linux.sh <carpeta>"),
    }
    println!("cargo::rustc-link-lib=static=avcodec");
    println!("cargo::rustc-link-lib=static=avutil");
    println!("cargo::rustc-link-lib=m");
}
