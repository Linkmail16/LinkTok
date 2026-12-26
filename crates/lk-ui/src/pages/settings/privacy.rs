use super::parts::{Label, card, head, need, rule, title, wrap};
use crate::app::AppCtx;
use crate::components::{LkButton, Spinner, Toggle, at};
use crate::icons::Icon;
use crate::text::{self, Bold, Medium, Regular, SemiBold};
use crate::theme::theme;
use egui::{Align2, CursorIcon, Rect, Sense, Ui, pos2, vec2};
use lk_lang::{key, tr};
use lk_model::AccountSettings;
use serde_json::Value;
use std::collections::HashSet;

struct Item {
    key: &'static str,
    title: &'static str,
    options: &'static [(i32, &'static str)],
}

const WHO: &[(i32, &str)] = &[(0, key!("Todos")), (1, key!("Amigos")), (3, key!("Nadie"))];
const REMIX: &[(i32, &str)] = &[(1, key!("Todos")), (4, key!("Amigos")), (5, key!("Nadie"))];
const INBOX: &[(i32, &str)] = &[(1, key!("Bandeja de entrada")), (2, key!("Solicitudes")), (3, key!("No recibir"))];
const fn item(key: &'static str, title: &'static str, options: &'static [(i32, &'static str)]) -> Item {
    Item { key, title, options }
}

const PRIVACY: [Item; 8] = [
    item("private_account", key!("Cuenta privada"), &[]),
    item("comment", key!("Quién puede comentar tus videos"), WHO),
    item("duet", key!("Quién puede hacer dúos con tus videos"), WHO),
    item("stitch", key!("Quién puede hacer Stitch con tus videos"), WHO),
    item("allow_ai_remix", key!("Quién puede remezclar tus videos"), REMIX),
    item("dm_setting_friends", key!("Mensajes de amigos"), INBOX),
    item("dm_setting_others", key!("Mensajes de otras personas"), INBOX),
    item("dm_setting_potential_connection", key!("Mensajes de posibles contactos"), INBOX),
];
const PRIVATE_NOTE: &str = key!("Solo las personas que apruebes podrán seguirte y ver tus videos.");
const PUSH: [(&str, &str, &str); 11] = [
    ("noticeWebappPush", "notice_webapp_push", key!("Notificaciones en el navegador")),
    ("diggPush", "digg_push", key!("Me gusta")),
    ("commentPush", "comment_push", key!("Comentarios")),
    ("followPush", "follow_push", key!("Nuevos seguidores")),
    ("mentionPush", "mention_push", key!("Menciones y etiquetas")),
    ("imPush", "im_push", key!("Mensajes directos")),
    ("followNewVideoPush", "follow_new_video_push", key!("Videos de cuentas que sigues")),
    ("recommendVideoPush", "recommend_video_push", key!("Videos recomendados")),
    ("livePush", "live_push", key!("Directos")),
    ("liveInnerPush", "live_inner_push", key!("Actividad durante directos")),
    ("otherChannel", "other_channel", key!("Otras notificaciones")),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Allowed {
    Yes,
    Locked,
    Missing,
}

#[derive(Default)]
pub(super) struct Account {
    settings: Option<AccountSettings>,
    loading: bool,
    error: String,
    pending: HashSet<String>,
}

impl Account {
    pub fn load(&mut self, cx: &AppCtx) {
        (self.loading, self.error) = (true, String::new());
        cx.clients.api.fetch_account_settings();
    }

    pub fn retry(&mut self, cx: &AppCtx) {
        if !self.error.is_empty() && !self.loading {
            self.load(cx);
        }
    }

    pub fn event(&mut self, e: &lk_api::Event, cx: &mut AppCtx) {
        use lk_api::Event::*;
        match e {
            AccountSettingsReceived(s) => (self.loading, self.settings) = (false, Some(s.clone())),
            AccountSettingsError(m) => (self.loading, self.error) = (false, m.clone()),
            PrivacySettingResult { field, value, ok, message, privacy } => {
                self.pending.remove(&format!("privacy:{field}"));
                if !ok {
                    cx.toast(tr!("No se pudo guardar: %1", message), "alert");
                    return;
                }
                if let Some(s) = &mut self.settings {
                    if privacy.is_empty() {
                        s.privacy.insert(field.clone(), (*value).into());
                    } else {
                        s.privacy.clone_from(privacy);
                    }
                    if field == "private_account" {
                        s.private_account = *value == 1;
                    }
                }
                cx.toast(tr!("Ajuste guardado"), "check");
            }
            PushSettingResult { field, value, ok, message } => {
                self.pending.remove(&format!("push:{field}"));
                if !ok {
                    cx.toast(tr!("No se pudo guardar: %1", message), "alert");
                } else if let Some(s) = &mut self.settings {
                    let key = PUSH.iter().find(|p| p.1 == field).map_or(field.as_str(), |p| p.0);
                    s.push.insert(key.into(), (*value).into());
                }
            }
            _ => {}
        }
    }

    fn value(&self, key: &str) -> Option<i64> {
        let s = self.settings.as_ref()?;
        match s.privacy.get(key) {
            Some(v) => v.as_i64().or(Some(-1)),
            None => (key == "private_account").then_some(i64::from(s.private_account)),
        }
    }

    fn exists(&self, key: &str) -> bool {
        self.value(key).is_some() || self.settings.as_ref().is_some_and(|s| s.restriction.contains_key(key))
    }

    fn allowed(&self, key: &str, value: i32) -> Allowed {
        let values = self.settings.as_ref().and_then(|s| s.restriction.get(key)).and_then(|r| r["values"].as_array());
        let Some(values) = values else { return Allowed::Yes };
        match values.iter().find(|v| v["value"].as_i64() == Some(value.into())) {
            Some(v) if v["res_type"] == 0 => Allowed::Yes,
            Some(_) => Allowed::Locked,
            None => Allowed::Missing,
        }
    }

    pub fn privacy(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        title(ui, tr!("Privacidad"), tr!("Controla quién puede ver e interactuar con tu contenido."));
        if self.settings.is_some() {
            self.privacy_card(ui, cx);
        }
        self.status(ui, cx);
    }

    fn privacy_card(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        let t = theme();
        let w = ui.available_width() - 40.0;
        let shown: Vec<&Item> = PRIVACY.iter().filter(|i| self.exists(i.key)).collect();
        let font = |on: bool| text::font(13.0, if on { Bold } else { Medium });
        let mut rows = Vec::new();
        for i in &shown {
            let (now, busy) = (self.value(i.key), self.pending.contains(&format!("privacy:{}", i.key)));
            let head =
                wrap(ui.painter(), lk_lang::text(i.title), 14.0, SemiBold, t.text, w - if i.options.is_empty() { 60.0 } else { 0.0 });
            if i.options.is_empty() {
                let note = wrap(ui.painter(), lk_lang::text(PRIVATE_NOTE), 12.0, Regular, t.text_mute, w - 60.0);
                let h = (head.size().y + 3.0 + note.size().y).max(26.0);
                rows.push((h + 32.0, head, Some(note), Vec::new(), now, busy, h));
                continue;
            }
            let (mut x, mut y, mut chips) = (0.0, 0.0, Vec::new());
            for &(value, label) in i.options {
                let label = lk_lang::text(label);
                let state = self.allowed(i.key, value);
                if state == Allowed::Missing {
                    continue;
                }
                let on = now == Some(value.into());
                let cw = text::width(ui.painter(), label, font(on)) + 28.0;
                if x > 0.0 && x + cw > w {
                    (x, y) = (0.0, y + 42.0);
                }
                chips.push((vec2(x, y), cw, value, label, state, on));
                x += cw + 8.0;
            }
            let h = head.size().y.max(26.0);
            rows.push((h + 10.0 + y + 34.0 + 32.0, head, None, chips, now, busy, h));
        }
        let area = card(ui, rows.iter().map(|r| r.0).sum::<f32>() + 8.0);
        let mut top = area.top() + 4.0;
        for (n, (item, (height, title, note, chips, now, busy, h))) in shown.iter().zip(rows).enumerate() {
            let row = Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), height));
            top += height;
            if n > 0 {
                rule(ui.painter(), row);
            }
            let at0 = row.min + vec2(20.0, 16.0);
            let texts = title.size().y + note.as_ref().map_or(0.0, |g| 3.0 + g.size().y);
            let y = at0.y + (h - texts) / 2.0;
            let under = text::put(ui.painter(), pos2(at0.x, y), Align2::LEFT_TOP, title).bottom();
            if let Some(note) = note {
                text::put(ui.painter(), pos2(at0.x, under + 3.0), Align2::LEFT_TOP, note);
                let r = Rect::from_center_size(pos2(row.right() - 42.0, at0.y + h / 2.0), vec2(44.0, 26.0));
                if at(ui, r, |ui| ui.add(Toggle::new(now == Some(1)).busy(busy))).clicked() {
                    self.save_privacy(item.key, i32::from(now != Some(1)), cx);
                }
            }
            let mut end = at0 + vec2(0.0, h + 10.0);
            for (offset, cw, value, label, state, on) in chips {
                let r = Rect::from_min_size(at0 + vec2(0.0, h + 10.0) + offset, vec2(cw, 34.0));
                end = pos2(r.right() + 8.0, r.top());
                let free = state == Allowed::Yes && !on && !busy;
                let m = ui.interact(r, ui.unique_id().with((item.key, value)), if free { Sense::click() } else { Sense::hover() });
                let m = if free { m.on_hover_cursor(CursorIcon::PointingHand) } else { m };
                let mut p = ui.painter().clone();
                if state == Allowed::Locked && !on {
                    p.multiply_opacity(0.4);
                }
                let fill = if on {
                    t.text
                } else if m.hovered() && free {
                    t.surface_hover
                } else {
                    t.surface_hi
                };
                p.rect_filled(r, 17.0, fill);
                text::draw(&p, r.center(), Align2::CENTER_CENTER, label, font(on), if on { t.bg } else { t.text_dim });
                if m.clicked() {
                    self.save_privacy(item.key, value, cx);
                }
            }
            if busy && !item.options.is_empty() {
                Spinner::new().size(18.0).paint(ui.painter(), end + vec2(9.0, 9.0));
            }
        }
    }

    fn save_privacy(&mut self, key: &str, value: i32, cx: &AppCtx) {
        self.pending.insert(format!("privacy:{key}"));
        cx.clients.api.set_privacy_setting(key, value);
    }

    pub fn push(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        if let Some(s) = &self.settings {
            head(ui, tr!("En tu cuenta de TikTok (teléfono y web)"));
            let w = ui.available_width() - 100.0;
            let labels: Vec<Label> = PUSH.iter().map(|p| Label::new(ui.painter(), lk_lang::text(p.2), "", w)).collect();
            let height = |l: &Label| (l.height() + 24.0).max(56.0);
            let area = card(ui, labels.iter().map(height).sum::<f32>() + 8.0);
            let mut change = None;
            let mut y = area.top() + 4.0;
            for (i, ((key, field, _), label)) in PUSH.into_iter().zip(labels).enumerate() {
                let row = Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), height(&label)));
                y = row.bottom();
                if i > 0 {
                    rule(ui.painter(), row);
                }
                label.paint(ui.painter(), row.left() + 20.0, row.center().y);
                let on = s.push.get(key).and_then(Value::as_i64) == Some(1);
                let busy = self.pending.contains(&format!("push:{field}"));
                let r = Rect::from_center_size(pos2(row.right() - 42.0, row.center().y), vec2(44.0, 26.0));
                if at(ui, r, |ui| ui.push_id(field, |ui| ui.add(Toggle::new(on).busy(busy))).inner).clicked() {
                    change = Some((field, i32::from(!on)));
                }
            }
            if let Some((field, value)) = change {
                self.pending.insert(format!("push:{field}"));
                cx.clients.api.set_push_setting(field, value);
            }
        }
        self.status(ui, cx);
    }

    fn status(&mut self, ui: &mut Ui, cx: &AppCtx) {
        let t = theme();
        if self.loading {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 80.0), Sense::hover());
            Spinner::new().size(28.0).paint(ui.painter(), r.center());
        }
        if !self.error.is_empty() {
            let retry = tr!("Reintentar");
            let bw = (need(ui.painter(), retry) + 65.0).max(140.0);
            let said = wrap(
                ui.painter(),
                &tr!("No se pudo cargar la configuración: %1", self.error),
                13.0,
                Regular,
                t.text_dim,
                ui.available_width() - bw - 44.0,
            );
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), said.size().y.max(44.0)), Sense::hover());
            let y = r.center().y;
            Icon::new("alert").size(20.0).color(t.accent).paint(ui.painter(), pos2(r.left() + 10.0, y));
            let end = text::put(ui.painter(), pos2(r.left() + 32.0, y), Align2::LEFT_CENTER, said).right();
            let b = Rect::from_center_size(pos2(end + 12.0 + bw / 2.0, y), vec2(bw, 44.0));
            if at(ui, b, |ui| ui.add(LkButton::new(retry).icon("refresh").secondary())).clicked() {
                self.load(cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn opciones_que_deja_la_cuenta() {
        let map = |v: Value| v.as_object().cloned().unwrap();
        let settings = AccountSettings {
            private_account: true,
            privacy: map(json!({ "comment": 1 })),
            restriction: map(
                json!({ "comment": { "values": [{ "value": 0, "res_type": 2 }, { "value": 1, "res_type": 0 }] }, "duet": {} }),
            ),
            ..Default::default()
        };
        let a = Account { settings: Some(settings), ..Default::default() };
        assert_eq!((a.value("private_account"), a.value("comment"), a.value("stitch")), (Some(1), Some(1), None));
        assert_eq!([0, 1, 3].map(|v| a.allowed("comment", v)), [Allowed::Locked, Allowed::Yes, Allowed::Missing]);
        assert!(a.exists("duet") && !a.exists("stitch") && a.allowed("duet", 3) == Allowed::Yes);
    }

    #[test]
    fn se_guarda_lo_que_respondio_tiktok() {
        let ctx = egui::Context::default();
        let mut cx = AppCtx::offline(&ctx);
        let mut a = Account { settings: Some(AccountSettings::default()), ..Default::default() };
        a.pending.insert("push:digg_push".into());
        a.event(&lk_api::Event::PushSettingResult { field: "digg_push".into(), value: 1, ok: true, message: String::new() }, &mut cx);
        assert!(a.pending.is_empty() && a.settings.as_ref().unwrap().push["diggPush"] == 1);
        let result = |ok| lk_api::Event::PrivacySettingResult {
            field: "private_account".into(),
            value: 1,
            ok,
            message: "no".into(),
            privacy: Default::default(),
        };
        a.event(&result(false), &mut cx);
        assert_eq!(a.value("private_account"), Some(0));
        assert_eq!(cx.toast.as_ref().unwrap().text, "No se pudo guardar: no");
        a.event(&result(true), &mut cx);
        assert_eq!(a.value("private_account"), Some(1));
    }
}
