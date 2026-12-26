fn main() {
    #[cfg(windows)]
    {
        println!("cargo::rerun-if-changed=manifest.xml");
        println!("cargo::rerun-if-changed=../../assets/app/linktok.ico");
        let mut r = winresource::WindowsResource::new();
        r.set_icon("../../assets/app/linktok.ico");
        r.set_manifest(include_str!("manifest.xml"));
        r.set("FileDescription", "Instalador de LinkTok");
        r.set("ProductName", "LinkTok");
        r.set("CompanyName", "Linkmail");
        r.set("LegalCopyright", "By Linkmail");
        r.set("OriginalFilename", "LinkTok-Instalador.exe");
        if let Err(e) = r.compile() {
            println!("cargo::error=sin manifiesto, Windows pediría administrador: {e}");
        }
    }
}
