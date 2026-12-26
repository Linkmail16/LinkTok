use crate::components::{Popup, Side};
use crate::shared::{Pills, entry, split};
use crate::text::{self, Bold, SemiBold};
use egui::{Context, Pos2, Rect};
use lk_lang::tr;
use lk_model::LiveStream;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pick {
    Stream(usize),
    Orientation(bool),
    Float,
    Wide,
    Reload,
    Share,
    Copy,
}

pub(super) struct Now<'a> {
    pub streams: &'a [LiveStream],
    pub stream: usize,
    pub horizontal: bool,
    pub wide: bool,
}

pub(super) fn quality_name(s: &LiveStream) -> &str {
    match s.key.as_str() {
        "ao" => tr!("Solo audio"),
        "origin" => tr!("Original⟦calidad del video⟧"),
        _ => &s.label,
    }
}

#[derive(Default)]
pub(super) struct Menu(Popup);
impl Menu {
    pub fn open(&mut self, ctx: &Context, at: Pos2) {
        self.0.open_at(ctx, at);
    }

    pub fn close(&mut self) {
        self.0.close();
    }

    pub fn is_open(&self) -> bool {
        self.0.is_open()
    }

    pub fn show(&mut self, ctx: &Context, now: &Now) -> Option<Pick> {
        if !self.is_open() {
            return None;
        }
        let p = ctx.debug_painter();
        let pill = |label: &str| (text::width(&p, label, text::font(12.0, Bold)) + 18.0).max(38.0);
        let streams = Pills {
            items: now.streams.iter().enumerate().map(|(i, s)| (pill(quality_name(s)), quality_name(s), i == now.stream)).collect(),
        };
        let ways = Pills {
            items: [(tr!("Vertical"), false), (tr!("Horizontal"), true)].map(|(name, h)| (pill(name), name, h == now.horizontal)).into(),
        };
        let mut picked = None;
        let chat = if now.wide { ("minimize", tr!("Mostrar el chat")) } else { ("maximize", tr!("Ocultar el chat")) };
        let need = |label: &str, extra: f32| 79.0 + text::width(&p, label, text::font(14.0, SemiBold)).ceil() + extra;
        let rows = [
            need(tr!("Calidad"), streams.width()),
            need(tr!("Orientación"), ways.width()),
            need(tr!("Reproductor flotante"), 0.0),
            need(chat.1, 0.0),
        ];
        self.0.width(rows.into_iter().fold((140.0 + streams.width()).max(340.0), f32::max)).style(8.0, 14.0);
        self.0.show(ctx, Rect::NOTHING, Side::Point, |ui| {
            if !now.streams.is_empty() {
                let (r, _) = entry(ui, "settings", tr!("Calidad"), false);
                picked = streams.show(ui, r.right() - 10.0, r.center().y, "calidad").map(Pick::Stream);
            }
            let (r, _) = entry(ui, "rotate", tr!("Orientación"), false);
            if let Some(i) = ways.show(ui, r.right() - 10.0, r.center().y, "orientación") {
                picked = Some(Pick::Orientation(i == 1));
            }
            let mut row = |ui: &mut egui::Ui, pick, icon, label| {
                if entry(ui, icon, label, true).1 {
                    picked = Some(pick);
                }
            };
            row(ui, Pick::Float, "pip", tr!("Reproductor flotante"));
            row(ui, Pick::Wide, chat.0, chat.1);
            row(ui, Pick::Reload, "refresh", tr!("Volver a cargar"));
            split(ui);
            row(ui, Pick::Share, "share", tr!("Compartir"));
            row(ui, Pick::Copy, "link", tr!("Copiar enlace"));
        });
        if picked.is_some_and(|p| !matches!(p, Pick::Stream(_) | Pick::Orientation(_))) {
            self.close();
        }
        picked
    }
}
