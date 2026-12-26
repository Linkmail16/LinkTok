use super::UserCard;
use crate::text::{Bold, Text, TextOut};
use crate::theme::theme;
use egui::{Color32, Ui};

#[must_use]
pub struct MentionText {
    parts: Vec<(String, Option<String>)>,
    size: f32,
    color: Option<Color32>,
    mention: Option<Color32>,
    lines: usize,
    line_height: f32,
    selectable: bool,
}

const KEY: &str = "mention:";

impl MentionText {
    pub fn comment(c: &lk_model::Comment) -> Self {
        let marks: Vec<_> = c.mentions.iter().map(|m| (m.start, m.end, format!("{KEY}{}", m.uid))).collect();
        Self::parts(crate::text::split_marks(&c.text, &marks))
    }

    pub fn message(text: &str, mentions: &[lk_dm::Mention]) -> Self {
        let mut list: Vec<_> = mentions.iter().filter(|m| m.start < m.end && text.get(m.start..m.end).is_some()).collect();
        list.sort_by_key(|m| m.start);
        let (mut parts, mut at) = (Vec::new(), 0);
        for m in list {
            if m.start < at {
                continue;
            }
            parts.push((text[at..m.start].to_owned(), None));
            parts.push((text[m.start..m.end].to_owned(), Some(format!("{KEY}{}", m.uid))));
            at = m.end;
        }
        parts.push((text[at..].to_owned(), None));
        parts.retain(|p| !p.0.is_empty());
        Self::parts(parts)
    }

    fn parts(parts: Vec<(String, Option<String>)>) -> Self {
        Self { parts, size: 14.0, color: None, mention: None, lines: usize::MAX, line_height: 1.0, selectable: true }
    }

    pub fn size(mut self, px: f32) -> Self {
        self.size = px;
        self
    }

    pub fn color(mut self, c: Color32) -> Self {
        self.color = Some(c);
        self
    }

    pub fn mention_color(mut self, c: Color32) -> Self {
        self.mention = Some(c);
        self
    }

    pub fn lines(mut self, n: usize) -> Self {
        self.lines = n;
        self
    }

    pub fn line_height(mut self, k: f32) -> Self {
        self.line_height = k;
        self
    }

    pub fn fixed(mut self) -> Self {
        self.selectable = false;
        self
    }

    pub fn text(self) -> Text {
        let color = self.mention.unwrap_or(theme().accent);
        let mut t = Text::new("").size(self.size).lines(self.lines).line_height(self.line_height);
        if let Some(c) = self.color {
            t = t.color(c);
        }
        for (piece, key) in self.parts {
            t = match key {
                Some(k) => t.link_styled(piece, k, color, Bold),
                None => t.push(piece),
            };
        }
        if self.selectable { t.selectable() } else { t }
    }

    pub fn show(self, ui: &mut Ui) -> TextOut {
        self.text().show(ui)
    }
}

pub fn open_mention(out: &TextOut, card: &mut UserCard, cx: &mut crate::app::AppCtx) {
    if let Some(uid) = out.link.as_deref().and_then(|l| l.strip_prefix(KEY)).filter(|u| !u.is_empty() && *u != "0") {
        card.open(uid, "", "", "", cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posiciones_en_utf16_y_en_bytes() {
        let m = lk_model::Mention { start: 3, end: 7, uid: "7".into(), ..Default::default() };
        let c = lk_model::Comment { text: "😀 @ana 😀".into(), mentions: vec![m], ..Default::default() };
        let parts = MentionText::comment(&c).parts;
        assert_eq!(parts, [("😀 ".into(), None), ("@ana".into(), Some("mention:7".into())), (" 😀".into(), None)]);

        let text = "ñ @ana y @beto";
        let at = |s: &str| text.find(s).unwrap();
        let m = |name: &str, uid: &str| lk_dm::Mention { start: at(name), end: at(name) + name.len(), uid: uid.into() };
        let broken = lk_dm::Mention { start: 1, end: 2, uid: "x".into() };
        let parts = MentionText::message(text, &[m("@beto", "2"), broken, m("@ana", "1")]).parts;
        assert_eq!(parts.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["ñ ", "@ana", " y ", "@beto"]);
    }
}
