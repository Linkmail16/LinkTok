fn main() {
    #[cfg(windows)]
    {
        let app = "../../assets/app";
        println!("cargo::rerun-if-changed={app}");
        let mut r = winresource::WindowsResource::new();
        r.set_icon(&format!("{app}/linktok.ico"));
        r.set_manifest(include_str!("manifest.xml"));
        r.set("FileDescription", "LinkTok");
        r.set("ProductName", "LinkTok");
        r.set("OriginalFilename", "LinkTok.exe");
        r.set("CompanyName", "Linkmail");
        r.set("LegalCopyright", "By Linkmail");
        if let Err(e) = r.compile() {
            println!("cargo::warning=sin ícono en el .exe: {e}");
        }
    }
}
