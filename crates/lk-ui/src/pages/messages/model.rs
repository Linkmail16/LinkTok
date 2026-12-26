use crate::images::dm_photo;
use lk_dm::{Kind, Media, Message, Quote, Reaction};
use lk_lang::tr;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Sent,
    Sending,
    Failed,
}

#[derive(Clone, Debug, Default)]
pub struct Row {
    pub n: u64,
    pub m: Message,
    pub status: Status,
    pub error: String,
    pub local: Option<PathBuf>,
    pub old_text: String,
    pub translation: String,
}

impl Row {
    pub fn is_system(&self) -> bool {
        self.m.kind == Kind::System
    }

    pub fn can_act(&self) -> bool {
        !matches!(self.m.kind, Kind::System | Kind::Recalled) && !self.m.id.is_empty() && self.status == Status::Sent
    }

    pub fn sender(&self) -> &str {
        or(&self.m.sender_name, &self.m.sender_username)
    }
}

pub fn or<'a>(a: &'a str, b: &'a str) -> &'a str {
    if a.is_empty() { b } else { a }
}

pub fn thumb(m: &Media) -> String {
    if m.thumb_url.is_empty() { String::new() } else { dm_photo(&m.thumb_url, &m.thumb_key) }
}

pub fn full(m: &Media) -> (&str, &str) {
    if m.url.is_empty() { (&m.thumb_url, &m.thumb_key) } else { (&m.url, &m.key) }
}

pub fn preview(m: &Message) -> (String, String) {
    let s = |t: &str| t.to_owned();
    match m.kind {
        Kind::Text => (s(&m.text), s("")),
        Kind::Video => (s(tr!("Video")), s(&m.cover)),
        Kind::Photo => (s(tr!("Publicación")), s(&m.cover)),
        Kind::Sticker => (s(tr!("Sticker")), s(&m.image)),
        Kind::Image => (s(tr!("📷 Foto")), thumb(&m.media)),
        Kind::Clip => (s(tr!("🎬 Video")), thumb(&m.media)),
        Kind::Voice => (tr!("🎤 Mensaje de voz %1", crate::state::format_time(f64::from(m.voice_secs))), s("")),
        Kind::Audio => (format!("🎵 {}", or(&m.title, tr!("Sonido"))), s(&m.image)),
        Kind::Profile => (format!("👤 {}", or(&m.title, tr!("Perfil"))), s(&m.image)),
        Kind::Live => (tr!("LIVE de %1", m.title), s(or(&m.cover, &m.image))),
        Kind::Call => (s(tr!("📞 Llamada")), s("")),
        Kind::Card => (format!("💌 {}", or(&m.text, tr!("Tarjeta"))), s("")),
        Kind::Banner => (s(or(&m.title, tr!("Tarjeta"))), s("")),
        Kind::Poll => (format!("📊 {}", m.text), s("")),
        Kind::Pet => (s(tr!("🥚 Mascota de racha")), s("")),
        Kind::Invite if m.title.is_empty() => (s(tr!("Invitación a un grupo")), s(&m.image)),
        Kind::Invite => (tr!("Invitación a %1", m.title), s(&m.image)),
        Kind::Comment => (format!("💬 {}", or(&m.text, tr!("Comentario"))), s(&m.cover)),
        _ => (s(or(&m.text, tr!("Mensaje"))), s("")),
    }
}

pub fn can_forward(m: &Message) -> bool {
    matches!(m.kind, Kind::Text | Kind::Card | Kind::Banner | Kind::Image | Kind::Sticker)
        || (matches!(m.kind, Kind::Video | Kind::Photo | Kind::Audio | Kind::Profile | Kind::Live | Kind::Comment | Kind::Invite)
            && !m.raw_content.is_empty())
}

pub fn toggle_reaction(list: &[Reaction], emoji: &str) -> (Vec<Reaction>, Vec<(String, bool)>) {
    let already = list.iter().any(|r| r.mine && r.emoji == emoji);
    let (mut out, mut send) = (Vec::new(), Vec::new());
    for r in list {
        if !r.mine {
            out.push(r.clone());
            continue;
        }
        match r.keys.as_slice() {
            [] => send.push((r.emoji.clone(), true)),
            keys => send.extend(keys.iter().map(|k| (k.clone(), true))),
        }
        if r.count > 1 {
            out.push(Reaction { emoji: r.emoji.clone(), count: r.count - 1, ..Default::default() });
        }
    }
    if !already {
        let mine = |count| Reaction { emoji: emoji.into(), count, mine: true, keys: vec![emoji.into()] };
        match out.iter_mut().find(|r| r.emoji == emoji) {
            Some(r) => *r = mine(r.count + 1),
            None => out.push(mine(1)),
        }
        send.push((emoji.into(), false));
    }
    (out, send)
}

#[derive(Default)]
pub struct Thread {
    pub rows: VecDeque<Row>,
    seen: HashSet<String>,
    overrides: HashMap<String, Vec<Reaction>>,
    next: u64,
}

impl Thread {
    pub fn clear(&mut self) {
        self.reset();
        self.overrides.clear();
    }

    pub fn reset(&mut self) {
        self.rows.clear();
        self.seen.clear();
    }

    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn last_streak(&self) -> &str {
        self.rows.iter().take(60).find(|r| matches!(r.m.extra, Some(lk_dm::Extra::Streak { .. }))).map_or("", |r| &r.m.id)
    }

    pub fn find(&self, id: &str) -> Option<usize> {
        if id.is_empty() { None } else { self.rows.iter().position(|r| r.m.id == id) }
    }

    pub fn find_client(&self, client_id: &str) -> Option<usize> {
        if client_id.is_empty() { None } else { self.rows.iter().position(|r| r.m.client_id == client_id) }
    }

    fn row(&mut self, mut m: Message) -> Row {
        if let Some(r) = self.overrides.get(&m.id) {
            m.reactions.clone_from(r);
        }
        self.next += 1;
        Row { n: self.next, m, ..Default::default() }
    }

    pub fn push_sending(&mut self, m: Message, local: Option<PathBuf>) {
        let row = self.row(m);
        self.rows.push_front(Row { status: Status::Sending, local, ..row });
    }

    fn place(&mut self, m: Message) {
        let at = m.index;
        let i = match self.rows.back() {
            Some(last) if !(last.m.index > at && at > 0) => {
                self.rows.iter().position(|r| r.m.index != 0 && r.m.index <= at).unwrap_or(self.rows.len())
            }
            _ => self.rows.len(),
        };
        let row = self.row(m);
        self.rows.insert(i, row);
    }

    pub fn add_page(&mut self, messages: &[Message]) {
        self.add_synced(messages);
    }

    pub fn add_synced(&mut self, messages: &[Message]) {
        for m in messages {
            if !self.seen.insert(m.id.clone()) {
                continue;
            }
            match self.find_client(&m.client_id) {
                Some(i) => {
                    let r = &mut self.rows[i];
                    (r.m.id, r.m.index, r.status) = (m.id.clone(), m.index, Status::Sent);
                }
                None => self.place(m.clone()),
            }
        }
        self.fill_quotes();
    }

    pub fn relabel(&mut self, messages: &[Message]) {
        let (old, sending): (VecDeque<Row>, VecDeque<Row>) = std::mem::take(&mut self.rows).into_iter().partition(|r| !r.m.id.is_empty());
        (self.rows, self.seen) = (sending, HashSet::new());
        self.add_page(messages);
        let mut kept: HashMap<String, Row> = old.into_iter().map(|r| (r.m.id.clone(), r)).collect();
        for r in &mut self.rows {
            if let Some(o) = kept.remove(&r.m.id).filter(|_| !r.m.id.is_empty()) {
                (r.n, r.old_text, r.local, r.m.gone) = (o.n, o.old_text, o.local, o.m.gone);
            }
        }
    }

    pub fn receive(&mut self, m: &Message) -> Option<usize> {
        let known = self.find_client(&m.client_id);
        if let Some(i) = known {
            let r = &mut self.rows[i];
            (r.m.id, r.m.index, r.status) = (m.id.clone(), m.index, Status::Sent);
            r.m.bubble.clone_from(&m.bubble);
            let (a, b) = (&mut r.m.media, &m.media);
            for (old, new) in
                [(&mut a.url, &b.url), (&mut a.key, &b.key), (&mut a.thumb_url, &b.thumb_url), (&mut a.thumb_key, &b.thumb_key)]
            {
                if !new.is_empty() {
                    old.clone_from(new);
                }
            }
            for (old, new) in [(&mut a.w, b.w), (&mut a.h, b.h), (&mut r.m.voice_secs, m.voice_secs)] {
                if new != 0 {
                    *old = new;
                }
            }
        } else if !self.seen.contains(&m.id) {
            let row = self.row(m.clone());
            self.rows.push_front(row);
            if m.quote.is_some() {
                self.fill_quotes();
            }
        }
        self.seen.insert(m.id.clone());
        known
    }

    pub fn update(&mut self, m: &Message) {
        let Some(i) = self.find(&m.id) else { return };
        let (gone, new) = (self.rows[i].m.gone, self.row(m.clone()).m);
        self.rows[i].m = Message { gone, ..new };
    }

    pub fn recall(&mut self, id: &str) {
        let Some(i) = self.find(id) else { return };
        let r = &mut self.rows[i];
        if r.m.kind == Kind::Text && !r.m.mine {
            r.old_text = std::mem::take(&mut r.m.text);
        }
        r.m.kind = Kind::Recalled;
        r.m.text.clear();
    }

    pub fn set_reactions(&mut self, id: &str, reactions: Vec<Reaction>, live: bool) {
        if !live && self.overrides.contains_key(id) {
            return;
        }
        if let Some(i) = self.find(id) {
            self.rows[i].m.reactions.clone_from(&reactions);
        }
        self.overrides.insert(id.into(), reactions);
    }

    fn fill_quotes(&mut self) {
        let empty = |q: &Quote| !q.id.is_empty() && q.image.is_empty();
        if !self.rows.iter().any(|r| r.m.quote.as_ref().is_some_and(empty)) {
            return;
        }
        let by_id: HashMap<&str, usize> =
            self.rows.iter().enumerate().filter(|(_, r)| !r.m.id.is_empty()).map(|(i, r)| (r.m.id.as_str(), i)).collect();
        let mut found = Vec::new();
        for (i, r) in self.rows.iter().enumerate() {
            let Some(o) = r.m.quote.as_ref().filter(|q| empty(q)).and_then(|q| by_id.get(q.id.as_str())) else { continue };
            let image = preview(&self.rows[*o].m).1;
            if !image.is_empty() {
                found.push((i, image, self.rows[*o].m.kind));
            }
        }
        for (i, image, kind) in found {
            if let Some(q) = &mut self.rows[i].m.quote {
                (q.image, q.kind) = (image, kind);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: &str, index: i64) -> Message {
        Message { id: id.into(), index, time: index * 1000, text: id.into(), ..Default::default() }
    }

    fn ids(t: &Thread) -> Vec<&str> {
        t.rows.iter().map(|r| or(&r.m.id, &r.m.client_id)).collect()
    }

    #[test]
    fn cada_uno_en_su_sitio_y_sin_repetir() {
        let mut t = Thread::default();
        t.add_page(&[msg("9", 9), msg("8", 8), msg("5", 5)]);
        t.push_sending(Message { client_id: "c1".into(), mine: true, ..Default::default() }, None);
        t.add_page(&[msg("5", 5), msg("3", 3)]);
        t.add_synced(&[msg("10", 10), msg("7", 7)]);
        assert_eq!(ids(&t), ["c1", "10", "9", "8", "7", "5", "3"]);
        t.add_synced(&[Message { client_id: "c1".into(), ..msg("11", 11) }]);
        assert_eq!((ids(&t)[0], t.rows[0].status, t.len()), ("11", Status::Sent, 7));
        assert_eq!(t.receive(&Message { client_id: "c1".into(), ..msg("11", 11) }), Some(0));
        assert_eq!(t.len(), 7);
        let n = t.rows[2].n;
        t.receive(&msg("12", 12));
        assert_eq!((t.rows[0].m.id.as_str(), t.rows[3].n), ("12", n));
    }

    #[test]
    fn empezar_de_cero_conserva_las_reacciones_nuevas() {
        let r = |e: &str| vec![Reaction { emoji: e.into(), count: 1, ..Default::default() }];
        let mut t = Thread::default();
        t.add_page(&[msg("2", 2), msg("1", 1)]);
        t.set_reactions("1", r("😂"), true);
        t.set_reactions("1", r("👍"), false);
        t.reset();
        t.add_page(&[msg("1", 1)]);
        assert_eq!(t.rows[0].m.reactions, r("😂"));
        t.clear();
        t.add_page(&[msg("1", 1)]);
        assert!(t.rows[0].m.reactions.is_empty());
    }

    #[test]
    fn en_otro_idioma_cada_fila_sigue_en_su_sitio() {
        let mut t = Thread::default();
        t.add_page(&[msg("3", 3), msg("2", 2), msg("1", 1)]);
        t.push_sending(Message { client_id: "c".into(), ..Default::default() }, None);
        t.rows[2].local = Some("foto".into());
        let n = t.rows[2].n;
        t.relabel(&[Message { text: "two".into(), ..msg("2", 2) }, msg("3", 3)]);
        assert_eq!(ids(&t), ["c", "3", "2"]);
        assert_eq!((t.rows[2].n, t.rows[2].m.text.as_str(), t.rows[2].local.is_some()), (n, "two", true));
        t.add_page(&[msg("1", 1)]);
        assert_eq!(ids(&t), ["c", "3", "2", "1"]);
    }

    #[test]
    fn una_reaccion_por_persona() {
        let start = [
            Reaction { emoji: "❤️".into(), count: 2, mine: true, keys: vec!["❤️".into(), "love".into()] },
            Reaction { emoji: "😂".into(), count: 1, ..Default::default() },
        ];
        let (now, send) = toggle_reaction(&start, "😂");
        assert_eq!(now.iter().map(|r| (r.emoji.as_str(), r.count, r.mine)).collect::<Vec<_>>(), [("❤️", 1, false), ("😂", 2, true)]);
        assert_eq!(send, [("❤️".into(), true), ("love".into(), true), ("😂".into(), false)]);
        let (now, send) = toggle_reaction(&now, "😂");
        assert_eq!((now[1].count, now[1].mine, send), (1, false, vec![("😂".to_owned(), true)]));
    }

    #[test]
    fn citas_con_la_imagen_del_original() {
        let sticker = Message { kind: Kind::Sticker, image: "https://x/s.webp".into(), ..msg("1", 1) };
        let quote = Quote { id: "1".into(), kind: Kind::Text, text: "Sticker".into(), ..Default::default() };
        let mut t = Thread::default();
        t.add_page(&[Message { quote: Some(quote), ..msg("2", 2) }]);
        assert!(t.rows[0].m.quote.as_ref().unwrap().image.is_empty());
        t.add_page(&[sticker]);
        let q = t.rows[0].m.quote.as_ref().unwrap();
        assert_eq!((q.image.as_str(), q.kind), ("https://x/s.webp", Kind::Sticker));
    }

    #[test]
    fn anulado_y_actualizado() {
        let mut t = Thread::default();
        t.add_page(&[msg("2", 2), Message { mine: true, ..msg("1", 1) }]);
        t.recall("2");
        t.recall("1");
        assert_eq!((t.rows[0].m.kind, t.rows[0].old_text.as_str(), t.rows[1].old_text.as_str()), (Kind::Recalled, "2", ""));
        t.rows[1].translation = "uno".into();
        t.rows[1].m.gone = true;
        t.update(&msg("1", 1));
        assert!(t.rows[1].m.gone && t.rows[1].translation == "uno" && t.rows[1].m.kind == Kind::Text);
    }
}
