use std::path::{Path, PathBuf};

const KNOWN: &str = include_str!(concat!(env!("OUT_DIR"), "/_textos.json"));

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
        if e.is_dir() {
            if !e.ends_with("target") {
                sources(&e, out);
            }
        } else if e.extension().is_some_and(|x| x == "rs") {
            out.push(e);
        }
    }
}

fn literal(s: &str) -> Option<(String, &str)> {
    let s = s.trim_start();
    if let Some(raw) = s.strip_prefix('r') {
        let marks = raw.len() - raw.trim_start_matches('#').len();
        let body = raw[marks..].strip_prefix('"')?;
        let (text, rest) = body.split_once(&format!("\"{}", "#".repeat(marks)))?;
        return Some((text.into(), rest));
    }
    let mut chars = s.strip_prefix('"')?.char_indices();
    let mut out = String::new();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((out, &s[i + 2..])),
            '\\' => match chars.next()?.1 {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'u' => {
                    let code: String = chars.by_ref().skip(1).map(|(_, c)| c).take_while(|c| *c != '}').collect();
                    out.push(char::from_u32(u32::from_str_radix(&code, 16).ok()?)?);
                }
                '\n' => {
                    let rest = chars.as_str().trim_start();
                    let skip = chars.as_str().len() - rest.len();
                    (0..chars.as_str()[..skip].chars().count()).for_each(|_| _ = chars.next());
                }
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    None
}

fn arguments(rest: &str) -> Vec<String> {
    let (mut depth, mut out, mut cur) = (0, Vec::new(), String::new());
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => break,
            ')' | ']' | '}' => depth -= 1,
            '"' => {
                cur.push(c);
                while let Some(c) = chars.next() {
                    cur.push(c);
                    match c {
                        '\\' => cur.extend(chars.next()),
                        '"' => break,
                        _ => {}
                    }
                }
                continue;
            }
            ',' if depth == 0 => {
                out.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    out.push(cur);
    out.into_iter().map(|a| a.trim().to_owned()).filter(|a| !a.is_empty()).collect()
}

#[test]
fn todas_las_claves_existen() {
    let known: serde_json::Map<String, serde_json::Value> = serde_json::from_str(KNOWN).unwrap();
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    sources(crates, &mut files);
    let (mut bad, mut count) = (Vec::new(), 0);
    for file in files.iter().filter(|f| !f.starts_with(Path::new(env!("CARGO_MANIFEST_DIR")))) {
        let code = std::fs::read_to_string(file).unwrap();
        for (name, at) in ["tr!(", "key!("].into_iter().flat_map(|n| code.match_indices(n).map(move |(i, _)| (n, i))) {
            let before = code[..at].chars().next_back();
            let line_start = code[..at].rfind('\n').map_or(0, |i| i + 1);
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_') || code[line_start..at].trim_start().starts_with("//") {
                continue;
            }
            let place = format!("{}:{}", file.strip_prefix(crates).unwrap().display(), code[..at].matches('\n').count() + 1);
            let Some((key, rest)) = literal(&code[at + name.len()..]) else {
                bad.push(format!("{place}: la clave tiene que ser un texto literal"));
                continue;
            };
            count += 1;
            let Some(info) = known.get(&key) else {
                bad.push(format!("{place}: {key:?} no está en _textos.json"));
                continue;
            };
            if name == "key!(" {
                continue;
            }
            let args = arguments(rest);
            let plural = args.iter().any(|a| a.starts_with("n =") || a.starts_with("n="));
            let wanted = (1..=9).filter(|i| key.contains(&format!("%{i}"))).count();
            if plural != info["plural"].as_bool().unwrap_or(false) {
                bad.push(format!("{place}: {key:?} {}", if plural { "no lleva plural" } else { "necesita `n = …`" }));
            }
            if args.len() - usize::from(plural) != wanted {
                bad.push(format!("{place}: {key:?} pide {wanted} dato(s) y lleva {}", args.len() - usize::from(plural)));
            }
        }
    }
    println!("{count} textos");
    assert!(bad.is_empty(), "{} mal\n{}", bad.len(), bad.join("\n"));
}
