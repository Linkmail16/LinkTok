use crate::{Error, Version};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const FILE: &str = "manifiesto.json";
pub const SIGNATURE: &str = "manifiesto.json.sig";
pub const CONTEXT: &[u8] = b"LinkTok manifiesto v1\n";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Manifest {
    pub app: String,
    pub version: String,
    pub date: String,
    #[serde(default)]
    pub notes: BTreeMap<String, String>,
    pub packages: Vec<Package>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub id: String,
    pub file: String,
    pub size: u64,
    #[serde(default)]
    pub unpacked: u64,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub min_windows: String,
}

impl Manifest {
    pub fn open(json: &[u8], signature: &str, keys: &[&str]) -> Result<Self, Error> {
        if !signed(CONTEXT, json, signature, keys) {
            return Err(Error::BadSignature);
        }
        let m: Self = serde_json::from_slice(json).map_err(|e| Error::Corrupt(format!("manifiesto: {e}")))?;
        let bad = |what: &str| Err(Error::Corrupt(format!("manifiesto: {what}")));
        if m.app != "LinkTok" {
            return bad("es de otra app");
        }
        if Version::parse(&m.version).is_none() {
            return bad("versión rara");
        }
        for p in &m.packages {
            let name = p.file.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
            if !name || p.file.starts_with('.') || p.file.is_empty() || p.sha256.len() != 64 || p.size == 0 {
                return bad("paquete raro");
            }
        }
        Ok(m)
    }

    pub fn version(&self) -> Version {
        Version::parse(&self.version).expect("comprobada al abrirlo")
    }

    pub fn at_least(&self, have: &str) -> Result<(), Error> {
        match Version::parse(have) {
            Some(have) if self.version() < have => Err(Error::OldRelease(self.version.clone())),
            _ => Ok(()),
        }
    }

    pub fn package(&self, id: &str) -> Option<&Package> {
        self.packages.iter().find(|p| p.id == id)
    }

    pub fn notes(&self, lang: &str) -> &str {
        let short = lang.split(['-', '_']).next().unwrap_or(lang);
        [lang, short, "en", "es"].iter().find_map(|l| self.notes.get(*l)).map_or("", |s| s)
    }
}

pub fn signed(context: &[u8], data: &[u8], signature: &str, keys: &[&str]) -> bool {
    let Some(sig) = base64(signature.trim()) else { return false };
    let msg = [context, data].concat();
    keys.iter().filter_map(|k| unhex(k.trim())).any(|k| k.len() == 32 && UnparsedPublicKey::new(&ED25519, k).verify(&msg, &sig).is_ok())
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.as_bytes();
    let digit = |b: u8| (b as char).to_digit(16);
    s.len().is_multiple_of(2).then(|| s.chunks(2).map(|c| Some((digit(c[0])? * 16 + digit(c[1])?) as u8)).collect())?
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
pub fn to_base64(b: &[u8]) -> String {
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = (0..3).fold(0u32, |n, i| n << 8 | *c.get(i).unwrap_or(&0) as u32);
        for i in 0..4 {
            s.push(if i <= c.len() { B64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

fn base64(s: &str) -> Option<Vec<u8>> {
    let s = s.trim_end_matches('=').as_bytes();
    let mut out = Vec::new();
    for c in s.chunks(4) {
        let mut n = 0u32;
        for i in 0..4 {
            n = n << 6 | c.get(i).map_or(Some(0), |b| B64.iter().position(|x| x == b))? as u32;
        }
        out.extend_from_slice(&n.to_be_bytes()[1..c.len().max(1)]);
    }
    Some(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    pub(crate) fn pair(seed: u8) -> (Ed25519KeyPair, String) {
        let k = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        let public = hex(k.public_key().as_ref());
        (k, public)
    }

    pub(crate) fn sign(k: &Ed25519KeyPair, json: &[u8]) -> String {
        to_base64(k.sign(&[CONTEXT, json].concat()).as_ref())
    }

    fn json(version: &str, file: &str) -> Vec<u8> {
        let p = Package { id: "windows-x64".into(), file: file.into(), size: 3, sha256: "0".repeat(64), ..Default::default() };
        serde_json::to_vec(&Manifest { app: "LinkTok".into(), version: version.into(), packages: vec![p], ..Default::default() }).unwrap()
    }

    #[test]
    fn only_our_signature_counts() {
        let ((ours, public), (other, _)) = (pair(1), pair(2));
        let m = json("1.2.3", "a.zip");
        let sig = sign(&ours, &m);
        assert_eq!(Manifest::open(&m, &sig, &[&public]).unwrap().version, "1.2.3");
        assert!(Manifest::open(&m, &format!("{sig}\r\n"), &[&pair(3).1, &public]).is_ok());
        let bad = |m: &[u8], sig: &str| Manifest::open(m, sig, &[&public]).unwrap_err();
        assert_eq!(bad(&m, &sign(&other, &m)), Error::BadSignature);
        assert_eq!(bad(&m, ""), Error::BadSignature);
        assert_eq!(bad(&m, "no es base64!"), Error::BadSignature);
        assert_eq!(bad(&m, &sig[..40]), Error::BadSignature);
        assert_eq!(bad(&m, &to_base64(ours.sign(&m).as_ref())), Error::BadSignature, "firmado sin el contexto");
        let mut touched = m.clone();
        let at = touched.windows(5).position(|w| w == b"1.2.3").unwrap();
        touched[at] = b'9';
        assert_eq!(bad(&touched, &sig), Error::BadSignature);
        assert_eq!(Manifest::open(&m, &sig, &[]).unwrap_err(), Error::BadSignature);
    }

    #[test]
    fn old_and_odd_manifests_are_refused() {
        let (k, public) = pair(1);
        let open = |m: Vec<u8>| Manifest::open(&m, &sign(&k, &m), &[&public]);
        let m = open(json("0.0.9", "a.zip")).unwrap();
        assert_eq!(m.at_least("0.1.0"), Err(Error::OldRelease("0.0.9".into())));
        assert!(m.at_least("0.0.9").is_ok() && m.at_least("0.0.9-rc.1").is_ok());
        for file in ["../a.zip", "a/b.zip", "a\\b.zip", "C:a.zip", ".zip", "", "a b.zip"] {
            assert!(matches!(open(json("1.0.0", file)), Err(Error::Corrupt(_))), "{file:?}");
        }
        assert!(matches!(open(json("1.0", "a.zip")), Err(Error::Corrupt(_))));
        assert!(matches!(open(b"{}".to_vec()), Err(Error::Corrupt(_))));
    }

    #[test]
    fn base64_and_hex_go_and_come() {
        for n in 0..70u8 {
            let b: Vec<u8> = (0..n).map(|i| i.wrapping_mul(37)).collect();
            assert_eq!(base64(&to_base64(&b)).unwrap(), b);
            assert_eq!(unhex(&hex(&b)).unwrap(), b);
        }
        assert_eq!(to_base64(b"hola"), "aG9sYQ==");
        assert_eq!(unhex("zz"), None);
        assert_eq!(unhex("abc"), None);
    }

    #[test]
    fn notes_fall_back() {
        let m = Manifest { notes: [("en".into(), "hi".into()), ("pt".into(), "oi".into())].into(), ..Default::default() };
        assert_eq!((m.notes("pt-BR"), m.notes("de"), m.notes("en")), ("oi", "hi", "hi"));
    }
}
