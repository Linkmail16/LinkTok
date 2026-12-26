use lk_update::archive::pack::{self, Entry};
use lk_update::install::{Installed, PACKAGE};
use lk_update::manifest::{self, Manifest, Package, hex, to_base64, unhex};
use lk_update::{KEYS, REPO, Version, download};
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

type Res<T = ()> = Result<T, Box<dyn std::error::Error>>;
const SUMS: &str = "SHA256SUMS";
const SUMS_CONTEXT: &[u8] = b"LinkTok sumas v1\n";
const PRIVATE: &str = "clave_privada.txt";
const PUBLIC: &str = "clave_publica.txt";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let r = match a[..] {
        ["claves", dir] => keys(Path::new(dir)),
        ["empaqueta", id, version, dir, exe, out] => package(id, version, Path::new(dir), exe, Path::new(out)),
        ["manifiesto", dir, version, date, notes, min] => build(Path::new(dir), version, date, Path::new(notes), min),
        ["firma", dir, key] => sign(Path::new(dir), key),
        ["verifica", dir] => check(Path::new(dir)),
        ["servidor", dir, port, ref more @ ..] => serve(PathBuf::from(dir), port, more),
        _ => Err("uso: lk-release claves | empaqueta | manifiesto | firma | verifica | servidor (ver src/bin/lk-release.rs)".into()),
    };
    if let Err(e) = r {
        eprintln!("lk-release: {e}");
        std::process::exit(1);
    }
}

fn keys(dir: &Path) -> Res {
    let (private, public) = (dir.join(PRIVATE), dir.join(PUBLIC));
    if private.exists() || public.exists() {
        return Err(
            format!("ya hay claves en {}: si se cambian, las versiones ya publicadas no aceptarán las nuevas", dir.display()).into()
        );
    }
    fs::create_dir_all(dir)?;
    let doc = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|_| "sin números al azar")?;
    let pair = Ed25519KeyPair::from_pkcs8(doc.as_ref()).map_err(|e| e.to_string())?;
    fs::write(&private, hex(doc.as_ref()))?;
    fs::write(&public, hex(pair.public_key().as_ref()))?;
    println!("clave pública: {}", hex(pair.public_key().as_ref()));
    Ok(())
}

fn walk(root: &Path, at: &str, out: &mut Vec<String>) -> Res {
    let mut names: Vec<_> = fs::read_dir(root.join(at))?.collect::<Result<_, _>>()?;
    names.sort_by_key(|e| e.file_name());
    for e in names {
        let name = format!("{at}{}", e.file_name().to_str().ok_or("nombre raro")?);
        if e.path().is_dir() { walk(root, &(name + "/"), out)? } else { out.push(name) }
    }
    Ok(())
}

fn package(id: &str, version: &str, dir: &Path, exe: &str, out: &Path) -> Res {
    Version::parse(version).ok_or("esa versión no es semver")?;
    let mut files = Vec::new();
    walk(dir, "", &mut files)?;
    files.retain(|f| f != PACKAGE);
    if !files.iter().any(|f| f == exe) {
        return Err(format!("no está {exe}").into());
    }
    for f in &files {
        lk_update::archive::safe(f)?;
    }
    let mut entries = vec![];
    for f in &files {
        entries.push(Entry { name: f.clone(), data: fs::read(dir.join(f))?, exec: f == exe || f.ends_with(".sh") });
    }
    let i = Installed { id: id.into(), version: version.into(), exe: exe.into(), files };
    entries.push(Entry { name: PACKAGE.into(), data: serde_json::to_vec_pretty(&i)?, exec: false });
    let data = if out.extension().is_some_and(|e| e == "zip") { pack::zip(&entries) } else { pack::tar_gz(&entries) };
    fs::write(out, &data)?;
    println!("{}: {} archivos, {} KB", out.display(), entries.len(), data.len() / 1024);
    Ok(())
}

fn build(dir: &Path, version: &str, date: &str, notes: &Path, min: &str) -> Res {
    let mut packages = vec![];
    let prefix = format!("LinkTok-{version}-");
    let mut names: Vec<String> = fs::read_dir(dir)?.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect();
    names.sort();
    for file in names {
        let Some(id) = file.strip_prefix(&prefix).and_then(|f| f.strip_suffix(".zip").or_else(|| f.strip_suffix(".tar.gz"))) else {
            continue;
        };
        let path = dir.join(&file);
        let tmp = dir.join(".abierto");
        let _ = fs::remove_dir_all(&tmp);
        let mut unpacked = 0;
        lk_update::archive::unpack(&path, &tmp, u64::MAX, &mut |n| {
            unpacked += n;
            true
        })?;
        let i = Installed::read(&tmp).ok_or("paquete.json raro")?;
        fs::remove_dir_all(&tmp)?;
        if i.version != version || i.id != id {
            return Err(format!("{file} lleva dentro {} {}", i.id, i.version).into());
        }
        let min = if id.starts_with("windows") { min.to_string() } else { String::new() };
        packages.push(Package {
            id: id.into(),
            size: path.metadata()?.len(),
            unpacked,
            sha256: download::sha256(&path)?,
            min_windows: min,
            file,
        });
    }
    if packages.is_empty() {
        return Err("no hay ningún paquete".into());
    }
    let mut texts = BTreeMap::new();
    for e in fs::read_dir(notes).into_iter().flatten().flatten() {
        let p = e.path();
        if let (Some(lang), Some("md")) = (p.file_stem().and_then(|s| s.to_str()), p.extension().and_then(|s| s.to_str())) {
            texts.insert(lang.to_string(), fs::read_to_string(&p)?.replace("\r\n", "\n").trim().to_string());
        }
    }
    let m = Manifest { app: "LinkTok".into(), version: version.into(), date: date.into(), notes: texts, packages };
    fs::write(dir.join(manifest::FILE), serde_json::to_vec_pretty(&m)?)?;
    println!("{}: {} paquetes", manifest::FILE, m.packages.len());
    Ok(())
}

fn pair(key: &str) -> Res<Ed25519KeyPair> {
    if key == "--pruebas" {
        return Ok(Ed25519KeyPair::from_seed_unchecked(&[7; 32]).map_err(|e| e.to_string())?);
    }
    let text = if key == "--entorno" {
        std::env::var("LINKTOK_CLAVE_PRIVADA").map_err(|_| "falta LINKTOK_CLAVE_PRIVADA")?
    } else {
        fs::read_to_string(key)?
    };
    let doc = unhex(text.trim()).ok_or("esa no es la clave")?;
    Ok(Ed25519KeyPair::from_pkcs8(&doc).map_err(|_| "esa no es la clave")?)
}

fn sign(dir: &Path, key: &str) -> Res {
    let k = pair(key)?;
    let seal = |context: &[u8], file: &str| -> Res {
        Ok(fs::write(dir.join(format!("{file}.sig")), to_base64(k.sign(&[context, &fs::read(dir.join(file))?].concat()).as_ref()))?)
    };
    seal(manifest::CONTEXT, manifest::FILE)?;
    let mut names: Vec<String> =
        fs::read_dir(dir)?.filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|n| !n.starts_with(SUMS)).collect();
    names.sort();
    let mut sums = String::new();
    for n in names {
        sums += &format!("{}  {n}\n", download::sha256(&dir.join(&n))?);
    }
    fs::write(dir.join(SUMS), sums)?;
    seal(SUMS_CONTEXT, SUMS)?;
    println!("firmado con la clave pública {}", hex(k.public_key().as_ref()));
    Ok(())
}

fn check(dir: &Path) -> Res {
    let text = |f: &str| fs::read_to_string(dir.join(f));
    let m = Manifest::open(&fs::read(dir.join(manifest::FILE))?, &text(manifest::SIGNATURE)?, KEYS)?;
    for p in &m.packages {
        let f = dir.join(&p.file);
        if f.metadata()?.len() != p.size || download::sha256(&f)? != p.sha256 {
            return Err(format!("{} no coincide con el manifiesto", p.file).into());
        }
        println!("bien  {:<16} {} ({} KB)", p.id, p.file, p.size / 1024);
    }
    if !manifest::signed(SUMS_CONTEXT, &fs::read(dir.join(SUMS))?, &text("SHA256SUMS.sig")?, KEYS) {
        return Err("la firma de SHA256SUMS no vale".into());
    }
    let sums = text(SUMS)?;
    for l in sums.lines() {
        let (sum, name) = l.split_once("  ").ok_or("SHA256SUMS raro")?;
        if download::sha256(&dir.join(name))? != sum {
            return Err(format!("{name} no coincide con SHA256SUMS").into());
        }
    }
    println!("bien  LinkTok {} del {}, {} archivos en SHA256SUMS", m.version, m.date, sums.lines().count());
    Ok(())
}

struct Site {
    dir: PathBuf,
    cut: Option<u64>,
    speed: Option<u64>,
    api: Option<u16>,
}

fn serve(dir: PathBuf, port: &str, more: &[&str]) -> Res {
    let num = |k: &str| more.iter().find_map(|m| m.strip_prefix(k)).and_then(|v| v.parse::<u64>().ok());
    let site = Site { dir, cut: num("corta="), speed: num("lento=").map(|k| k * 1024), api: num("api=").map(|c| c as u16) };
    let l = TcpListener::bind(("127.0.0.1", port.parse::<u16>()?))?;
    println!("http://{}", l.local_addr()?);
    std::thread::scope(|s| {
        for c in l.incoming().flatten() {
            s.spawn(|| site.answer(c));
        }
    });
    Ok(())
}

impl Site {
    fn latest(&self) -> Option<String> {
        let tags = fs::read_dir(&self.dir).ok()?.filter_map(|e| e.ok()?.file_name().into_string().ok());
        tags.filter(|t| t.starts_with('v')).max_by_key(|t| Version::parse(t))
    }

    fn answer(&self, c: TcpStream) -> Option<()> {
        let mut r = BufReader::new(c.try_clone().ok()?);
        let mut first = String::new();
        r.read_line(&mut first).ok()?;
        let path = first.split(' ').nth(1)?.to_string();
        let mut headers = BTreeMap::new();
        loop {
            let mut l = String::new();
            r.read_line(&mut l).ok()?;
            let Some((k, v)) = l.trim_end().split_once(": ") else { break };
            headers.insert(k.to_ascii_lowercase(), v.to_string());
        }
        let code = self.route(c, &path, &headers).unwrap_or(0);
        println!("{code} {path} {}", headers.get("range").map_or("", |s| s));
        Some(())
    }

    fn route(&self, mut c: TcpStream, path: &str, headers: &BTreeMap<String, String>) -> std::io::Result<u16> {
        let mut say = |code: u16, more: &str, body: &str| {
            write!(c, "HTTP/1.1 {code} -\r\n{more}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).map(|()| code)
        };
        if path == format!("/repos/{REPO}/releases/latest") {
            if let Some(code) = self.api {
                return say(code, "", "{\"message\":\"API rate limit exceeded\"}");
            }
            let Some(tag) = self.latest() else { return say(404, "", "{\"message\":\"Not Found\"}") };
            let etag = format!("W/\"{tag}\"");
            if headers.get("if-none-match") == Some(&etag) {
                return say(304, "", "");
            }
            return say(
                200,
                &format!("ETag: {etag}\r\nContent-Type: application/json\r\n"),
                &format!("{{\"tag_name\":\"{tag}\",\"body\":\"\",\"assets\":[]}}"),
            );
        }
        let base = format!("/{REPO}/releases/");
        if let Some(f) = path.strip_prefix(&format!("{base}latest/download/")) {
            return match self.latest() {
                Some(tag) => say(302, &format!("Location: {base}download/{tag}/{f}\r\n"), ""),
                None => say(404, "", ""),
            };
        }
        if let Some(f) = path.strip_prefix(&format!("{base}download/")) {
            return say(302, &format!("Location: http://{}/archivos/{f}\r\n", headers.get("host").map_or("", |s| s)), "");
        }
        let file = path
            .strip_prefix("/archivos/")
            .and_then(|f| lk_update::archive::safe(f).ok())
            .map(|f| self.dir.join(f))
            .filter(|f| f.is_file());
        let Some(file) = file else { return say(404, "", "Not Found") };
        let mut f = fs::File::open(&file)?;
        let size = f.metadata()?.len();
        let from = headers.get("range").and_then(|r| r.strip_prefix("bytes=")?.trim_end_matches('-').parse::<u64>().ok());
        let code = match from {
            Some(n) if n >= size => return say(416, "", ""),
            Some(n) => {
                write!(c, "HTTP/1.1 206 -\r\nContent-Range: bytes {n}-{}/{size}\r\n", size - 1)?;
                f.seek(SeekFrom::Start(n))?;
                206
            }
            None => write!(c, "HTTP/1.1 200 -\r\n").map(|()| 200)?,
        };
        let mut left = size - from.unwrap_or(0);
        write!(c, "Content-Length: {left}\r\nConnection: close\r\n\r\n")?;
        let big = size > 64 << 10;
        if let Some(cut) = self.cut.filter(|_| big) {
            left = left.min(cut);
        }
        let mut buf = vec![0; 32 << 10];
        while left > 0 {
            let n = f.read(&mut buf[..left.min(32 << 10) as usize])?;
            c.write_all(&buf[..n])?;
            left -= n as u64;
            if let Some(s) = self.speed.filter(|_| big) {
                std::thread::sleep(Duration::from_secs_f64(n as f64 / s as f64));
            }
        }
        Ok(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_key_is_the_one_in_the_library() {
        assert_eq!(
            hex(pair("--pruebas").unwrap().public_key().as_ref()),
            "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c"
        );
    }
}
