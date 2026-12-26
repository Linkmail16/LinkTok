use crate::http::Client;
use crate::manifest::{self, Manifest, Package};
use crate::{Error, KEYS, REPO, Version, test_var};

pub struct Release {
    pub manifest: Manifest,
    base: String,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Seen {
    pub etag: String,
    pub tag: String,
}

fn hosts() -> (String, String) {
    test_var("GITHUB").map_or_else(|| ("https://api.github.com".into(), "https://github.com".into()), |u| (u.clone(), u))
}

pub fn page() -> String {
    format!("https://github.com/{REPO}/releases/latest")
}

fn tag(c: &Client, seen: &mut Seen) -> Result<Option<String>, Error> {
    #[derive(serde::Deserialize)]
    struct Latest {
        tag_name: String,
    }
    let mut headers = vec![("Accept", "application/vnd.github+json"), ("X-GitHub-Api-Version", "2022-11-28")];
    let etag = seen.etag.clone();
    if !etag.is_empty() && !seen.tag.is_empty() {
        headers.push(("If-None-Match", &etag));
    }
    let r = c.get(&format!("{}/repos/{REPO}/releases/latest", hosts().0), &headers)?;
    match r.status {
        304 => Ok(Some(seen.tag.clone())),
        200 => {
            let etag = r.header("etag").unwrap_or_default().to_string();
            let l: Latest = serde_json::from_slice(&r.bytes(4 << 20)?).map_err(|e| Error::Corrupt(format!("API: {e}")))?;
            if Version::parse(&l.tag_name).is_none() {
                return Err(Error::Corrupt("etiqueta rara".into()));
            }
            *seen = Seen { etag, tag: l.tag_name };
            Ok(Some(seen.tag.clone()))
        }
        404 => Err(Error::NoRelease),
        403 | 429 | 500..=599 => Ok(None),
        c => Err(Error::Server(c)),
    }
}

pub fn latest(c: &Client, seen: &mut Seen, newer_than: Option<&str>, floor: &str) -> Result<Option<Release>, Error> {
    let have = newer_than.and_then(Version::parse);
    let tag = tag(c, seen)?;
    let not_newer = |v: Option<Version>| have.is_some() && v <= have;
    if tag.as_deref().is_some_and(|t| not_newer(Version::parse(t))) {
        return Ok(None);
    }
    let base = match &tag {
        Some(t) => format!("{}/{REPO}/releases/download/{t}/", hosts().1),
        None => format!("{}/{REPO}/releases/latest/download/", hosts().1),
    };
    let json = c.small(&format!("{base}{}", manifest::FILE), 1 << 20)?;
    let sig = c.small(&format!("{base}{}", manifest::SIGNATURE), 4 << 10)?;
    let manifest = Manifest::open(&json, &String::from_utf8_lossy(&sig), KEYS)?;
    if tag.as_deref().is_some_and(|t| Version::parse(t) != Some(manifest.version())) {
        return Err(Error::OldRelease(manifest.version));
    }
    if not_newer(Some(manifest.version())) {
        return Ok(None);
    }
    manifest.at_least(floor)?;
    Ok(Some(Release { manifest, base }))
}

impl Release {
    pub fn url(&self, p: &Package) -> String {
        format!("{}{}", self.base, p.file)
    }
}
