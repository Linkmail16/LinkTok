use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};

const MAX: usize = 1000;
const EACH: usize = 2;

#[derive(Default)]
struct Links {
    known: HashMap<String, Vec<String>>,
    order: VecDeque<String>,
}

static LINKS: Mutex<Option<Links>> = Mutex::new(None);

pub fn remember<'a>(url: &str, list: impl Iterator<Item = &'a str>) {
    let others: Vec<String> = list.filter(|u| *u != url && u.starts_with("https://")).take(EACH).map(Into::into).collect();
    if url.is_empty() || others.is_empty() {
        return;
    }
    let mut links = LINKS.lock();
    let links = links.get_or_insert_default();
    if links.known.insert(url.into(), others).is_none() {
        links.order.push_back(url.into());
    }
    while links.order.len() > MAX {
        if let Some(old) = links.order.pop_front() {
            links.known.remove(&old);
        }
    }
}

pub fn others(url: &str) -> Vec<String> {
    LINKS.lock().as_ref().and_then(|l| l.known.get(url).cloned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_recuerdan_las_demas() {
        let list = ["https://a/1", "https://b/1", "https://www/play", "https://c/1", "http://d/1"];
        remember("https://www/play", list.into_iter());
        assert_eq!(others("https://www/play"), ["https://a/1", "https://b/1"]);
        remember("https://www/play", ["https://www/play"].into_iter());
        assert_eq!(others("https://www/play").len(), 2);
        assert!(others("https://otro").is_empty());
        for i in 0..MAX {
            remember(&format!("https://x/{i}"), list.into_iter());
        }
        assert!(others("https://www/play").is_empty());
        assert_eq!(others(&format!("https://x/{}", MAX - 1)).len(), 2);
    }
}
