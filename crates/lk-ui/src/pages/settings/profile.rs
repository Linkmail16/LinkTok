use super::parts::{card, title, wrap};
use crate::anim;
use crate::app::AppCtx;
use crate::components::{Avatar, LkButton, LkInput, Spinner, at};
use crate::text::{self, Regular, SemiBold};
use crate::theme::theme;
use egui::{Align2, Color32, Rect, ScrollArea, Stroke, TextEdit, Ui, pos2, vec2};
use lk_lang::tr;
use lk_model::{Profile, ProfileChanges};
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::Arc;

const BIO_MAX: usize = 80;

#[derive(Default)]
pub(super) struct Edit {
    current: Option<Profile>,
    asked: bool,
    nick: String,
    bio: String,
    typed: (bool, bool),
    photo: Option<PathBuf>,
    chosen: Arc<Mutex<Option<PathBuf>>>,
    saving: bool,
}

impl Edit {
    pub fn load(&mut self, cx: &AppCtx) {
        if let Some(me) = &cx.me {
            self.asked = true;
            cx.clients.api.fetch_profile(&me.username);
        }
    }

    pub fn retry(&mut self, cx: &AppCtx) {
        if self.asked && self.current.as_ref().is_none_or(|p| p.partial) {
            self.load(cx);
        }
    }

    pub fn event(&mut self, e: &lk_api::Event, cx: &mut AppCtx) {
        match e {
            lk_api::Event::MeReceived(_) if !self.asked => self.load(cx),
            lk_api::Event::ProfileReceived { username, profile } if cx.me.as_ref().is_some_and(|m| m.username == *username) => {
                if !self.typed.0 {
                    self.nick.clone_from(&profile.user.nickname);
                }
                if !self.typed.1 {
                    self.bio.clone_from(&profile.signature);
                }
                self.current = Some(profile.clone());
            }
            lk_api::Event::ProfileUpdateResult { ok: true, .. } => {
                (self.saving, self.photo) = (false, None);
                cx.toast(tr!("Perfil actualizado"), "check");
                self.load(cx);
                cx.clients.api.fetch_me();
            }
            lk_api::Event::ProfileUpdateResult { message, .. } => {
                self.saving = false;
                cx.toast(tr!("No se pudo actualizar: %1", message), "alert");
            }
            _ => {}
        }
    }

    fn changes(&self, username: &str) -> Option<ProfileChanges> {
        let p = self.current.as_ref()?;
        let changes = ProfileChanges {
            username: username.into(),
            nickname: (self.nick != p.user.nickname).then(|| self.nick.clone()),
            signature: (self.bio != p.signature).then(|| self.bio.clone()),
            avatar_file: self.photo.clone(),
        };
        (changes.nickname.is_some() || changes.signature.is_some() || changes.avatar_file.is_some()).then_some(changes)
    }

    fn choose(&self, cx: &AppCtx) {
        let window = lk_desktop::window::in_front();
        let (chosen, wake) = (self.chosen.clone(), cx.clients.wake.clone());
        let images = lk_desktop::dialogs::Filter { name: tr!("Imágenes"), ..lk_desktop::dialogs::IMAGES };
        lk_desktop::dialogs::pick_file(window, tr!("Elegir foto de perfil"), images, move |file| {
            *chosen.lock() = Some(file);
            wake();
        });
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut AppCtx) {
        let t = theme();
        if let Some(file) = self.chosen.lock().take() {
            self.photo = Some(file);
        }
        let me = cx.me.clone().unwrap_or_default();
        title(ui, tr!("Editar perfil"), &if me.username.is_empty() { String::new() } else { format!("@{}", me.username) });

        let area = card(ui, 128.0);
        let c = area.center().y;
        let photo = self.photo.as_ref().map(|f| crate::images::local(f));
        let photo = photo.as_deref().or(self.current.as_ref().map(|p| p.user.avatar.as_str())).unwrap_or(&me.avatar);
        Avatar::new(photo).size(88.0).paint(ui.painter(), pos2(area.left() + 64.0, c), cx);
        let x = area.left() + 128.0;
        text::draw(ui.painter(), pos2(x, c - 35.1), Align2::LEFT_TOP, tr!("Foto de perfil"), text::font(14.0, SemiBold), t.text);
        let change = at(ui, Rect::from_min_size(pos2(x, c - 8.9), vec2(200.0, 44.0)), |ui| {
            ui.add(LkButton::new(tr!("Cambiar foto")).icon("camera").secondary())
        });
        if change.clicked() {
            self.choose(cx);
        }
        if self.photo.is_some() {
            let r = Rect::from_min_size(pos2(change.rect.right() + 8.0, c - 8.9), vec2(140.0, 44.0));
            if at(ui, r, |ui| ui.add(LkButton::new(tr!("Descartar")).secondary())).clicked() {
                self.photo = None;
            }
        }

        let bold = || text::font(14.0, SemiBold);
        let small = || text::font(12.0, Regular);
        let w = ui.available_width() - 40.0;
        let wait = wrap(ui.painter(), tr!("El nombre solo se puede cambiar una vez cada 7 días."), 12.0, Regular, t.text_mute, w);
        let name = 80.2 + wait.size().y;
        let area = card(ui, 8.0 + 40.0 + name + 122.2 + 44.0 + 18.0 * 2.0);
        let x = area.left() + 20.0;
        let mut y = area.top() + 24.0;
        text::draw(ui.painter(), pos2(x, y), Align2::LEFT_TOP, tr!("Nombre"), bold(), t.text);
        let r = Rect::from_min_size(pos2(x, y + 26.2), vec2(w, 46.0));
        self.typed.0 |= at(ui, r, |ui| LkInput::new(&mut self.nick).hint(tr!("Tu nombre")).limit(30).width(w).show(ui)).changed();
        text::put(ui.painter(), pos2(x, y + 80.2), Align2::LEFT_TOP, wait);

        y += name + 18.0;
        let length = self.bio.encode_utf16().count();
        text::draw(ui.painter(), pos2(x, y), Align2::LEFT_TOP, tr!("Biografía"), bold(), t.text);
        let color = if length > BIO_MAX { t.accent } else { t.text_mute };
        text::draw(ui.painter(), pos2(x + w, y), Align2::RIGHT_TOP, &format!("{length}/{BIO_MAX}"), small(), color);
        self.typed.1 |= bio_box(ui, Rect::from_min_size(pos2(x, y + 26.2), vec2(w, 96.0)), &mut self.bio);

        y += 122.2 + 18.0;
        let changes = self.changes(&me.username);
        let ready = changes.is_some() && !self.saving && length <= BIO_MAX;
        let label = if self.saving { tr!("Guardando…") } else { tr!("Guardar cambios") };
        let button = LkButton::new(label).icon(if self.saving { "" } else { "check" }).enabled(ready).faded(0.45);
        let r = at(ui, Rect::from_min_size(pos2(x, y), vec2(200.0, 44.0)), |ui| ui.add(button));
        if self.saving {
            Spinner::new().size(20.0).paint(ui.painter(), pos2(r.rect.right() + 22.0, r.rect.center().y));
        }
        if let Some(changes) = changes.filter(|_| r.clicked()) {
            self.saving = true;
            cx.clients.api.update_profile(changes);
        }
    }
}

fn bio_box(ui: &mut Ui, r: Rect, text: &mut String) -> bool {
    let t = theme();
    let id = ui.unique_id().with("biografía");
    let on = ui.memory(|m| m.has_focus(id));
    let fill = anim::color(ui.ctx(), id.with("f"), if on { t.surface_hi } else { t.surface }, 0);
    crate::paint::rect(ui.painter(), r, 12.0, fill, Stroke::new(1.0, if on { t.accent } else { t.border }));
    let back = ui.interact(r, id.with("fondo"), egui::Sense::click());
    let inner = r.shrink2(vec2(14.0, 10.0));
    let align = text::typing_align(text);
    let changed = crate::mirror::island(ui, inner, |ui| {
        at(ui, inner, |ui| {
            ui.set_clip_rect(inner);
            ScrollArea::vertical()
                .id_salt("biografía")
                .auto_shrink(false)
                .show(ui, |ui| {
                    let hint = egui::RichText::new(tr!("Cuéntale al mundo sobre ti")).font(text::font(14.0, Regular)).color(t.text_mute);
                    let edit = TextEdit::multiline(text)
                        .id(id)
                        .font(text::font(14.0, Regular))
                        .text_color(t.text)
                        .background_color(Color32::TRANSPARENT);
                    ui.add(
                        edit.frame(egui::Frame::NONE)
                            .margin(egui::Margin::ZERO)
                            .desired_width(inner.width())
                            .desired_rows(4)
                            .align(Align2([align, egui::Align::TOP]))
                            .hint_text(hint),
                    )
                    .changed()
                })
                .inner
        })
    });
    if back.clicked() {
        ui.memory_mut(|m| m.request_focus(id));
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use lk_model::User;

    #[test]
    fn solo_se_manda_lo_que_cambio() {
        let ctx = egui::Context::default();
        let mut cx = AppCtx::offline(&ctx);
        cx.me = Some(User { username: "yo".into(), ..Default::default() });
        let mut e = Edit::default();
        let profile =
            Profile { user: User { nickname: "Yo".into(), ..Default::default() }, signature: "hola".into(), ..Default::default() };
        let arrive = lk_api::Event::ProfileReceived { username: "yo".into(), profile };
        assert!(e.changes("yo").is_none());
        e.event(&arrive, &mut cx);
        assert_eq!((e.nick.as_str(), e.bio.as_str(), e.changes("yo")), ("Yo", "hola", None));
        (e.bio, e.typed.1) = ("adiós".into(), true);
        let c = e.changes("yo").unwrap();
        assert_eq!((c.nickname, c.signature.as_deref()), (None, Some("adiós")));
        e.event(&arrive, &mut cx);
        assert_eq!(e.bio, "adiós");
    }
}
