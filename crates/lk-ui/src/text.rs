use crate::icons;
use crate::theme::theme;
use egui::epaint::text::{
    FallbackRequest, FontInsert, FontPriority, FontProvider, GlyphBitmap, GlyphRasterizer, InsertFontFamily, RasterizedGlyph, TextWrapping,
};
use egui::text::{CCursor, LayoutJob, TextFormat};
use egui::{
    Align, Align2, Color32, ColorImage, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Galley, Id, Painter, Pos2, Rect,
    Response, Sense, Stroke, Ui, Vec2, pos2, vec2,
};
use std::sync::{Arc, LazyLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Weight {
    #[default]
    Regular,
    Medium,
    SemiBold,
    Bold,
}
pub use Weight::{Bold, Medium, Regular, SemiBold};

static NAMES: LazyLock<[Arc<str>; 3]> = LazyLock::new(|| ["lk-medium".into(), "lk-semibold".into(), "lk-bold".into()]);

pub fn font(size: f32, weight: Weight) -> FontId {
    let family = match weight {
        Regular => FontFamily::Proportional,
        Medium => FontFamily::Name(NAMES[0].clone()),
        SemiBold => FontFamily::Name(NAMES[1].clone()),
        Bold => FontFamily::Name(NAMES[2].clone()),
    };
    FontId::new(size, family)
}

struct Mapped(memmap2::Mmap);
impl AsRef<[u8]> for Mapped {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

fn system_file(name: &str) -> Option<Arc<Mapped>> {
    #[cfg(windows)]
    let path = std::path::Path::new(&std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into())).join("Fonts").join(name);
    #[cfg(not(windows))]
    let path = ["truetype/dejavu", "truetype/liberation", "truetype/liberation2", "TTF", "dejavu", "liberation"]
        .iter()
        .map(|dir| std::path::Path::new("/usr/share/fonts").join(dir).join(name))
        .find(|p| p.exists())?;
    let file = std::fs::File::open(path).ok()?;
    Some(Arc::new(Mapped(unsafe { memmap2::Mmap::map(&file) }.ok()?)))
}

static EMOJI: LazyLock<Option<Arc<Mapped>>> = LazyLock::new(|| system_file("seguiemj.ttf"));

fn on_baseline(data: FontData) -> FontData {
    use skrifa::MetadataProvider;
    const ASCENT: f32 = 1.0;
    const HEIGHT: f32 = 1.3;
    let Ok(font) = skrifa::FontRef::from_index(data.bytes(), data.index) else { return data };
    let m = font.metrics(skrifa::instance::Size::new(1.0), skrifa::instance::LocationRef::default());
    let height = m.ascent - m.descent + m.leading;
    let y_offset_factor = ASCENT - (m.ascent + 0.5 * (HEIGHT - height));
    data.tweak(egui::FontTweak { y_offset_factor, ..Default::default() })
}

type Face = (&'static str, u32);

fn faces(c: char) -> &'static [[Face; 2]] {
    const HANS: [Face; 2] = [("msyh.ttc", 1), ("msyhbd.ttc", 1)];
    const HANT: [Face; 2] = [("msjh.ttc", 1), ("msjhbd.ttc", 1)];
    const JAPAN: [Face; 2] = [("YuGothM.ttc", 1), ("YuGothB.ttc", 1)];
    const KOREA: [Face; 2] = [("malgun.ttf", 0), ("malgunbd.ttf", 0)];
    match c as u32 {
        0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFE => &[[("segoeui.ttf", 0), ("segoeuib.ttf", 0)]],
        0x900..=0xD7F => &[[("Nirmala.ttc", 0), ("Nirmala.ttc", 1)], [("Nirmala.ttf", 0), ("NirmalaB.ttf", 0)]],
        0xE00..=0xEFF => &[[("LeelawUI.ttf", 0), ("LeelaUIb.ttf", 0)]],
        0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xAC00..=0xD7FF => &[KOREA],
        0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => &[JAPAN],
        0x2E80..=0x303F
        | 0x3100..=0x312F
        | 0x31C0..=0x31EF
        | 0x3200..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFF65 => match lk_lang::code() {
            "ja" => &[JAPAN, HANS, HANT],
            "ko" => &[KOREA, HANS, HANT],
            "zh-Hant" => &[HANT, HANS, JAPAN],
            _ => &[HANS, HANT, JAPAN],
        },
        _ => &[],
    }
}

struct System(egui_system_font_provider::SystemFontProvider);
impl FontProvider for System {
    fn font_for(&self, request: &FallbackRequest<'_>) -> Option<FontInsert> {
        use skrifa::MetadataProvider;
        let bold = matches!(request.family, FontFamily::Name(n) if *n == NAMES[1] || *n == NAMES[2]);
        let c = request.cluster.chars().next()?;
        let known = faces(c).iter().find_map(|pair| {
            let (name, index) = pair[usize::from(bold)];
            let file = system_file(name)?;
            let has = skrifa::FontRef::from_index(file.as_ref().as_ref(), index).ok()?.charmap().map(c).is_some();
            has.then(|| FontInsert {
                name: format!("windows:{name}:{index}"),
                data: FontData::from_blob(file, index),
                families: vec![InsertFontFamily { family: request.family.clone(), priority: FontPriority::Lowest }],
            })
        });
        let mut found = known.or_else(|| self.0.font_for(request))?;
        found.data = on_baseline(found.data);
        Some(found)
    }
}

pub(crate) fn print(texts: &[String]) -> Vec<lk_spot::Style> {
    use lk_spot::Face;
    use skrifa::MetadataProvider;
    struct Found(FontData);
    impl AsRef<[u8]> for Found {
        fn as_ref(&self) -> &[u8] {
            self.0.bytes()
        }
    }
    let has = |f: &Face, c: char| skrifa::FontRef::from_index((*f.data).as_ref(), f.index).is_ok_and(|f| f.charmap().map(c).is_some());
    let ours: &'static [u8] = include_bytes!("../../../assets/fonts/TikTokSans16pt-SemiBold.ttf");
    let mut plain = vec![Face { data: Arc::new(ours), index: 0 }];
    let mut missing: Vec<char> = texts.iter().flat_map(|t| t.chars()).filter(|c| c.is_alphanumeric() && !has(&plain[0], *c)).collect();
    missing.sort_unstable();
    missing.dedup();
    let known = [
        ("segoeuib.ttf", 0),
        ("YuGothB.ttc", 1),
        ("malgunbd.ttf", 0),
        ("msjhbd.ttc", 1),
        ("msyhbd.ttc", 1),
        ("LeelaUIb.ttf", 0),
        ("Nirmala.ttc", 1),
        ("NirmalaB.ttf", 0),
    ];
    let mut provider = None;
    let mut add = |face: Face, missing: &mut Vec<char>| {
        let before = missing.len();
        missing.retain(|c| !has(&face, *c));
        if missing.len() < before {
            plain.push(face);
        }
    };
    for (name, index) in known {
        if let Some(data) = system_file(name).filter(|_| !missing.is_empty()) {
            add(Face { data, index }, &mut missing);
        }
    }
    while let Some(c) = missing.first().copied() {
        let provider = provider.get_or_insert_with(egui_system_font_provider::SystemFontProvider::new);
        let family = FontFamily::Name(NAMES[1].clone());
        if let Some(f) = provider.font_for(&FallbackRequest { cluster: &c.to_string(), family: &family }) {
            add(Face { index: f.data.index, data: Arc::new(Found(f.data)) }, &mut missing);
        }
        missing.retain(|m| *m != c);
    }
    let mut out = vec![plain.clone()];
    for names in [
        &["consolab.ttf", "tahomabd.ttf", "DejaVuSansMono-Bold.ttf", "LiberationMono-Bold.ttf"][..],
        &["georgiab.ttf", "timesbd.ttf", "yumindb.ttf", "DejaVuSerif-Bold.ttf", "LiberationSerif-Bold.ttf"][..],
    ] {
        let own: Vec<Face> = names.iter().filter_map(|n| Some(Face { data: system_file(n)?, index: 0 })).collect();
        if !own.is_empty() {
            out.push(own.into_iter().chain(plain.iter().cloned()).collect());
        }
    }
    out
}

pub(crate) fn reload(ctx: &egui::Context) {
    ctx.set_fonts(definitions());
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(definitions());
    ctx.add_font_provider(Arc::new(System(egui_system_font_provider::SystemFontProvider::new())));
    ctx.add_glyph_rasterizer(icons::rasterizer());
    ctx.add_glyph_rasterizer(keycaps());
}

fn definitions() -> FontDefinitions {
    let mut f = FontDefinitions::empty();
    let mut add = |name: &str, data: FontData| {
        f.font_data.insert(name.into(), Arc::new(data));
    };
    add("tts-regular", FontData::from_static(include_bytes!("../../../assets/fonts/TikTokSans16pt-Regular.ttf")));
    add("tts-medium", FontData::from_static(include_bytes!("../../../assets/fonts/TikTokSans16pt-Medium.ttf")));
    add("tts-semibold", FontData::from_static(include_bytes!("../../../assets/fonts/TikTokSans16pt-SemiBold.ttf")));
    add("tts-bold", FontData::from_static(include_bytes!("../../../assets/fonts/TikTokSans16pt-Bold.ttf")));
    let mut reserve = Vec::new();
    if let Some(file) = EMOJI.clone() {
        add("emoji", on_baseline(FontData::from_blob(file, 0)));
        reserve.push("emoji".to_owned());
    }
    if let Some(file) = system_file("seguisym.ttf") {
        add("simbolos", on_baseline(FontData::from_blob(file, 0)));
        reserve.push("simbolos".to_owned());
    }
    let chain = |first: &str| [vec![first.to_owned()], reserve.clone()].concat();
    f.families.insert(FontFamily::Proportional, chain("tts-regular"));
    f.families.insert(FontFamily::Monospace, chain("tts-regular"));
    for (name, file) in NAMES.iter().zip(["tts-medium", "tts-semibold", "tts-bold"]) {
        f.families.insert(FontFamily::Name(name.clone()), chain(file));
    }
    f
}

fn keycaps() -> GlyphRasterizer {
    GlyphRasterizer::new("lk-teclas", |r| {
        if r.cluster.len() < 4 || !r.cluster.contains('\u{FE0F}') {
            return None;
        }
        let first = r.cluster.chars().next()?;
        if !(first.is_ascii() || matches!(first, '©' | '®' | '™' | '↔'..='↙')) {
            return None;
        }
        emoji_glyph(r.cluster, r.font_size_px)
    })
    .with_priority(FontPriority::Highest)
}

fn emoji_glyph(cluster: &str, px: f32) -> Option<RasterizedGlyph> {
    let file = EMOJI.clone()?;
    let font_ref = harfrust::FontRef::from_index(file.as_ref().as_ref(), 0).ok()?;
    let data = harfrust::ShaperData::new(&font_ref);
    let mut buffer = harfrust::UnicodeBuffer::new();
    buffer.push_str(cluster);
    buffer.guess_segment_properties();
    let shaped = data.shaper(&font_ref).build().shape(buffer, harfrust::ShapeOptions::new());
    let id = shaped.glyph_infos().first()?.glyph_id;
    let advance = (shaped.glyph_positions().first()?.x_advance as f32 * px / 2048.0).round();

    let side = (px * 2.0).ceil() as u16;
    let base = px * 1.4;
    let mut g = vello_cpu::RenderContext::new(side, side);
    let mut res = vello_cpu::Resources::new();
    let blob = vello_cpu::peniko::Blob::new(file as Arc<dyn AsRef<[u8]> + Send + Sync>);
    g.glyph_run(&mut res, &vello_cpu::peniko::FontData::new(blob, 0))
        .font_size(px)
        .hint(false)
        .fill_glyphs(std::iter::once(vello_cpu::Glyph { id, x: 0.0, y: base }));
    let mut out = vello_cpu::Pixmap::new(side, side);
    g.render(&mut out, &mut res);
    let pixels =
        out.data_as_u8_slice().as_chunks::<4>().0.iter().map(|p| Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3])).collect();
    let image = ColorImage::new([side as usize; 2], pixels);
    Some(RasterizedGlyph { bitmap: GlyphBitmap { image, offset_px: vec2(0.0, -base), is_color: true }, advance_px: advance })
}

fn is_rtl(c: char) -> bool {
    matches!(c as u32, 0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFE | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
}

fn is_strong_ltr(c: char) -> bool {
    c.is_alphabetic() && !is_rtl(c)
}

pub fn sided(galley: Arc<Galley>) -> Arc<Galley> {
    let right = !crate::mirror::on()
        && galley.rows.len() > 1
        && galley.job.halign == Align::Min
        && (lk_lang::rtl() || is_rtl_text(&galley.job.text));
    if right { crate::mirror::flip_rows(galley) } else { galley }
}

pub fn natural(galley: Arc<Galley>) -> Arc<Galley> {
    let right = !crate::mirror::on() && galley.rows.len() > 1 && galley.job.halign == Align::Min && is_rtl_text(&galley.job.text);
    if right { crate::mirror::flip_rows(galley) } else { galley }
}

pub fn is_rtl_text(s: &str) -> bool {
    s.chars().find(|c| is_rtl(*c) || is_strong_ltr(*c)).is_some_and(is_rtl)
}

pub fn typing_align(s: &str) -> Align {
    if if s.is_empty() { lk_lang::rtl() } else { is_rtl_text(s) } { Align::Max } else { Align::Min }
}

pub fn galley(p: &Painter, text: &str, font: FontId, color: Color32, width: f32, lines: usize) -> Arc<Galley> {
    let text = if lines == 1 && text.contains('\n') { text.replace('\n', " ") } else { text.to_owned() };
    let mut job = LayoutJob::single_section(text, format(font, color));
    job.wrap = wrapping(width, lines);
    sided(p.layout_job(job))
}

#[allow(clippy::too_many_arguments)]
pub fn paragraph(p: &Painter, pos: Pos2, text: &str, font: FontId, color: Color32, width: f32, lines: usize) -> Rect {
    let end = text.char_indices().nth(400_usize.saturating_mul(lines)).map_or(text.len(), |(i, _)| i);
    let draw = || put(p, pos, Align2::LEFT_TOP, galley(p, &text[..end], font.clone(), color, width, lines));
    if !crate::mirror::on() || is_rtl_text(text) {
        return draw();
    }
    let height = galley(p, &text[..end], font.clone(), color, width, lines).size().y;
    crate::mirror::island_on(p, Rect::from_min_size(pos, vec2(width, height)), draw)
}

fn format(font: FontId, color: Color32) -> TextFormat {
    TextFormat { valign: Align::TOP, ..TextFormat::simple(font, color) }
}

fn wrapping(width: f32, lines: usize) -> TextWrapping {
    TextWrapping { max_width: width.max(0.0), max_rows: lines, break_anywhere: lines == 1, overflow_character: Some('…') }
}

pub fn draw(p: &Painter, pos: Pos2, align: Align2, text: &str, font: FontId, color: Color32) -> Rect {
    elide(p, pos, align, text, font, color, f32::INFINITY)
}

pub fn elide(p: &Painter, pos: Pos2, align: Align2, text: &str, font: FontId, color: Color32, width: f32) -> Rect {
    let g = galley(p, text, font, color, width, 1);
    put(p, pos, align, g)
}

pub fn put(p: &Painter, pos: Pos2, align: Align2, g: Arc<Galley>) -> Rect {
    let rect = align.anchor_size(pos, g.size());
    p.galley(rect.min - vec2(0.0, 0.01), g, theme().text);
    rect
}

pub fn width(p: &Painter, text: &str, font: FontId) -> f32 {
    galley(p, text, font, Color32::WHITE, f32::INFINITY, 1).size().x
}

#[derive(Clone, Default)]
struct Span {
    text: String,
    color: Option<Color32>,
    weight: Option<Weight>,
    link: Option<String>,
    underline: bool,
}

#[derive(Clone)]
#[must_use]
pub struct Text {
    spans: Vec<Span>,
    size: f32,
    weight: Weight,
    color: Option<Color32>,
    lines: usize,
    line_height: f32,
    width: Option<f32>,
    align: Align,
    natural: bool,
    selectable: bool,
    sense: Sense,
}

pub struct TextOut {
    pub response: Response,
    pub link: Option<String>,
    pub elided: bool,
    pub galley: Arc<Galley>,
}

impl Text {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            spans: vec![Span { text: text.into(), ..Default::default() }],
            size: 14.0,
            weight: Regular,
            color: None,
            lines: usize::MAX,
            line_height: 1.0,
            width: None,
            align: Align::Min,
            natural: false,
            selectable: false,
            sense: Sense::hover(),
        }
    }

    pub fn size(mut self, px: f32) -> Self {
        self.size = px;
        self
    }

    pub fn weight(mut self, w: Weight) -> Self {
        self.weight = w;
        self
    }

    pub fn color(mut self, c: Color32) -> Self {
        self.color = Some(c);
        self
    }

    pub fn lines(mut self, n: usize) -> Self {
        self.lines = n.max(1);
        self
    }

    pub fn line_height(mut self, k: f32) -> Self {
        self.line_height = k;
        self
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    pub fn align(mut self, a: Align) -> Self {
        self.align = a;
        self
    }

    pub fn natural(mut self) -> Self {
        self.natural = true;
        self
    }

    fn sided(&self, g: Arc<Galley>) -> Arc<Galley> {
        if self.natural { natural(g) } else { sided(g) }
    }

    pub fn selectable(mut self) -> Self {
        self.selectable = true;
        self
    }

    pub fn sense(mut self, s: Sense) -> Self {
        self.sense = s;
        self
    }

    pub fn push(mut self, text: impl Into<String>) -> Self {
        self.spans.push(Span { text: text.into(), ..Default::default() });
        self
    }

    pub fn push_styled(mut self, text: impl Into<String>, color: Color32, weight: Weight) -> Self {
        self.spans.push(Span { text: text.into(), color: Some(color), weight: Some(weight), ..Default::default() });
        self
    }

    pub fn link(mut self, text: impl Into<String>, key: impl Into<String>) -> Self {
        self.spans.push(Span { text: text.into(), link: Some(key.into()), ..Default::default() });
        self
    }

    pub fn link_styled(mut self, text: impl Into<String>, key: impl Into<String>, color: Color32, weight: Weight) -> Self {
        self.spans.push(Span { text: text.into(), color: Some(color), weight: Some(weight), link: Some(key.into()), ..Default::default() });
        self
    }

    pub fn link_underlined(mut self, text: impl Into<String>, key: impl Into<String>, color: Color32) -> Self {
        self.spans.push(Span { text: text.into(), color: Some(color), link: Some(key.into()), underline: true, ..Default::default() });
        self
    }

    fn job(&self, width: f32, hot: Option<usize>) -> LayoutJob {
        let t = theme();
        let mut job = LayoutJob { wrap: wrapping(width, self.lines), halign: self.align, ..Default::default() };
        let line_height = (self.line_height != 1.0).then(|| (self.size * 1.3 * self.line_height).round());
        for (i, s) in self.spans.iter().enumerate() {
            let color = match (&s.link, s.color) {
                (Some(_), None) => {
                    if hot == Some(i) {
                        t.link_hover
                    } else {
                        t.link
                    }
                }
                (_, c) => c.or(self.color).unwrap_or(t.text),
            };
            let mut f = format(font(self.size, s.weight.unwrap_or(self.weight)), color);
            f.line_height = line_height;
            if s.underline {
                f.underline = Stroke::new(1.0, color);
            }
            job.append(&s.text, 0.0, f);
        }
        job
    }

    pub fn layout(&self, p: &Painter, width: f32) -> Arc<Galley> {
        self.sided(p.layout_job(self.job(width, None)))
    }

    pub fn show(self, ui: &mut Ui) -> TextOut {
        let width = self.width.unwrap_or_else(|| ui.available_width());
        let g = self.layout(ui.painter(), width);
        let w = if self.align == Align::Min { g.size().x } else { width };
        let (rect, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
        let id = ui.next_auto_id();
        ui.skip_ahead_auto_ids(1);
        self.show_at(ui, id, rect, g)
    }

    pub fn show_in(self, ui: &mut Ui, id: Id, pos: Pos2, width: f32) -> TextOut {
        let g = self.layout(ui.painter(), width);
        let w = if self.align == Align::Min { g.size().x } else { width };
        self.show_at(ui, id, Rect::from_min_size(pos, vec2(w, g.size().y)), g)
    }

    fn show_at(self, ui: &mut Ui, id: Id, rect: Rect, g: Arc<Galley>) -> TextOut {
        let links = self.spans.iter().any(|s| s.link.is_some());
        if links || self.selectable {
            crate::mirror::island(ui, rect, |ui| {
                let g = self.sided(g);
                self.show_here(ui, id, rect, g, links)
            })
        } else {
            self.show_here(ui, id, rect, g, links)
        }
    }

    fn show_here(self, ui: &mut Ui, id: Id, rect: Rect, mut g: Arc<Galley>, links: bool) -> TextOut {
        let mut sense = self.sense;
        if links {
            sense |= Sense::click();
        }
        if self.selectable {
            sense |= Sense::click_and_drag();
        }
        let mut response = ui.interact(rect, id, sense);
        let origin = pos2(self.align.align_size_within_range(0.0, rect.x_range()).min, rect.top());
        let hot = (links && response.hovered()).then(|| ui.pointer_hover_pos()).flatten().and_then(|p| self.link_at(&g, p - origin));
        let mut link = None;
        if let Some(i) = hot {
            response = response.on_hover_cursor(CursorIcon::PointingHand);
            if response.clicked() {
                link = self.spans[i].link.clone();
            }
            g = self.sided(ui.painter().layout_job(self.job(g.job.wrap.max_width, hot)));
        }
        let elided = g.elided;
        if ui.is_rect_visible(rect) {
            if self.selectable {
                if hot.is_none() {
                    response = response.on_hover_cursor(CursorIcon::Text);
                }
                let color = self.color.unwrap_or(theme().text);
                egui::text_selection::LabelSelectionState::label_text_selection(ui, &response, origin, g.clone(), color, Stroke::NONE);
                if response.secondary_clicked() {
                    ui.input_mut(|i| i.events.push(egui::Event::Copy));
                }
            } else {
                ui.painter().galley(origin, g.clone(), theme().text);
            }
        }
        TextOut { response, link, elided, galley: g }
    }

    fn link_at(&self, g: &Galley, at: Vec2) -> Option<usize> {
        let inside = g.rows.iter().any(|r| r.rect().contains(at.to_pos2()));
        if !inside {
            return None;
        }
        let CCursor { index, .. } = g.cursor_from_pos(at);
        let byte = g.job.text.char_indices().nth(index.0).map_or(g.job.text.len(), |(b, _)| b);
        let mut end = 0;
        let i = self.spans.iter().position(|s| {
            end += s.text.len();
            byte < end
        })?;
        self.spans[i].link.is_some().then_some(i)
    }
}

impl egui::Widget for Text {
    fn ui(self, ui: &mut Ui) -> Response {
        self.show(ui).response
    }
}

pub fn split_marks(text: &str, marks: &[(usize, usize, String)]) -> Vec<(String, Option<String>)> {
    let wide: Vec<u16> = text.encode_utf16().collect();
    let cut = |a: usize, b: usize| String::from_utf16_lossy(&wide[a.min(wide.len())..b.min(wide.len())]);
    let mut marks: Vec<_> = marks.iter().filter(|m| m.0 < m.1 && m.0 < wide.len()).collect();
    marks.sort_by_key(|m| m.0);
    let (mut out, mut at) = (Vec::new(), 0);
    for (a, b, key) in marks {
        if *a < at {
            continue;
        }
        if *a > at {
            out.push((cut(at, *a), None));
        }
        out.push((cut(*a, *b), Some(key.clone())));
        at = *b;
    }
    if at < wide.len() {
        out.push((cut(at, wide.len()), None));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_painter<R>(f: impl Fn(&Painter) -> R) -> R {
        let ctx = egui::Context::default();
        install(&ctx);
        let mut r = None;
        for _ in 0..2 {
            ctx.run_ui(Default::default(), |ui| r = Some(f(ui.painter()))).drop_without_applying_deltas();
        }
        r.unwrap()
    }

    #[test]
    #[cfg(windows)]
    fn emoji_a_color_y_en_un_solo_dibujo() {
        for e in ["😀", "👩‍💻", "👍🏽", "❤️", "1️⃣", "™️"] {
            let g = with_painter(|p| galley(p, &format!("a{e}b"), font(20.0, SemiBold), Color32::WHITE, 500.0, 1));
            let glyphs = &g.rows[0].row.glyphs;
            assert_eq!(glyphs.iter().filter(|g| g.is_color).count(), 1, "{e}");
            assert!(!glyphs[0].is_color && !glyphs.last().unwrap().is_color);
        }
    }

    #[test]
    fn corta_con_puntos() {
        let g = with_painter(|p| galley(p, "uno dos tres cuatro cinco seis", font(14.0, Regular), Color32::WHITE, 60.0, 2));
        assert!(g.elided && g.rows.len() == 2);
        assert_eq!(g.rows[1].row.glyphs.last().unwrap().chr, '…');
        assert!(g.size().x <= 60.0);
    }

    #[test]
    fn el_ultimo_renglon_se_corta_en_cualquier_letra() {
        let rows = |g: Arc<Galley>| g.rows.iter().map(|r| r.text()).collect::<Vec<_>>();
        let s = "uno dos tresycuatroycincoyseisysiete";
        let plain = rows(with_painter(|p| galley(p, s, font(14.0, Regular), Color32::WHITE, 70.0, 2)));
        let rich = rows(with_painter(|p| {
            Text::new("uno ").push_styled("dos tresycuatroycincoyseisysiete", Color32::RED, Regular).lines(2).layout(p, 70.0)
        }));
        for r in [plain, rich] {
            assert_eq!(r[0].trim_end(), "uno dos");
            assert!(r[1].starts_with("tresycu") && r[1].ends_with('…'), "{r:?}");
        }
    }

    #[test]
    #[cfg(windows)]
    fn mide_y_parte_como_qt() {
        let all: serde_json::Value = serde_json::from_str(include_str!("../tests/datos/texto_qt.json")).unwrap();
        let (mut count, mut bad) = (0, Vec::new());
        for scale in [1.0, 1.5] {
            let ctx = egui::Context::default();
            install(&ctx);
            ctx.set_pixels_per_point(scale);
            ctx.run_ui(Default::default(), |_| {}).drop_without_applying_deltas();
            ctx.run_ui(Default::default(), |ui| {
                (count, bad) = (0, Vec::new());
                for m in all[if scale == 1.0 { "100" } else { "150" }].as_array().unwrap() {
                    let n = |i: usize| m[i].as_u64().unwrap() as usize;
                    let weight = [Regular, Medium, SemiBold, Bold][n(0)];
                    let text = all["frases"][n(2)].as_str().unwrap();
                    if n(0) >= 2 && text.contains('😀') {
                        continue;
                    }
                    for (i, (width, lines)) in
                        [(f32::INFINITY, usize::MAX), (200.0, usize::MAX), (133.0, usize::MAX), (200.0, 2)].into_iter().enumerate()
                    {
                        let g = galley(ui.painter(), text, font(n(1) as f32, weight), Color32::WHITE, width, lines);
                        let ours: Vec<f32> = g.rows.iter().map(|r| r.size.x).collect();
                        let qt: Vec<f32> = m[3 + i].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
                        count += 1;
                        if ours.iter().any(|w| *w > width && *w < width + 0.07) {
                            continue;
                        }
                        let slack = |row: usize| if g.elided && row + 1 == lines { n(1) as f32 * 1.1 } else { 0.51 };
                        if ours.len() != qt.len() || ours.iter().zip(&qt).enumerate().any(|(i, (a, b))| (a - b).abs() > slack(i)) {
                            bad.push(format!("{scale} {weight:?} {} px, {width}×{lines}: {text:?}\n    {ours:?}\n Qt {qt:?}", n(1)));
                        }
                    }
                }
            })
            .drop_without_applying_deltas();
            assert!(bad.is_empty(), "{} de {count} no son como en Qt\n{}", bad.len(), bad.join("\n"));
        }
    }

    fn seen(text: &str) -> String {
        let g = with_painter(|p| galley(p, text, font(14.0, Regular), Color32::WHITE, 500.0, 1));
        let mut all: Vec<_> = g.rows[0].row.glyphs.iter().filter(|g| g.advance_width > 0.0).collect();
        all.sort_by(|a, b| a.pos.x.total_cmp(&b.pos.x));
        assert!(all.windows(2).all(|w| w[1].pos.x - w[0].max_x() < 1.01), "sin huecos ni encimadas: {text}");
        all.iter().map(|g| g.chr).collect()
    }

    #[test]
    #[cfg(windows)]
    fn orden_de_unicode() {
        assert_eq!(seen("שלום עולם"), "םלוע םולש");
        assert_eq!(seen("שלום abc 123."), ".abc 123 םולש");
        assert_eq!(seen("hola שלום עולם fin"), "hola םלוע םולש fin");
        assert_eq!(seen("\u{200F}TikTok שלום").trim_matches('\u{200F}'), "םולש TikTok");
        assert!(seen("שלום (12)").starts_with(")12("));
        let w = |s: &str| with_painter(|p| width(p, s, font(20.0, Regular)));
        let alone: f32 = "مرحبا".chars().map(|c| w(&c.to_string())).sum();
        assert!(w("مرحبا") < alone - 5.0, "{} {alone}", w("مرحبا"));
    }

    #[test]
    fn el_mouse_encuentra_la_letra() {
        let g = with_painter(|p| galley(p, "שלום abc", font(14.0, Regular), Color32::WHITE, 500.0, 1));
        let at = |x: f32| g.cursor_from_pos(vec2(x, 5.0)).index.0;
        assert_eq!((at(g.size().x), at(0.0)), (0, 5));
        assert!((g.rows[0].row.x_offset(egui::text::CharIndex(0)) - g.size().x).abs() < 1.0);
    }

    #[test]
    #[cfg(windows)]
    fn todas_las_letras_de_los_idiomas() {
        for info in lk_lang::ALL {
            lk_lang::only_here(Some(info.code));
            let words =
                [lk_lang::text(lk_lang::key!("Notificaciones")), lk_lang::text(lk_lang::key!("Configuración")), info.name].join(" ");
            for weight in [Regular, Medium, SemiBold, Bold] {
                let missing = Arc::new(std::sync::Mutex::new(String::new()));
                let ctx = egui::Context::default();
                install(&ctx);
                let g = {
                    let mut g = None;
                    for _ in 0..2 {
                        ctx.run_ui(Default::default(), |ui| {
                            g = Some(galley(ui.painter(), &words, font(16.0, weight), Color32::WHITE, 900.0, 1))
                        })
                        .drop_without_applying_deltas();
                    }
                    g.unwrap()
                };
                for l in &g.rows[0].row.glyphs {
                    if l.advance_width > 0.0 && l.uv_rect.is_nothing() && !l.chr.is_whitespace() {
                        missing.lock().unwrap().push(l.chr);
                    }
                }
                let has = ctx.fonts_mut(|f| {
                    words
                        .chars()
                        .filter(|c| !c.is_whitespace() && *c as u32 > 0x2FF && !f.has_glyph(&font(16.0, weight), *c))
                        .collect::<String>()
                });
                assert!(
                    missing.lock().unwrap().is_empty() && has.is_empty(),
                    "{} {weight:?}: {:?} {has:?}",
                    info.code,
                    missing.lock().unwrap()
                );
            }
        }
        lk_lang::only_here(None);
    }

    #[test]
    fn palabras_de_derecha_a_izquierda() {
        let g = with_painter(|p| galley(p, "שלום abc עולם", font(14.0, Regular), Color32::WHITE, 500.0, 1));
        let x = |c: char| g.rows[0].row.glyphs.iter().find(|g| g.chr == c).unwrap().pos.x;
        assert!(x('ש') > x('a') && x('a') > x('ע') && x('a') < x('c'));
    }

    #[test]
    fn marcas_en_utf16() {
        let v = split_marks("😀 hola @ana y", &[(8, 12, "ana".into())]);
        assert_eq!(v, [("😀 hola ".to_string(), None), ("@ana".into(), Some("ana".into())), (" y".into(), None)]);
    }
}
