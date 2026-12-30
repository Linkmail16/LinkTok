mod body;
mod view;

use super::{SharePopup, UserCard};
use crate::app::AppCtx;
use crate::clients::Event;
use crate::components::{Attached, Candidate, CommentInput, Media, MentionRange, turn};
use crate::pages::messages::stickers::{Choice, StickerPicker};
use lk_api::CaptchaEvent;
use lk_lang::tr;
use lk_model::{Comment, Item, Mention};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;

struct Thread {
    c: Comment,
    replies: Vec<Comment>,
    shown: usize,
    expanded: bool,
    cursor: i32,
    more: bool,
    loading: bool,
}

impl From<Comment> for Thread {
    fn from(mut c: Comment) -> Self {
        let replies = std::mem::take(&mut c.preview);
        Self { shown: replies.len(), c, replies, expanded: false, cursor: 0, more: false, loading: false }
    }
}

impl Thread {
    fn visible(&self) -> usize {
        if self.expanded { self.replies.len() } else { self.shown.min(self.replies.len()) }
    }

    fn remaining(&self) -> i64 {
        (self.c.replies - self.visible() as i64).max(0)
    }
}

type Draft = (String, Option<Attached>);
type Photo = (String, PathBuf);

fn first_image(files: Vec<PathBuf>) -> Option<PathBuf> {
    let known = |f: &PathBuf| {
        let ext = f.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        lk_desktop::dialogs::IMAGES.extensions.contains(&ext.as_str())
    };
    files.into_iter().find(known)
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Reply {
    cid: String,
    to: String,
    name: String,
}

impl Reply {
    fn at(&self) -> &str {
        if self.to.is_empty() { &self.cid } else { &self.to }
    }
}

struct Translation {
    done: Option<Comment>,
    shown: bool,
}

fn reworded(c: &Comment, text: &str) -> Comment {
    let wide: Vec<u16> = c.text.encode_utf16().collect();
    let (mut mentions, mut from) = (Vec::new(), 0);
    for m in &c.mentions {
        let Some(name) = wide.get(m.start..m.end).map(String::from_utf16_lossy).filter(|n| !n.is_empty()) else { continue };
        let Some(at) = text[from..].find(&name).map(|i| from + i) else { continue };
        from = at + name.len();
        let start = text[..at].encode_utf16().count();
        mentions.push(Mention { start, end: start + name.encode_utf16().count(), ..m.clone() });
    }
    Comment { text: text.into(), mentions, ..c.clone() }
}

type Place = (usize, Option<usize>);

pub struct CommentsPanel {
    video_id: String,
    total: i64,
    first: String,
    creator: String,
    threads: Vec<Thread>,
    next: i32,
    more: bool,
    loading: bool,
    error: String,
    stuck: Option<f32>,
    pub(super) search_word: String,

    input: CommentInput,
    posting: bool,
    sent: Option<Reply>,
    sent_media: Option<Attached>,
    left: Option<(String, Option<Draft>)>,
    reply: Option<Reply>,
    reply_input: CommentInput,
    reveal: bool,
    to_top: bool,
    turn: u64,
    candidates_asked: bool,
    deleting: Option<(String, Instant)>,
    translations: HashMap<String, Translation>,

    card: UserCard,
    share: SharePopup,
    stickers: StickerPicker,
    stickers_at: (egui::Rect, bool),
    picked: (crossbeam_channel::Sender<Photo>, crossbeam_channel::Receiver<Photo>),

    track: bool,
    opened: Instant,
    scrolled: bool,
    media_seen: HashSet<String>,
}

impl CommentsPanel {
    pub fn new(video_id: &str, total: i64, first: &str, cx: &AppCtx) -> Self {
        let mut me = Self {
            video_id: video_id.into(),
            total,
            first: first.into(),
            creator: String::new(),
            threads: Vec::new(),
            next: 0,
            more: false,
            loading: false,
            error: String::new(),
            stuck: None,
            search_word: String::new(),
            input: CommentInput::default(),
            posting: false,
            sent: None,
            sent_media: None,
            left: None,
            reply: None,
            reply_input: CommentInput::default(),
            reveal: false,
            to_top: false,
            turn: turn(),
            candidates_asked: false,
            deleting: None,
            translations: HashMap::new(),
            card: UserCard::default(),
            share: SharePopup::default(),
            stickers: StickerPicker::default(),
            stickers_at: (egui::Rect::NOTHING, false),
            picked: crossbeam_channel::unbounded(),
            track: false,
            opened: Instant::now(),
            scrolled: false,
            media_seen: HashSet::new(),
        };
        me.load(0, cx);
        me
    }

    pub fn creator(mut self, avatar: &str) -> Self {
        self.creator = avatar.into();
        self
    }

    pub(super) fn track(mut self) -> Self {
        self.track = true;
        self
    }

    pub fn video_id(&self) -> &str {
        &self.video_id
    }

    pub(super) fn follow(&mut self, item: &Item, cx: &AppCtx) {
        if self.posting {
            let draft = self.sent.take().is_none().then(|| (self.input.text.clone(), self.input.attached.clone()));
            self.left = Some((self.video_id.clone(), draft));
        }
        (self.video_id, self.total) = (item.id.clone(), item.stats.comments);
        self.first.clear();
        self.creator.clone_from(&item.author.avatar);
        self.posting = false;
        self.scrolled = false;
        self.media_seen.clear();
        self.stop_reply();
        self.reload(cx);
    }

    fn load(&mut self, cursor: i32, cx: &AppCtx) {
        self.loading = true;
        self.error.clear();
        cx.clients.api.fetch_comments(&self.video_id, cursor, if cursor == 0 { &self.first } else { "" });
    }

    fn reload(&mut self, cx: &AppCtx) {
        self.threads.clear();
        self.translations.clear();
        (self.more, self.next, self.turn) = (false, 0, turn());
        self.load(0, cx);
    }

    fn get(&self, (i, j): Place) -> Option<&Comment> {
        let t = self.threads.get(i)?;
        j.map_or(Some(&t.c), |j| t.replies.get(j))
    }

    fn get_mut(&mut self, (i, j): Place) -> Option<&mut Comment> {
        let t = self.threads.get_mut(i)?;
        match j {
            None => Some(&mut t.c),
            Some(j) => t.replies.get_mut(j),
        }
    }

    fn find(&self, cid: &str) -> Option<Place> {
        self.threads.iter().enumerate().find_map(|(i, t)| {
            if t.c.id == cid { Some((i, None)) } else { t.replies.iter().position(|r| r.id == cid).map(|j| (i, Some(j))) }
        })
    }

    fn more_replies(&mut self, i: usize, cx: &AppCtx) {
        let Some(t) = self.threads.get_mut(i) else { return };
        if self.track {
            cx.clients.api.comments_more_replies(&self.video_id, &t.c.id);
        }
        if !t.expanded && t.replies.len() > t.shown {
            t.expanded = true;
        } else if !t.loading {
            t.loading = true;
            cx.clients.api.fetch_replies(&self.video_id, &t.c.id, t.cursor, if t.cursor == 0 { 3 } else { 10 });
        }
    }

    fn start_reply(&mut self, at: Place) {
        let (Some(top), Some(c)) = (self.threads.get(at.0), self.get(at)) else { return };
        if self.reply.as_ref().is_some_and(|r| r.at() == c.id) {
            return self.reply_input.focus();
        }
        let name = if c.user.nickname.is_empty() { &c.user.username } else { &c.user.nickname };
        let to = if at.1.is_some() { c.id.clone() } else { String::new() };
        self.reply = Some(Reply { cid: top.c.id.clone(), to, name: name.clone() });
        self.reply_input = CommentInput::default();
        self.reply_input.candidates.clone_from(&self.input.candidates);
        self.reply_input.focus();
        self.reveal = true;
    }

    fn stop_reply(&mut self) {
        self.reply = None;
        self.reply_input = CommentInput::default();
        if self.stickers_at.1 {
            self.stickers.close();
        }
    }

    pub(super) fn menu_open(&self) -> bool {
        self.stickers.is_open() || self.input.menu_open() || self.reply_input.menu_open()
    }

    fn close_menus(&mut self) {
        self.stickers.close();
        self.input.close_menu();
        self.reply_input.close_menu();
    }

    fn ask_photo(&self, reply: bool, cx: &AppCtx) {
        let to = self.reply.as_ref().filter(|_| reply).map_or(String::new(), |r| r.at().to_owned());
        let (tx, wake) = (self.picked.0.clone(), cx.clients.wake.clone());
        lk_desktop::dialogs::pick_file(lk_desktop::window::in_front(), tr!("Foto"), lk_desktop::dialogs::IMAGES, move |f| {
            let _ = tx.send((to, f));
            wake();
        });
    }

    fn paste(&self, reply: bool, cx: &AppCtx) {
        let to = self.reply.as_ref().filter(|_| reply).map_or(String::new(), |r| r.at().to_owned());
        let (dm, tx, wake) = (cx.clients.dm.clone(), self.picked.0.clone(), cx.clients.wake.clone());
        std::thread::spawn(move || {
            if let Some(f) = first_image(dm.clipboard_media()) {
                let _ = tx.send((to, f));
                wake();
            }
        });
    }

    fn ask_sticker(&mut self, at: egui::Rect, reply: bool, cx: &AppCtx) {
        self.stickers_at = (at, reply);
        self.stickers.open(cx);
    }

    fn take_picked(&mut self) {
        while let Ok((to, file)) = self.picked.1.try_recv() {
            let input = match self.reply.as_ref().map(|r| r.at()) {
                _ if to.is_empty() => &mut self.input,
                Some(at) if at == to => {
                    self.reveal = true;
                    &mut self.reply_input
                }
                _ => continue,
            };
            input.attached = Some(Attached { image: crate::images::local(&file), what: Media::Photo(file) });
            input.focus();
        }
    }

    fn sticker_chosen(&mut self, choice: Choice, cx: &mut AppCtx) {
        let found = match choice {
            Choice::Saved(id) => cx.clients.dm.sticker(&id),
            Choice::New(s) => Some((s.url.clone(), s)).map(|(url, s)| (*s, url)),
        };
        let Some((sticker, image)) = found else { return cx.toast(tr!("Sticker desconocido"), "alert") };
        self.reveal |= self.stickers_at.1;
        let input = if self.stickers_at.1 { &mut self.reply_input } else { &mut self.input };
        input.attached = Some(Attached { image, what: Media::Sticker(sticker.into()) });
        input.focus();
    }

    fn publish(&mut self, text: &str, mentions: &[MentionRange], reply: Option<Reply>, cx: &AppCtx) {
        if self.posting {
            return;
        }
        let hooks = crate::dev::hooks();
        if hooks.testing && hooks.comment != self.video_id {
            return println!("dev: no se comenta");
        }
        self.posting = true;
        let mentions: Vec<Mention> =
            mentions.iter().map(|m| Mention { start: m.start, end: m.end, uid: m.id.clone(), ..Default::default() }).collect();
        let (cid, to) = reply.as_ref().map_or(("", ""), |r| (&r.cid, &r.to));
        let attached = if reply.is_some() { &self.reply_input } else { &self.input }.attached.clone();
        let (dm, what) = (cx.clients.dm.clone(), attached.as_ref().map(|a| a.what.clone()));
        cx.clients.api.post_comment_with(&self.video_id, text, &mentions, cid, to, async move {
            match what {
                Some(Media::Photo(file)) => dm.upload_comment_photo(&file).await.map(Some),
                Some(Media::Sticker(s)) => dm.comment_sticker(&s).map(Some),
                None => Ok(None),
            }
        });
        (self.sent, self.sent_media) = (reply, attached);
    }

    fn like(&mut self, at: Place, cx: &AppCtx) {
        let Some(c) = self.get_mut(at).filter(|c| !c.id.is_empty()) else { return };
        c.liked = !c.liked;
        c.likes = (c.likes + if c.liked { 1 } else { -1 }).max(0);
        let (cid, liked) = (c.id.clone(), c.liked);
        cx.clients.api.like_comment(&self.video_id, &cid, liked);
    }

    fn delete(&self, at: Place, cx: &AppCtx) {
        if let Some(c) = self.get(at).filter(|c| !c.id.is_empty()) {
            cx.clients.api.delete_comment(&self.video_id, &c.id);
        }
    }

    fn translate(&mut self, at: Place, cx: &AppCtx) {
        let Some((id, text)) = self.get(at).map(|c| (c.id.clone(), c.text.clone())) else { return };
        match self.translations.get_mut(&id) {
            Some(t) => t.shown = !t.shown,
            None => {
                self.translations.insert(id, Translation { done: None, shown: true });
                cx.clients.api.fetch_translation(&text, lk_lang::code());
            }
        }
    }

    fn translated(&mut self, text: &str, result: &str, cx: &mut AppCtx) {
        let all = self.threads.iter().flat_map(|t| std::iter::once(&t.c).chain(&t.replies));
        let mut failed = false;
        for c in all.filter(|c| c.text == text) {
            let Some(t) = self.translations.get_mut(&c.id).filter(|t| t.done.is_none()) else { continue };
            if result.is_empty() {
                failed = true;
                self.translations.remove(&c.id);
            } else {
                t.done = Some(reworded(c, result));
            }
        }
        if failed {
            cx.toast(tr!("No se pudo traducir"), "alert");
        }
    }

    pub fn event(&mut self, e: &Event, cx: &mut AppCtx) {
        self.card.event(e, cx);
        self.share.event(e, cx);
        self.stickers.event(e);
        match e {
            Event::Dm(lk_dm::Event::StickersChanged) => self.stickers.reload(cx),
            Event::Api(e) => self.api(e, cx),
            Event::Captcha(CaptchaEvent::Solved) if !self.error.is_empty() => self.reload(cx),
            _ => {}
        }
    }

    fn api(&mut self, e: &lk_api::Event, cx: &mut AppCtx) {
        use lk_api::Event::*;
        match e {
            CommentsReceived { item_id, comments, next_cursor, has_more } if *item_id == self.video_id => {
                if self.track && self.threads.is_empty() {
                    cx.clients.api.comments_loaded(item_id, self.opened.elapsed().as_millis() as i32);
                }
                self.more = *has_more && (!comments.is_empty() || *next_cursor != self.next);
                (self.loading, self.next) = (false, *next_cursor);
                for c in comments {
                    if self.find(&c.id).is_some() {
                        continue;
                    }
                    if !c.user.uid.is_empty() {
                        cx.clients.api.ask_stories(&c.user.uid);
                    }
                    self.threads.push(c.clone().into());
                }
            }
            Translated { text, to, result } if to == lk_lang::code() => self.translated(text, result, cx),
            CommentsError { item_id, message } if *item_id == self.video_id => {
                self.loading = false;
                self.error.clone_from(message);
                self.stuck = Some(f32::NAN);
            }
            RepliesReceived { comment_id, replies, next_cursor, has_more } => {
                let Some(t) = self.threads.iter_mut().find(|t| t.c.id == *comment_id) else { return };
                for r in replies {
                    if t.replies.iter().all(|o| o.id != r.id) {
                        t.replies.push(r.clone());
                    }
                }
                (t.cursor, t.more, t.loading, t.expanded) = (*next_cursor, *has_more, false, true);
            }
            RepliesError { comment_id, .. } => {
                let Some(t) = self.threads.iter_mut().find(|t| t.c.id == *comment_id) else { return };
                t.loading = false;
                cx.toast(tr!("No se pudieron cargar las respuestas"), "alert");
            }
            CommentPosted { item_id, .. } if self.left.as_ref().is_some_and(|l| l.0 == *item_id) => {
                let draft = self.left.take().and_then(|l| l.1);
                let said = if draft.is_some() { tr!("Comentario publicado") } else { tr!("Respuesta publicada") };
                if draft.is_some_and(|d| d.0 == self.input.text && d.1 == self.input.attached) {
                    self.input.clear();
                }
                cx.toast(said, "message");
            }
            CommentPostError { item_id, message } if self.left.as_ref().is_some_and(|l| l.0 == *item_id) => {
                self.left = None;
                cx.toast(tr!("No se pudo comentar: %1", message), "alert");
            }
            CommentPosted { item_id, comment } if *item_id == self.video_id => self.posted(comment, cx),
            CommentPostError { item_id, message } if *item_id == self.video_id => {
                self.posting = false;
                cx.toast(tr!("No se pudo comentar: %1", message), "alert");
            }
            CommentLikeResult { cid, liked, ok: false, error } => {
                if let Some(c) = self.find(cid).and_then(|at| self.get_mut(at)) {
                    c.liked = !liked;
                    c.likes = (c.likes + if *liked { -1 } else { 1 }).max(0);
                    cx.toast(if error.is_empty() { tr!("No se pudo dar el corazón") } else { error }, "alert");
                }
            }
            CommentDeleted { cid, ok, error } => {
                let Some(at) = self.find(cid) else { return };
                if !ok {
                    return cx.toast(if error.is_empty() { tr!("No se pudo eliminar el comentario") } else { error }, "alert");
                }
                match at {
                    (i, None) => _ = self.threads.remove(i),
                    (i, Some(j)) => {
                        let t = &mut self.threads[i];
                        t.replies.remove(j);
                        t.shown -= usize::from(j < t.shown);
                        t.c.replies = (t.c.replies - 1).max(0);
                    }
                }
                self.total = (self.total - 1).max(0);
                cx.toast(tr!("Comentario eliminado"), "check");
            }
            MentionCandidatesReceived(users) => {
                let of = |u: &lk_model::User| Candidate {
                    id: u.uid.clone(),
                    nickname: u.nickname.clone(),
                    username: u.username.clone(),
                    avatar: u.avatar.clone(),
                };
                self.input.candidates = users.iter().map(of).collect();
                self.reply_input.candidates.clone_from(&self.input.candidates);
            }
            _ => {}
        }
    }

    fn posted(&mut self, comment: &Comment, cx: &mut AppCtx) {
        self.posting = false;
        self.total += 1;
        let sent = self.sent.take();
        let mut comment = comment.clone();
        if let Some(Attached { image, what: Media::Sticker(s) }) = self.sent_media.take()
            && comment.sticker.is_empty()
        {
            (comment.sticker, comment.media_w, comment.media_h) = (image, s.w.max(0) as u32, s.h.max(0) as u32);
            comment.sticker_json = serde_json::to_string(&s).unwrap_or_default();
        }
        if sent.is_none() {
            self.input.clear();
        } else if self.reply == sent {
            self.stop_reply();
        }
        let thread = self.threads.iter_mut().find(|t| !comment.reply_id.is_empty() && t.c.id == comment.reply_id);
        let Some(t) = thread else {
            self.threads.insert(0, comment.into());
            self.to_top = true;
            return cx.toast(tr!("Comentario publicado"), "message");
        };
        let mut c = comment;
        if let Some(to) = sent.filter(|s| !s.to.is_empty() && c.reply_to_nick.is_empty() && c.reply_to.is_empty()) {
            (c.reply_to_nick, c.reply_to_cid) = (to.name, to.to);
        }
        t.replies.push(c);
        t.c.replies += 1;
        t.expanded = true;
        cx.toast(tr!("Respuesta publicada"), "message");
    }

    pub(super) fn dev(&mut self, act: &str, cx: &AppCtx) -> Option<u32> {
        let (name, arg) = act.split_once(':').unwrap_or((act, ""));
        let first = self.threads.iter().position(|t| t.c.replies > t.replies.len() as i64);
        match name {
            "say" => self.reply_input.text = arg.into(),
            "below" => self.input.text = arg.into(),
            "attach" => self.picked.0.send((String::new(), arg.into())).ok()?,
            "attach-reply" => self.picked.0.send((self.reply.as_ref()?.at().to_owned(), arg.into())).ok()?,
            "cancel" => self.stop_reply(),
            "translate-comments" => {
                let all = |(i, t): (usize, &Thread)| {
                    std::iter::once((i, None)).chain((0..t.visible()).map(move |j| (i, Some(j)))).collect::<Vec<_>>()
                };
                let places: Vec<Place> = self.threads.iter().enumerate().take(6).flat_map(all).collect();
                for at in places {
                    if self.get(at).is_some_and(|c| lk_api::comment_translatable(c, lk_lang::code())) {
                        self.translate(at, cx);
                    }
                }
                return Some(6000);
            }
            "more" => {
                self.more_replies(first?, cx);
                return Some(3500);
            }
            "reply" => {
                let i = first?;
                self.start_reply((i, (!self.threads[i].replies.is_empty()).then_some(0)));
            }
            _ => return None,
        }
        Some(1000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(cx: &AppCtx) -> CommentsPanel {
        CommentsPanel::new("1", 3, "", cx)
    }

    fn comment(id: &str, replies: i64, preview: &[&str]) -> Comment {
        let preview = preview.iter().map(|p| comment(p, 0, &[])).collect();
        Comment { id: id.into(), replies, preview, likes: 5, ..Default::default() }
    }

    fn received(p: &mut CommentsPanel, comments: Vec<Comment>, cx: &mut AppCtx) {
        p.event(&Event::Api(lk_api::Event::CommentsReceived { item_id: "1".into(), comments, next_cursor: 20, has_more: true }), cx);
    }

    #[test]
    fn respuestas_y_cuentas() {
        let ctx = egui::Context::default();
        let mut cx = AppCtx::offline(&ctx);
        let mut p = panel(&cx);
        received(&mut p, vec![comment("a", 5, &["r1"]), comment("b", 0, &[])], &mut cx);
        assert_eq!((p.threads[0].visible(), p.threads[0].remaining(), p.loading), (1, 4, false));
        let replies = vec![comment("r1", 0, &[]), comment("r2", 0, &[])];
        p.event(&Event::Api(lk_api::Event::RepliesReceived { comment_id: "a".into(), replies, next_cursor: 3, has_more: true }), &mut cx);
        assert_eq!((p.threads[0].visible(), p.threads[0].remaining()), (2, 3));
        p.threads[0].expanded = false;
        assert_eq!(p.threads[0].visible(), 1);

        p.start_reply((0, Some(1)));
        assert_eq!(p.reply.as_ref().map(|r| (r.cid.as_str(), r.at())), Some(("a", "r2")));
        (p.sent, p.posting) = (p.reply.clone(), true);
        let mine = Comment { reply_id: "a".into(), ..comment("r3", 0, &[]) };
        p.event(&Event::Api(lk_api::Event::CommentPosted { item_id: "1".into(), comment: mine.into() }), &mut cx);
        assert!(p.reply.is_none() && !p.posting && p.threads[0].expanded);
        assert_eq!((p.threads[0].c.replies, p.threads[0].replies[2].reply_to_cid.as_str()), (6, "r2"));

        let c = p.get_mut((1, None)).unwrap();
        (c.liked, c.likes) = (true, 6);
        p.event(&Event::Api(lk_api::Event::CommentLikeResult { cid: "b".into(), liked: true, ok: false, error: String::new() }), &mut cx);
        assert_eq!(p.get((1, None)).map(|c| (c.liked, c.likes)), Some((false, 5)));

        p.event(&Event::Api(lk_api::Event::CommentDeleted { cid: "r1".into(), ok: true, error: String::new() }), &mut cx);
        assert_eq!((p.threads[0].replies.len(), p.threads[0].shown, p.threads[0].c.replies, p.total), (2, 0, 5, 3));
    }

    #[test]
    fn se_traduce_y_se_vuelve_al_original() {
        let ctx = egui::Context::default();
        let mut cx = AppCtx::offline(&ctx);
        let mut p = panel(&cx);
        let mention = Mention { start: 3, end: 7, uid: "7".into(), ..Default::default() };
        let c = Comment { text: "hi @ana".into(), lang: "en".into(), mentions: vec![mention], ..comment("a", 0, &["r"]) };
        received(&mut p, vec![c], &mut cx);
        p.translate((0, None), &cx);
        assert!(p.translations["a"].shown && p.translations["a"].done.is_none());
        let arrives = |text: &str, to: &str, result: &str| {
            Event::Api(lk_api::Event::Translated { text: text.into(), to: to.into(), result: result.into() })
        };
        p.event(&arrives("hi @ana", "fr", "salut @ana"), &mut cx);
        assert!(p.translations["a"].done.is_none());
        p.event(&arrives("hi @ana", "es", "😀 hola @ana"), &mut cx);
        let done = p.translations["a"].done.as_ref().unwrap();
        assert_eq!((done.text.as_str(), done.mentions[0].start, done.mentions[0].end), ("😀 hola @ana", 8, 12));
        p.translate((0, None), &cx);
        assert!(!p.translations["a"].shown && p.threads[0].c.text == "hi @ana");
        p.threads[0].replies[0].text = "bye".into();
        p.translate((0, Some(0)), &cx);
        p.event(&arrives("bye", "es", ""), &mut cx);
        assert!(!p.translations.contains_key("r") && p.translations.contains_key("a"));
    }

    #[test]
    fn el_resaltado_no_se_repite() {
        let ctx = egui::Context::default();
        let mut cx = AppCtx::offline(&ctx);
        let mut p = CommentsPanel::new("1", 3, "b", &cx);
        received(&mut p, vec![comment("b", 0, &[]), comment("a", 0, &[])], &mut cx);
        received(&mut p, vec![comment("b", 0, &[]), comment("c", 0, &[])], &mut cx);
        assert_eq!(p.threads.iter().map(|t| t.c.id.as_str()).collect::<Vec<_>>(), ["b", "a", "c"]);
    }

    #[test]
    fn abrir_dos_veces_no_los_duplica() {
        let ctx = egui::Context::default();
        let mut cx = AppCtx::offline(&ctx);
        let mut p = panel(&cx);
        for _ in 0..2 {
            received(&mut p, vec![comment("a", 0, &[]), comment("b", 0, &[])], &mut cx);
        }
        assert_eq!(p.threads.len(), 2);
    }

    #[test]
    fn con_un_sticker() {
        let ctx = egui::Context::default();
        let mut cx = AppCtx::offline(&ctx);
        let mut p = panel(&cx);
        let s = lk_dm::Sticker { id: "7".into(), uri: "u".into(), w: 300, h: 150, url: "https://a/s.webp".into(), ..Default::default() };
        p.sticker_chosen(Choice::New(s.clone().into()), &mut cx);
        assert!(p.input.attached.is_some() && p.reply_input.attached.is_none());
        p.publish("", &[], None, &cx);
        p.event(&Event::Api(lk_api::Event::CommentPosted { item_id: "1".into(), comment: comment("x", 0, &[]).into() }), &mut cx);
        let c = &p.threads[0].c;
        assert_eq!((c.sticker.as_str(), c.media_w, c.media_h, p.input.attached.is_none()), ("https://a/s.webp", 300, 150, true));
        assert_eq!(serde_json::from_str::<lk_dm::Sticker>(&c.sticker_json).unwrap(), s);
        p.publish("hola", &[], None, &cx);
        p.event(&Event::Api(lk_api::Event::CommentPosted { item_id: "1".into(), comment: comment("y", 0, &[]).into() }), &mut cx);
        assert!(p.threads[0].c.sticker.is_empty());
        p.sticker_chosen(Choice::New(s.into()), &mut cx);
        p.publish("", &[], None, &cx);
        p.event(&Event::Api(lk_api::Event::CommentPostError { item_id: "1".into(), message: "no".into() }), &mut cx);
        assert!(p.input.attached.is_some() && !p.posting);
    }

    #[test]
    fn la_foto_va_a_la_caja_que_la_pidio() {
        let ctx = egui::Context::default();
        let mut cx = AppCtx::offline(&ctx);
        let mut p = panel(&cx);
        received(&mut p, vec![comment("a", 0, &[]), comment("b", 0, &[])], &mut cx);
        p.start_reply((0, None));
        for to in ["a", "b"] {
            p.picked.0.send((to.into(), "f.jpg".into())).unwrap();
            p.take_picked();
            assert!(p.input.attached.is_none());
        }
        assert_eq!(p.reply_input.attached.take().map(|a| a.what), Some(Media::Photo("f.jpg".into())));
        p.picked.0.send(("b".into(), "g.jpg".into())).unwrap();
        p.take_picked();
        assert!(p.reply_input.attached.is_none());
        p.picked.0.send((String::new(), "h.jpg".into())).unwrap();
        p.take_picked();
        assert!(p.input.attached.is_some());
    }

    #[test]
    fn de_lo_pegado_solo_una_imagen() {
        let pick = |l: &[&str]| first_image(l.iter().map(Into::into).collect());
        assert_eq!(pick(&["a.txt", "b.PNG", "c.jpg"]), Some("b.PNG".into()));
        assert_eq!(pick(&["a.mp4", "sin"]), None);
    }

    #[test]
    fn publicado_en_el_video_que_se_dejo() {
        let ctx = egui::Context::default();
        let mut cx = AppCtx::offline(&ctx);
        let mut p = panel(&cx);
        p.input.text = "hola".into();
        p.publish("hola", &[], None, &cx);
        p.follow(&Item { id: "2".into(), ..Default::default() }, &cx);
        assert!(!p.posting && p.input.text == "hola");
        p.event(&Event::Api(lk_api::Event::CommentPosted { item_id: "1".into(), comment: comment("x", 0, &[]).into() }), &mut cx);
        assert!(p.input.text.is_empty() && p.threads.is_empty());
        p.input.text = "uno".into();
        p.publish("uno", &[], None, &cx);
        p.follow(&Item { id: "3".into(), ..Default::default() }, &cx);
        p.input.text = "dos".into();
        p.event(&Event::Api(lk_api::Event::CommentPosted { item_id: "2".into(), comment: comment("y", 0, &[]).into() }), &mut cx);
        assert_eq!(p.input.text, "dos");
    }
}
