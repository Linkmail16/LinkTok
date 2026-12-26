use super::parts::{Label, Pick, capital, card, minutes, title, wrap};
use crate::app::AppCtx;
use crate::components::{Toggle, at};
use crate::text::{self, Bold, Regular};
use crate::theme::{rgb, theme};
use chrono::{Datelike, Days, Local, NaiveDate, NaiveTime, TimeZone};
use egui::{Align2, Color32, CornerRadius, Rect, Sense, Stroke, Ui, pos2, vec2};
use lk_lang::tr;
use lk_model::{ScreenDay, Wellbeing};

const DAY: Color32 = rgb(0x16a3bb);
const NIGHT: Color32 = rgb(0x5a5fd6);
const LIMITS: [i32; 7] = [0, 40, 60, 90, 120, 180, 240];

fn first_day() -> u32 {
    match lk_lang::code() {
        "id" | "en" | "fil" | "pt-BR" | "pt-PT" | "he" | "ur" | "hi" | "bn" | "th" | "ko" | "ja" | "zh-Hant" => 6,
        "ar" | "fa" => 5,
        _ => 0,
    }
}

fn place(d: NaiveDate) -> u32 {
    (d.weekday().num_days_from_monday() + 7 - first_day()) % 7
}

fn ms(d: NaiveDate, min: i32) -> i64 {
    let t = d.and_time(NaiveTime::from_num_seconds_from_midnight_opt(min as u32 * 60 % 86_400, 0).unwrap_or_default());
    Local.from_local_datetime(&t).earliest().map_or(0, |t| t.timestamp_millis())
}

#[derive(Default)]
pub(super) struct ScreenTime {
    info: Option<Wellbeing>,
    saved: Option<Wellbeing>,
    days: Vec<ScreenDay>,
    error: String,
    sleep_busy: bool,
    week: usize,
    limit_pick: Pick,
    from_pick: Pick,
    to_pick: Pick,
    week_pick: Pick,
}

fn bars(days: &[ScreenDay], today: usize, week: usize) -> [Option<ScreenDay>; 7] {
    let first = days.len() as i64 - 1 - today as i64 - 7 * week as i64;
    std::array::from_fn(|i| usize::try_from(first + i as i64).ok().and_then(|n| days.get(n)).copied())
}

fn step(bars: &[Option<ScreenDay>; 7]) -> i32 {
    let top = bars.iter().flatten().map(|b| (b.day + b.night) as f32 / 3600.0).fold(0.0, f32::max);
    [1, 2, 3, 4, 6].into_iter().find(|s| *s as f32 * 4.0 >= top).unwrap_or(6)
}

fn hm(secs: i32) -> String {
    minutes((secs as f32 / 60.0).round() as i64)
}

fn clock(min: i32) -> String {
    NaiveDate::from_ymd_opt(2000, 1, 1).map(|d| lk_lang::time(ms(d, min))).unwrap_or_default()
}

fn date_of(today: NaiveDate, week: usize, day: usize) -> NaiveDate {
    let first = today - Days::new(place(today).into());
    first - Days::new(7 * week as u64) + Days::new(day as u64)
}

fn week_label(today: NaiveDate, week: usize) -> String {
    if week == 0 {
        return tr!("Esta semana").into();
    }
    {
        let [a, b] = [0, 6].map(|day| lk_lang::day_month(ms(date_of(today, week, day), 720), false));
        format!("{a} – {b}")
    }
}

impl ScreenTime {
    pub fn new(cx: &AppCtx) -> Self {
        cx.clients.api.fetch_screen_time();
        cx.clients.api.fetch_wellbeing();
        Self::default()
    }

    pub fn retry(&mut self, cx: &AppCtx) {
        if self.info.is_none() {
            cx.clients.api.fetch_wellbeing();
        }
        if !self.error.is_empty() {
            cx.clients.api.fetch_screen_time();
        }
    }

    pub fn event(&mut self, e: &lk_api::Event, cx: &mut AppCtx) {
        match e {
            lk_api::Event::ScreenTimeReceived { days, error } => (self.days, self.error) = (days.clone(), error.clone()),
            lk_api::Event::WellbeingReceived(info) => (self.info, self.saved, self.sleep_busy) = (Some(*info), Some(*info), false),
            lk_api::Event::WellbeingSaved { ok: true, .. } => {
                (self.saved, self.sleep_busy) = (self.info, false);
                cx.toast(tr!("Ajuste guardado"), "check");
            }
            lk_api::Event::WellbeingSaved { error, .. } => {
                cx.toast(tr!("No se pudo guardar: %1", error), "alert");
                (self.info, self.sleep_busy) = (self.saved, false);
                cx.clients.api.fetch_wellbeing();
            }
            _ => {}
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &AppCtx) {
        let note = tr!("Lo que pasas en TikTok, contando el teléfono y la web. Estos ajustes son de tu cuenta: valen en todos lados.");
        title(ui, tr!("Tiempo en pantalla"), note);
        self.settings(ui, cx);
        self.usage(ui);
    }

    fn settings(&mut self, ui: &mut Ui, cx: &AppCtx) {
        let on = self.info.is_some();
        let info = self.info.unwrap_or_default();
        let hour = (text::width(ui.painter(), &clock(23 * 60 + 30), text::font(13.0, Regular)) + 50.0).max(96.0);
        let lines = [
            (tr!("Límite diario"), tr!("TikTok te avisa en el teléfono cuando llegas a ese tiempo."), 150.0),
            (tr!("Horario de sueño"), tr!("Un recordatorio cuando llega tu hora de dormir."), 44.0),
            (tr!("De qué hora a qué hora"), "", 2.0 * hour + 8.0),
            (tr!("Resumen semanal"), tr!("Te llega a la bandeja de entrada de TikTok."), 44.0),
        ];
        let width = ui.available_width();
        let mut rows = Vec::new();
        for (i, (name, sub, slot)) in lines.into_iter().enumerate() {
            if i == 2 && !info.sleep_on {
                continue;
            }
            let label = Label::new(ui.painter(), name, sub, width - 56.0 - slot).gap(3.0);
            rows.push((i, (label.height() + 24.0).max(58.0), label, slot));
        }
        let area = card(ui, rows.iter().map(|r| r.1).sum::<f32>() + 8.0);
        let mut change = None;
        at(ui, area, |ui| {
            ui.set_opacity(if on { 1.0 } else { 0.5 });
            let mut y = area.top() + 4.0;
            for (i, height, label, slot) in rows {
                let row = Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), height));
                y = row.bottom();
                let c = row.center().y;
                label.paint(ui.painter(), row.left() + 20.0, c);
                let left = row.right() - 20.0 - slot;
                let picker = |x: f32, w: f32| Rect::from_min_size(pos2(x, c - 18.0), vec2(w, 36.0));
                let toggle = Rect::from_min_size(pos2(left, c - 13.0), vec2(44.0, 26.0));
                match i {
                    0 => {
                        let mut values = LIMITS.to_vec();
                        if on && !values.contains(&info.limit) {
                            values.push(info.limit);
                        }
                        let labels: Vec<String> =
                            values.iter().map(|m| if *m == 0 { tr!("Sin límite").into() } else { hm(m * 60) }).collect();
                        let now = values.iter().position(|v| *v == info.limit).unwrap_or(0);
                        if let Some(n) = self.limit_pick.show(ui, picker(left, 150.0), "límite", &labels, now, on) {
                            change = Some(Wellbeing { limit: values[n], ..info });
                            cx.clients.api.set_daily_limit(values[n]);
                        }
                    }
                    1 => {
                        let b = Toggle::new(info.sleep_on).busy(self.sleep_busy);
                        if at(ui, toggle, |ui| ui.push_id("sueño", |ui| ui.add(b)).inner).clicked() && on {
                            change = Some(Wellbeing { sleep_on: !info.sleep_on, ..info });
                        }
                    }
                    2 => {
                        let hours: Vec<String> = (0..48).map(|i| clock(i * 30)).collect();
                        let near = |min: i32| (min as f32 / 30.0).round() as usize % 48;
                        if let Some(n) = self.from_pick.show(ui, picker(left, hour), "desde", &hours, near(info.sleep_start), on) {
                            change = Some(Wellbeing { sleep_start: n as i32 * 30, ..info });
                        }
                        if let Some(n) = self.to_pick.show(ui, picker(left + hour + 8.0, hour), "hasta", &hours, near(info.sleep_end), on) {
                            change = Some(Wellbeing { sleep_end: n as i32 * 30, ..info });
                        }
                    }
                    _ => {
                        if at(ui, toggle, |ui| ui.push_id("resumen", |ui| ui.add(Toggle::new(info.weekly))).inner).clicked() && on {
                            change = Some(Wellbeing { weekly: !info.weekly, ..info });
                            cx.clients.api.set_weekly_report(!info.weekly);
                        }
                    }
                }
            }
        });
        if let Some(new) = change {
            if (new.sleep_on, new.sleep_start, new.sleep_end) != (info.sleep_on, info.sleep_start, info.sleep_end) {
                self.sleep_busy = true;
                cx.clients.api.set_sleep_hours(new.sleep_on, new.sleep_start, new.sleep_end);
            }
            self.info = Some(new);
        }
    }

    fn usage(&mut self, ui: &mut Ui) {
        let t = theme();
        let date = Local::now().date_naive();
        let today = place(date) as usize;
        let failed = !self.error.is_empty();
        let said = wrap(ui.painter(), &tr!("No se pudo cargar: %1", self.error), 13.0, Regular, t.text_mute, ui.available_width() - 40.0);
        let area = card(ui, 8.0 + 60.0 + if failed { said.size().y + 16.0 } else { 250.0 + 4.0 + 15.6 + 3.0 + 22.1 + 18.0 });
        let head = Rect::from_min_size(area.min + vec2(0.0, 4.0), vec2(area.width(), 60.0));
        text::elide(
            ui.painter(),
            pos2(head.left() + 20.0, head.center().y),
            Align2::LEFT_CENTER,
            tr!("Uso por día"),
            text::font(16.0, Bold),
            t.text,
            head.width() - 232.0,
        );
        let weeks = self.days.len().div_ceil(7).clamp(1, 4);
        let labels: Vec<String> = (0..weeks).map(|w| week_label(date, w)).collect();
        let r = Rect::from_center_size(pos2(head.right() - 110.0, head.center().y), vec2(180.0, 36.0));
        if let Some(w) = self.week_pick.show(ui, r, "semana", &labels, self.week, true) {
            self.week = w;
        }
        if failed {
            text::put(ui.painter(), pos2(head.left() + 20.0, head.bottom()), Align2::LEFT_TOP, said);
            return;
        }

        let bars = bars(&self.days, today, self.week);
        let step = step(&bars);
        let plot = Rect::from_min_size(pos2(area.left(), head.bottom()), vec2(area.width(), 250.0));
        let (x0, y0, h, w) = (plot.left() + 56.0, plot.top() + 12.0, 190.0, plot.width() - 80.0);
        let small = || text::font(11.0, Regular);
        for i in 0..5 {
            let y = y0 + h - i as f32 * h / 4.0;
            ui.painter().hline(x0..=(x0 + w), y + 0.5, Stroke::new(1.0, if i == 0 { t.border } else { t.border_soft }));
            text::draw(ui.painter(), pos2(x0 - 10.0, y - 8.0), Align2::RIGHT_TOP, &tr!("%1 h", i * step), small(), t.text_mute);
        }
        let per_sec = h / (step * 4 * 3600) as f32;
        let mut over = None;
        for (i, bar) in bars.iter().enumerate() {
            let r = Rect::from_min_size(pos2(x0 + i as f32 * w / 7.0, y0), vec2(w / 7.0, h + 40.0));
            if ui.interact(r, ui.unique_id().with(("día", i)), Sense::hover()).hovered() {
                over = Some(i);
                ui.painter().rect_filled(Rect::from_min_max(r.min + vec2(2.0, 2.0), r.max - vec2(2.0, 0.0)), 8.0, t.tint);
            }
            let b = bar.unwrap_or_default();
            let (day, night) = (b.day as f32 * per_sec, b.night as f32 * per_sec);
            let column = |top: f32, height: f32| Rect::from_min_size(pos2(r.center().x - 13.0, top), vec2(26.0, height));
            let tip = |k: f32| CornerRadius { nw: k as u8, ne: k as u8, sw: 0, se: 0 };
            if day >= 1.0 {
                ui.painter().rect_filled(column(y0 + h - day, day), tip(if night < 1.0 { 4.0 } else { 0.0 }), DAY);
            }
            if night >= 1.0 {
                let height = (night - if day >= 1.0 { 2.0 } else { 0.0 }).max(1.0);
                ui.painter().rect_filled(column(y0 + h - day - night, height), tip(height.min(4.0)), NIGHT);
            }
            let color = if self.week == 0 && i == today { t.text } else { t.text_mute };
            let when = date_of(date, self.week, i);
            let (name, number) = (capital(&lk_lang::date(ms(when, 720), "ddd")), when.day().to_string());
            text::draw(ui.painter(), pos2(r.center().x, y0 + h + 8.0), Align2::CENTER_TOP, &name, small(), color);
            text::draw(ui.painter(), pos2(r.center().x, y0 + h + 22.3), Align2::CENTER_TOP, &number, small(), color);
        }

        let total = |f: fn(&ScreenDay) -> i32| bars.iter().flatten().map(f).sum::<i32>();
        let (day, night) = (total(|b| b.day), total(|b| b.night));
        let (mut x, y) = (area.left() + 20.0, plot.bottom() + 4.0);
        for (color, name, secs) in
            [(Some(DAY), tr!("Durante el día"), day), (Some(NIGHT), tr!("Durante la noche"), night), (None, tr!("Total"), day + night)]
        {
            let mut lead = 0.0;
            if let Some(c) = color {
                ui.painter().rect_filled(Rect::from_min_size(pos2(x, y + 2.8), vec2(10.0, 10.0)), 2.0, c);
                lead = 17.0;
            }
            let a = text::draw(ui.painter(), pos2(x + lead, y), Align2::LEFT_TOP, name, text::font(12.0, Regular), t.text_dim);
            let b = text::draw(ui.painter(), pos2(x, y + 18.6), Align2::LEFT_TOP, &hm(secs), text::font(17.0, Bold), t.text);
            x = a.right().max(b.right()) + 34.0;
        }

        if let Some((i, b)) = over.and_then(|i| Some((i, bars[i]?))) {
            tip(ui, plot, x0, w, i, b);
        }
    }
}

fn tip(ui: &Ui, plot: Rect, x0: f32, w: f32, i: usize, b: ScreenDay) {
    let t = theme();
    let p = ui.painter();
    let lines = [
        (DAY, tr!("Día %1⟦tiempo de uso durante el día⟧", hm(b.day))),
        (NIGHT, tr!("Noche %1⟦tiempo de uso durante la noche⟧", hm(b.night))),
    ]
    .map(|(c, s)| (c, text::galley(p, &s, text::font(12.0, Regular), t.text_dim, f32::INFINITY, 1)));
    let total = text::galley(p, &hm(b.day + b.night), text::font(14.0, Bold), t.text, f32::INFINITY, 1);
    let wide = lines.iter().map(|l| l.1.size().x + 16.0).fold(total.size().x, f32::max) + 24.0;
    let height = total.size().y + 2.0 * (5.0 + 15.6) + 18.0;
    let x = x0 + (i as f32 + 0.5) * w / 7.0 + if i < 4 { 22.0 } else { -wide - 22.0 };
    let r = Rect::from_min_size(pos2(x.min(plot.right() - wide - 12.0).max(x0), plot.top() + 16.0), vec2(wide, height));
    crate::paint::rect(p, r, 10.0, t.surface_hover, Stroke::new(1.0, t.border));
    let mut y = text::put(p, r.min + vec2(12.0, 9.0), Align2::LEFT_TOP, total).bottom() + 5.0;
    for (c, g) in lines {
        p.rect_filled(Rect::from_min_size(pos2(r.left() + 12.0, y + 3.3), vec2(9.0, 9.0)), 2.0, c);
        text::put(p, pos2(r.left() + 28.0, y), Align2::LEFT_TOP, g);
        y += 20.6;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn si_no_se_guarda_vuelve_a_lo_de_antes() {
        let mut cx = AppCtx::offline(&egui::Context::default());
        let mut s = ScreenTime::new(&cx);
        s.event(&lk_api::Event::WellbeingReceived(Wellbeing { limit: 60, ..Default::default() }), &mut cx);
        s.info = Some(Wellbeing { limit: 60, sleep_on: true, ..Default::default() });
        s.sleep_busy = true;
        s.event(&lk_api::Event::WellbeingSaved { what: "sleep".into(), ok: false, error: "sin red".into() }, &mut cx);
        assert_eq!((s.info.map(|i| (i.limit, i.sleep_on)), s.sleep_busy), (Some((60, false)), false));
    }

    #[test]
    fn semanas_y_eje() {
        let days: Vec<ScreenDay> = (0..27).map(|i| ScreenDay { day: i * 600, night: 60 }).collect();
        let this = bars(&days, 5, 0);
        assert_eq!((this[0].unwrap().day, this[5].unwrap().day, this[6]), (21 * 600, 26 * 600, None));
        assert_eq!(bars(&days, 5, 3)[0].unwrap().day, 0);
        assert_eq!(bars(&days, 5, 4), [None; 7]);
        assert_eq!(step(&this), 2);
        assert_eq!(step(&[None; 7]), 1);
        assert_eq!([0, 59, 2700, 3600, 11_520].map(hm), ["0 min", "1 min", "45 min", "1 h", "3 h 12 min"]);
        assert_eq!((clock(0), clock(1350)), ("0:00".into(), "22:30".into()));
        let d = NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
        assert_eq!((week_label(d, 0), week_label(d, 1)), ("Esta semana".into(), "14 dic – 20 dic".into()));
        for (code, at) in [("de", 5), ("en", 6), ("ar", 0)] {
            lk_lang::only_here(Some(code));
            assert_eq!((place(d), date_of(d, 0, at as usize)), (at, d), "{code}");
        }
        lk_lang::only_here(None);
    }
}
