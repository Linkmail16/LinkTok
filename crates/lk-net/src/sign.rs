use parking_lot::Mutex;
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};
use wasmi::{Engine, Linker, Memory, Module, Store, TypedFunc};

#[derive(Clone, Debug)]
pub struct SignOptions {
    pub envcode: i32,
    pub canvas: i64,
    pub ubcode: i32,
    pub total_reqs: i32,
    pub enc_reqs: i32,
    pub page: String,
}

impl Default for SignOptions {
    fn default() -> Self {
        Self { envcode: 65, canvas: 411_533_585, ubcode: 8, total_reqs: 0, enc_reqs: 0, page: "www.tiktok.com/".into() }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SignedUrl {
    pub url: String,
    pub dyno: String,
    pub gnarly: String,
}

pub fn page_from_referer(referer: &str) -> String {
    let page = referer.split_once("://").map_or("", |(_, rest)| rest).split(['?', '#']).next().unwrap_or("");
    if page.is_empty() || page.starts_with('/') { "www.tiktok.com/".into() } else { page.into() }
}

pub fn sign_url(base_url: &str, user_agent: &str, options: SignOptions) -> SignedUrl {
    signed_url(&SIGNER, now(), base_url, user_agent, &options)
}

pub fn sign_url_from(base_url: &str, user_agent: &str, referer: &str) -> SignedUrl {
    sign_url(base_url, user_agent, SignOptions { page: page_from_referer(referer), ..Default::default() })
}

pub fn sign_query(params: &str, user_agent: &str, options: SignOptions, body: &[u8]) -> String {
    SIGNER.lock().ask(&request(Op::Query, 0, now(), params.as_bytes(), body, user_agent, &options))
}

pub fn dynosaur(qs: &str, body: &[u8], user_agent: &str, options: &SignOptions) -> String {
    SIGNER.lock().ask(&request(Op::Dynosaur, 0, now(), qs.as_bytes(), body, user_agent, options))
}

pub fn gnarly(qs: &str, body: &[u8], user_agent: &str, options: &SignOptions) -> String {
    SIGNER.lock().ask(&request(Op::Gnarly, 0, now(), qs.as_bytes(), body, user_agent, options))
}

pub fn sign_ws(head: &[u8]) -> String {
    SIGNER.lock().ask(&request(Op::Socket, rand::random_range(0..255), 0, head, b"", "", &SignOptions::default()))
}

pub fn percent_encode(text: &str, keep: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for &b in text.as_bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) || (b.is_ascii() && keep.as_bytes().contains(&b)) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn now() -> u32 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32)
}

static SIGNER: LazyLock<Mutex<Signer>> = LazyLock::new(|| Mutex::new(Signer::new()));

#[derive(Clone, Copy)]
enum Op {
    Url = 1,
    Query,
    Dynosaur,
    Gnarly,
    Socket,
}

fn signed_url(signer: &Mutex<Signer>, ts: u32, url: &str, ua: &str, options: &SignOptions) -> SignedUrl {
    let ua = if ua.is_empty() { crate::USER_AGENT } else { ua };
    let answer = signer.lock().ask(&request(Op::Url, 0, ts, url.as_bytes(), b"", ua, options));
    let mut parts = answer.split('\n').map(str::to_owned);
    let mut next = || parts.next().unwrap_or_default();
    SignedUrl { url: next(), dyno: next(), gnarly: next() }
}

fn request(op: Op, rnd: u8, ts: u32, text: &[u8], body: &[u8], ua: &str, o: &SignOptions) -> Vec<u8> {
    let mut out = vec![op as u8, rnd];
    out.extend(ts.to_le_bytes());
    [o.envcode, o.ubcode, o.total_reqs, o.enc_reqs].iter().for_each(|n| out.extend(n.to_le_bytes()));
    out.extend(o.canvas.to_le_bytes());
    for field in [text, ua.as_bytes(), body, o.page.as_bytes()] {
        out.extend((field.len() as u32).to_le_bytes());
        out.extend(field);
    }
    out
}

struct Signer {
    store: Store<()>,
    memory: Memory,
    room: TypedFunc<u32, u32>,
    run: TypedFunc<(u32, u32), u64>,
}

impl Signer {
    fn new() -> Self {
        Self::load().expect("firmador.wasm")
    }

    fn load() -> Result<Self, wasmi::Error> {
        let engine = Engine::default();
        let module = Module::new(&engine, include_bytes!("../firmador.wasm"))?;
        let mut store = Store::new(&engine, ());
        let instance = Linker::new(&engine).instantiate_and_start(&mut store, &module)?;
        let memory = instance.get_memory(&store, "memory").ok_or_else(|| wasmi::Error::new("sin memoria"))?;
        let (room, run) = (instance.get_typed_func(&store, "room")?, instance.get_typed_func(&store, "run")?);
        Ok(Self { store, memory, room, run })
    }

    fn ask(&mut self, request: &[u8]) -> String {
        self.try_ask(request).unwrap_or_else(|e| {
            log::error!("firmador: {e}");
            *self = Self::new();
            String::new()
        })
    }

    fn try_ask(&mut self, request: &[u8]) -> Result<String, wasmi::Error> {
        let n = request.len() as u32;
        let at = self.room.call(&mut self.store, n)?;
        self.memory.write(&mut self.store, at as usize, request).map_err(|e| wasmi::Error::new(e.to_string()))?;
        let answer = self.run.call(&mut self.store, (at, n))?;
        let mut out = vec![0; (answer & 0xffff_ffff) as usize];
        self.memory.read(&self.store, (answer >> 32) as usize, &mut out).map_err(|e| wasmi::Error::new(e.to_string()))?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn vectores() {
        let vectors: Vec<Value> = serde_json::from_str(include_str!("../tests/firmas.json")).unwrap();
        let signer = Mutex::new(Signer::new());
        let mut seen = std::collections::HashSet::new();
        for (n, v) in vectors.iter().enumerate() {
            let s = |k: &str| v[k].as_str().unwrap_or("");
            let i = |k: &str| v[k].as_i64().unwrap_or(0);
            let o = SignOptions {
                envcode: i("envcode") as i32,
                canvas: i("canvas"),
                ubcode: i("ubcode") as i32,
                total_reqs: i("total") as i32,
                enc_reqs: i("enc") as i32,
                page: s("page").into(),
            };
            let (ts, input, body, ua) = (i("ts") as u32, s("in"), s("body").as_bytes(), s("ua"));
            let ask = |op| signer.lock().ask(&request(op, i("rnd") as u8, ts, input.as_bytes(), body, ua, &o));
            let got = match s("fn") {
                "url" => {
                    let r = signed_url(&signer, ts, input, ua, &o);
                    assert_eq!((r.dyno.as_str(), r.gnarly.as_str()), (s("dyno"), s("gnarly")), "vector {n}");
                    r.url
                }
                "query" => ask(Op::Query),
                "dyno" => ask(Op::Dynosaur),
                "gnarly" => ask(Op::Gnarly),
                "ws" => ask(Op::Socket),
                "page" => page_from_referer(input),
                other => panic!("vector desconocido: {other}"),
            };
            assert_eq!(got, s("out"), "vector {n} ({})", s("fn"));
            seen.insert(s("fn").to_string());
        }
        assert_eq!(seen.len(), 6, "{seen:?}");
    }

    #[test]
    #[ignore = "mide; con --release"]
    fn cuanto_tarda() {
        let t = std::time::Instant::now();
        drop(Signer::new());
        println!("cargar: {:?}", t.elapsed());
        let url = format!("https://www.tiktok.com/api/recommend/item_list/?{}", "clave=valor_de_prueba&".repeat(60));
        let t = std::time::Instant::now();
        (0..200).for_each(|_| assert!(sign_url(&url, "", Default::default()).url.len() > url.len()));
        println!("firmar: {:?}", t.elapsed() / 200);
    }
}
