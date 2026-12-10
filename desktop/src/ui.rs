//! Hand-painted desktop UI (see docs/DESIGN.md).
//!
//! Wide window: server list on the left, connection panel on the right, settings slide over
//! the right panel. Narrow window: one column (compact connection block above the list).
//! Every state change is eased (120–220 ms); nothing repaints while idle.

use crate::egui::{
    self, emath::easing, pos2, text::LayoutJob, vec2, Align2, Color32, CornerRadius, FontFamily,
    FontId, Id, Image, Key, Modifiers, Pos2, Rect, Response, Sense, Stroke, StrokeKind, TextFormat,
    Ui, UiBuilder,
};
use crate::engine::Mode;
use crate::service::State as ServiceState;
use crate::{flag_svg, looks_like_sub, App, Screen, Status};
use pulse_core::{ModePref, SortMode};
use std::hash::Hash;
use std::sync::atomic::Ordering;

mod net;

const fn c(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}
pub const BG: Color32 = c(0x0A0A0C);
const SIDE: Color32 = c(0x0E0E11);
const SURF: Color32 = c(0x141418);
const SURF_HI: Color32 = c(0x1B1B20);
const BORDER: Color32 = c(0x1E1E23);
const BORDER_HI: Color32 = c(0x2A2A31);
const FOCUS: Color32 = c(0x3A3A42);
const TEXT: Color32 = c(0xF4F4F5);
const LIGHT: Color32 = c(0xEDEDEF);
const MUTED: Color32 = c(0x8B8B94);
const FAINT: Color32 = c(0x5E5E67);
const GREEN: Color32 = c(0x34D399);
const AMBER: Color32 = c(0xFBBF24);
const RED: Color32 = c(0xF87171);

/// Below this width the layout collapses into one column.
const WIDE: f32 = 760.0;
const FAST: f32 = 0.12;
const MED: f32 = 0.2;

macro_rules! icons {
    ($($n:ident),*) => {
        fn icon_bytes(name: &str) -> &'static [u8] {
            match name {
                $(stringify!($n) => include_bytes!(concat!("../../assets/icons/", stringify!($n), ".svg")),)*
                "logo" => include_bytes!("../../assets/logo.svg"),
                _ => b"",
            }
        }
    };
}
icons!(power, settings, refresh, search, zap, down, up, back, check, shield, globe, link, gauge, paste, close, chevron, sort, minimize, maximize, restore, x, list, az, arrow, star, starfill, signal, plus, trash, export, import, alert);

fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}
fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn setup_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let win = std::path::Path::new("C:\\Windows\\Fonts");
    let mut load = |key: &str, file: &str| -> bool {
        match std::fs::read(win.join(file)) {
            Ok(b) => {
                fonts.font_data.insert(key.into(), std::sync::Arc::new(egui::FontData::from_owned(b)));
                true
            }
            Err(_) => false,
        }
    };
    let has_reg = load("ui", "segoeui.ttf");
    let has_semi = load("ui-semi", "seguisb.ttf");
    let has_bold = load("ui-bold", "segoeuib.ttf");
    let base: Vec<String> = fonts.families[&FontFamily::Proportional].clone();
    let fam = |first: Option<&str>| -> Vec<String> {
        first.map(|s| s.to_string()).into_iter().chain(base.iter().cloned()).collect()
    };
    let reg = fam(has_reg.then_some("ui"));
    let semi_f = fam(if has_semi { Some("ui-semi") } else if has_reg { Some("ui") } else { None });
    let bold_f = fam(if has_bold { Some("ui-bold") } else if has_reg { Some("ui") } else { None });
    fonts.families.insert(FontFamily::Proportional, reg);
    fonts.families.insert(FontFamily::Name("semi".into()), semi_f);
    fonts.families.insert(FontFamily::Name("bold".into()), bold_f);
    ctx.set_fonts(fonts);

    ctx.set_visuals(egui::Visuals::dark());
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        v.panel_fill = BG;
        v.window_fill = SURF;
        v.extreme_bg_color = SURF;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = c(0x3B3B45);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        v.text_cursor.stroke = Stroke::new(1.5, TEXT);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        s.spacing.item_spacing = vec2(0.0, 0.0);
        s.spacing.scroll.bar_width = 4.0;
        s.spacing.scroll.floating = true;
        s.text_styles.insert(egui::TextStyle::Body, regular(14.0));
        s.text_styles.insert(egui::TextStyle::Button, regular(14.0));
        s.animation_time = MED;
    });
}

// ---------- motion ----------

fn anim(ui: &Ui, id: impl Hash + std::fmt::Debug, on: bool, secs: f32) -> f32 {
    ui.ctx().animate_bool_with_time_and_easing(Id::unique(id), on, secs, easing::cubic_out)
}

fn anim_value(ui: &Ui, id: impl Hash + std::fmt::Debug, v: f32, secs: f32) -> f32 {
    ui.ctx().animate_value_with_time(Id::unique(id), v, secs)
}

/// Colour that eases towards `target` (each channel animated).
fn anim_color(ui: &Ui, id: &str, target: Color32) -> Color32 {
    let ch = |k: &str, v: u8| anim_value(ui, (id, k), v as f32, 0.5).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(ch("r", target.r()), ch("g", target.g()), ch("b", target.b()))
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

fn time(ui: &Ui) -> f32 {
    ui.input(|i| i.time) as f32
}

// ---------- primitives ----------

thread_local! {
    /// Rasterised SVGs keyed by (name, pixel width, pixel height). egui's own SVG cache drops
    /// a size as soon as the same file is shown at two sizes in one frame, so complex flags
    /// (coats of arms) were re-rasterised every frame — that was the stutter in the list.
    static SVG_TEX: std::cell::RefCell<std::collections::HashMap<(String, u32, u32), Option<egui::TextureHandle>>> =
        Default::default();
}

fn svg_image(ui: &Ui, key: &str, bytes: &'static [u8], rect: Rect) -> Option<Image<'static>> {
    let ppp = ui.ctx().pixels_per_point();
    let w = (rect.width() * ppp).round().max(1.0) as u32;
    let h = (rect.height() * ppp).round().max(1.0) as u32;
    SVG_TEX.with(|m| {
        let mut m = m.borrow_mut();
        let k = (key.to_string(), w, h);
        let tex = m.entry(k).or_insert_with(|| {
            let hint = egui::SizeHint::Size { width: w, height: h, maintain_aspect_ratio: false };
            let img = egui_extras::image::load_svg_bytes_with_size(bytes, hint, &Default::default()).ok()?;
            Some(ui.ctx().load_texture(format!("svg:{key}:{w}x{h}"), img, egui::TextureOptions::LINEAR))
        });
        tex.as_ref().map(|t| Image::from_texture(egui::load::SizedTexture::new(t.id(), rect.size())))
    })
}

thread_local! {
    static PATTERN: std::cell::RefCell<Option<(u32, egui::TextureHandle)>> = Default::default();
}

/// Side of one pattern tile in points.
const TILE: f32 = 280.0;

/// Barely visible doodle wallpaper (Telegram-style), anchored to the window so layers line up.
fn pattern(ui: &Ui, rect: Rect, opacity: f32) {
    if opacity <= 0.001 {
        return;
    }
    let ppp = ui.ctx().pixels_per_point();
    let px = (TILE * ppp).round() as u32;
    let tex = PATTERN.with(|p| {
        let mut p = p.borrow_mut();
        if p.as_ref().is_none_or(|(s, _)| *s != px) {
            let hint = egui::SizeHint::Size { width: px, height: px, maintain_aspect_ratio: false };
            let img = egui_extras::image::load_svg_bytes_with_size(include_bytes!("../../assets/pattern.svg"), hint, &Default::default()).ok();
            *p = img.map(|img| {
                let opts = egui::TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..egui::TextureOptions::LINEAR };
                (px, ui.ctx().load_texture("pattern", img, opts))
            });
        }
        p.as_ref().map(|(_, t)| t.id())
    });
    let Some(tex) = tex else { return };
    let uv = Rect::from_min_max((rect.min.to_vec2() / TILE).to_pos2(), (rect.max.to_vec2() / TILE).to_pos2());
    ui.painter().image(tex, rect, uv, Color32::from_white_alpha((11.0 * opacity) as u8));
}

/// Soft radial light (center -> transparent edge), slightly flattened.
fn glow(ui: &Ui, center: Pos2, radius: f32, color: Color32) {
    if color.a() == 0 {
        return;
    }
    let mut m = egui::Mesh::default();
    let n = 64u32;
    m.colored_vertex(center, color);
    let rings = [(0.45, 0.42), (0.75, 0.12), (1.0, 0.0)];
    for (ri, (rf, a)) in rings.iter().enumerate() {
        for k in 0..n {
            let t = k as f32 / n as f32 * std::f32::consts::TAU;
            m.colored_vertex(center + vec2(t.cos(), t.sin() * 0.78) * radius * *rf, color.gamma_multiply(*a));
        }
        let base = 1 + ri as u32 * n;
        for k in 0..n {
            let (a0, a1) = (base + k, base + (k + 1) % n);
            if ri == 0 {
                m.add_triangle(0, a0, a1);
            } else {
                m.add_triangle(a0 - n, a0, a1);
                m.add_triangle(a0 - n, a1, a1 - n);
            }
        }
    }
    ui.painter().add(m);
}

fn icon(ui: &Ui, name: &str, rect: Rect, tint: Color32) {
    if let Some(img) = svg_image(ui, name, icon_bytes(name), rect) {
        img.tint(tint).paint_at(ui, rect);
    }
}

fn chevron(ui: &Ui, rect: Rect, open_t: f32, tint: Color32) {
    let Some(img) = svg_image(ui, "chevron", icon_bytes("chevron"), rect) else { return };
    img.tint(tint)
        .rotate(open_t * std::f32::consts::FRAC_PI_2, vec2(0.5, 0.5))
        .paint_at(ui, rect);
}

fn flag(ui: &Ui, code: &str, rect: Rect) {
    let r = CornerRadius::same(3);
    match flag_svg(&code.to_ascii_lowercase()) {
        Some(b) => {
            if let Some(img) = svg_image(ui, &format!("flag:{code}"), b, rect) {
                img.corner_radius(r).paint_at(ui, rect);
            }
            ui.painter().rect_stroke(rect, r, Stroke::new(1.0, Color32::from_white_alpha(18)), StrokeKind::Inside);
        }
        None => {
            ui.painter().rect_filled(rect, r, SURF_HI);
            let s = rect.height() * 0.6;
            icon(ui, "globe", Rect::from_center_size(rect.center(), vec2(s, s)), MUTED);
        }
    }
}

/// Single-line text, truncated with an ellipsis to `max_w`.
fn text(ui: &Ui, pos: Pos2, anchor: Align2, s: &str, font: FontId, color: Color32, max_w: f32) -> Rect {
    let mut job = LayoutJob::single_section(s.to_string(), TextFormat::simple(font, color));
    job.wrap.max_width = max_w.max(10.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let g = ui.painter().layout_job(job);
    let rect = anchor.anchor_size(pos, g.size());
    ui.painter().galley(rect.min, g, color);
    rect
}

/// Wrapped paragraph; allocates its height in the layout.
fn para(ui: &mut Ui, s: &str, font: FontId, color: Color32, max_rows: usize) {
    let w = ui.available_width();
    let mut job = LayoutJob::single_section(s.to_string(), TextFormat::simple(font, color));
    job.wrap.max_width = w;
    job.wrap.max_rows = max_rows;
    job.wrap.overflow_character = Some('…');
    let g = ui.painter().layout_job(job);
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, color);
}

/// Settings "sliders": on hover the two knobs glide along their tracks in opposite
/// directions (top one left, bottom one right), like a mixer being nudged.
fn gear_button(ui: &mut Ui, id: &str, rect: Rect) -> Response {
    let r = ui.interact(rect, Id::unique(("ib", id)), Sense::click());
    let h = ui.ctx().animate_bool_with_time_and_easing(Id::unique(("ib-h", id)), r.hovered(), 0.34, easing::cubic_in_out);
    let press = anim(ui, ("ib-p", id), r.is_pointer_button_down_on(), 0.08);
    if h > 0.0 {
        ui.painter().rect_filled(rect.shrink(press), 8, SURF_HI.gamma_multiply(h));
    }
    // Drawn in the 24-unit space of the original icon, scaled to 18 pt.
    let k = 18.0 / 24.0;
    let o = rect.center() - vec2(12.0, 12.0) * k;
    let p = |x: f32, y: f32| o + vec2(x, y) * k;
    let col = mix(MUTED, TEXT, h);
    let stroke = Stroke::new(1.75 * k, col);
    let knob_r = 2.5 * k;
    let painter = ui.painter();
    for (y, from, to) in [(7.0, 16.0, 8.0), (17.0, 10.0, 16.0)] {
        let cx = from + (to - from) * h;
        for (a, b) in [(4.0, cx - 2.5), (cx + 2.5, 20.0)] {
            if b - a > 0.3 {
                painter.line_segment([p(a, y), p(b, y)], stroke);
                painter.circle_filled(p(a, y), stroke.width / 2.0, col);
                painter.circle_filled(p(b, y), stroke.width / 2.0, col);
            }
        }
        painter.circle_stroke(p(cx, y), knob_r, stroke);
        // Knob fills in slightly while active, so it reads as "grabbed".
        painter.circle_filled(p(cx, y), knob_r - stroke.width / 2.0, col.gamma_multiply(0.18 * h + 0.25 * press));
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Настройки")
}

/// Back arrow of the settings page: slides in with the page and nudges left on hover.
fn back_button(ui: &mut Ui, id: &str, rect: Rect, appear: f32) -> Response {
    let r = ui.interact(rect, Id::unique(("ib", id)), Sense::click());
    let h = anim(ui, ("ib-h", id), r.hovered(), FAST);
    let press = anim(ui, ("ib-p", id), r.is_pointer_button_down_on(), 0.08);
    if h > 0.0 {
        ui.painter().rect_filled(rect.shrink(press), 8, SURF_HI.gamma_multiply(h));
    }
    let dx = (1.0 - appear) * 14.0 - h * 3.0 - press * 2.0;
    let ir = Rect::from_center_size(rect.center() + vec2(dx, 0.0), vec2(18.0, 18.0));
    icon(ui, "arrow", ir, mix(MUTED, TEXT, h).gamma_multiply(appear));
    r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Назад · Esc")
}

fn icon_button(ui: &mut Ui, id: &str, rect: Rect, name: &str, tip: &str) -> Response {
    let r = ui.interact(rect, Id::unique(("ib", id)), Sense::click());
    let h = anim(ui, ("ib-h", id), r.hovered(), FAST);
    let press = if r.is_pointer_button_down_on() { 1.0 } else { 0.0 };
    if h > 0.0 {
        ui.painter().rect_filled(rect.shrink(press), 8, SURF_HI.gamma_multiply(h));
    }
    icon(ui, name, Rect::from_center_size(rect.center(), vec2(18.0, 18.0)), mix(MUTED, TEXT, h));
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    if tip.is_empty() {
        r
    } else {
        r.on_hover_text(tip)
    }
}

fn toggle(ui: &mut Ui, id: &str, rect: Rect, on: &mut bool) -> bool {
    let r = ui.interact(rect, Id::unique(("tg", id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let mut changed = false;
    if r.clicked() {
        *on = !*on;
        changed = true;
    }
    let t = anim(ui, ("tg-t", id), *on, MED);
    ui.painter().rect_filled(rect, 10, mix(c(0x2A2A31), TEXT, t));
    let x = egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, t);
    ui.painter().circle_filled(pos2(x, rect.center().y), 7.0, mix(MUTED, BG, t));
    changed
}

fn spinner(ui: &Ui, center: Pos2, r: f32, color: Color32) {
    let t = time(ui) * 5.0;
    let pts: Vec<Pos2> = (0..=20)
        .map(|k| {
            let a = t + k as f32 / 20.0 * 4.2;
            center + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    ui.painter().add(egui::Shape::line(pts, Stroke::new(1.6, color)));
    ui.ctx().request_repaint_after(crate::FRAME);
}

fn ping_color(p: u32) -> Color32 {
    if p < 200 {
        GREEN
    } else if p < 400 {
        AMBER
    } else {
        RED
    }
}

fn fmt_bytes(b: u64) -> String {
    let f = b as f64;
    if f >= 1e9 {
        format!("{:.1} ГБ", f / 1e9)
    } else if f >= 1e6 {
        format!("{:.0} МБ", f / 1e6)
    } else {
        format!("{:.0} КБ", f / 1e3)
    }
}

fn fmt_speed(b: u64) -> (String, &'static str) {
    let f = b as f64;
    if f >= 1e6 {
        (format!("{:.1}", f / 1e6), "МБ/с")
    } else {
        (format!("{:.0}", f / 1e3), "КБ/с")
    }
}

fn fmt_date(unix: u64) -> String {
    // civil-from-days (Howard Hinnant)
    let z = (unix / 86400) as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{d:02}.{m:02}.{y}")
}

fn fmt_dur(s: u64) -> String {
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn mode_label(m: Mode) -> &'static str {
    match m {
        Mode::Tun => "TUN",
        Mode::Proxy => "Прокси",
    }
}

pub fn country_name(code: &str) -> Option<&'static str> {
    Some(match code {
        "RU" => "Россия", "DE" => "Германия", "NL" => "Нидерланды", "FI" => "Финляндия",
        "FR" => "Франция", "GB" => "Великобритания", "US" => "США", "CA" => "Канада",
        "SE" => "Швеция", "NO" => "Норвегия", "DK" => "Дания", "PL" => "Польша",
        "LV" => "Латвия", "LT" => "Литва", "EE" => "Эстония", "CZ" => "Чехия",
        "AT" => "Австрия", "CH" => "Швейцария", "IT" => "Италия", "ES" => "Испания",
        "PT" => "Португалия", "BE" => "Бельгия", "LU" => "Люксембург", "IE" => "Ирландия",
        "IS" => "Исландия", "RO" => "Румыния", "BG" => "Болгария", "HU" => "Венгрия",
        "RS" => "Сербия", "HR" => "Хорватия", "SI" => "Словения", "SK" => "Словакия",
        "GR" => "Греция", "CY" => "Кипр", "MD" => "Молдова", "UA" => "Украина",
        "BY" => "Беларусь", "KZ" => "Казахстан", "UZ" => "Узбекистан", "KG" => "Киргизия",
        "AM" => "Армения", "GE" => "Грузия", "AZ" => "Азербайджан", "TR" => "Турция",
        "AE" => "ОАЭ", "IL" => "Израиль", "IN" => "Индия", "JP" => "Япония",
        "KR" => "Корея", "CN" => "Китай", "HK" => "Гонконг", "TW" => "Тайвань",
        "SG" => "Сингапур", "MY" => "Малайзия", "TH" => "Таиланд", "VN" => "Вьетнам",
        "ID" => "Индонезия", "PH" => "Филиппины", "AU" => "Австралия", "NZ" => "Новая Зеландия",
        "BR" => "Бразилия", "AR" => "Аргентина", "MX" => "Мексика", "CL" => "Чили",
        "ZA" => "ЮАР", "EG" => "Египет", "MN" => "Монголия", "AL" => "Албания",
        "MK" => "Македония", "BA" => "Босния", "ME" => "Черногория", "MT" => "Мальта",
        "NG" => "Нигерия", "GH" => "Гана", "KE" => "Кения", "MA" => "Марокко",
        "TN" => "Тунис", "DZ" => "Алжир", "LB" => "Ливан", "JO" => "Иордания",
        "SA" => "Саудовская Аравия", "QA" => "Катар", "KW" => "Кувейт", "BH" => "Бахрейн",
        "OM" => "Оман", "IR" => "Иран", "IQ" => "Ирак", "PK" => "Пакистан",
        "BD" => "Бангладеш", "LK" => "Шри-Ланка", "NP" => "Непал", "KH" => "Камбоджа",
        "TJ" => "Таджикистан", "TM" => "Туркменистан", "CO" => "Колумбия", "PE" => "Перу",
        "VE" => "Венесуэла", "EC" => "Эквадор", "UY" => "Уругвай", "PY" => "Парагвай",
        "BO" => "Боливия", "CR" => "Коста-Рика", "PA" => "Панама", "DO" => "Доминикана",
        "PR" => "Пуэрто-Рико", "JM" => "Ямайка", "ET" => "Эфиопия",
        "TZ" => "Танзания", "UG" => "Уганда", "SN" => "Сенегал", "CI" => "Кот-д’Ивуар",
        "AO" => "Ангола", "MU" => "Маврикий", "LI" => "Лихтенштейн", "MC" => "Монако",
        "AD" => "Андорра", "SM" => "Сан-Марино", "GI" => "Гибралтар", "IM" => "Остров Мэн",
        "XK" => "Косово", "MO" => "Макао", "BN" => "Бруней", "LA" => "Лаос",
        "MM" => "Мьянма", "FJ" => "Фиджи", "UK" => "Великобритания",
        _ => return None,
    })
}

// ---------- server groups ----------

struct Group {
    /// Unique per subscription: expansion state + animation ids.
    key: String,
    code: String,
    name: String,
    nodes: Vec<usize>,
    best: Option<u32>,
}

fn ping_of(app: &App, i: usize) -> Option<Option<u32>> {
    app.ping_idx.get(i).copied().flatten()
}

fn ping_rank(app: &App, i: usize) -> (u8, u32, usize) {
    match ping_of(app, i) {
        Some(Some(p)) => (0, p, i),
        None => (1, 0, i),
        Some(None) => (2, 0, i),
    }
}

/// "Ливан #2" → "Ливан": the country part of a server name.
fn base_name(name: &str) -> String {
    let t = name.trim();
    match t.rfind(" #") {
        Some(k) if t[k + 2..].chars().all(|c| c.is_ascii_digit()) => t[..k].trim().to_string(),
        _ => t.to_string(),
    }
}

/// Group key for the provider's whitelist-bypass (LTE) servers, pinned on top.
const LTE: &str = "~lte";

/// Whitelist-bypass servers: providers mark them in the name ("🇷🇺 LTE #3", "Обход БС",
/// "Белые списки"). There is no protocol flag for it, so the name is all we have.
pub(crate) fn is_lte(name: &str) -> bool {
    let u = name.to_uppercase();
    u.split(|c: char| !c.is_alphanumeric()).any(|w| w == "LTE" || w == "БС" || w == "WHITELIST")
        || ["БЕЛЫЕ СПИСК", "БЕЛЫЙ СПИС", "БЕЛЫХ СПИС", "ОБХОД"].iter().any(|k| u.contains(k))
}

fn plural_servers(n: usize) -> String {
    let w = match (n % 10, n % 100) {
        (1, r) if r != 11 => "сервер",
        (2..=4, r) if !(12..=14).contains(&r) => "сервера",
        _ => "серверов",
    };
    format!("{n} {w}")
}

/// One subscription's part of the list (or the favorites on top: `sub == None`).
struct Section {
    sub: Option<usize>,
    count: usize,
    groups: Vec<Group>,
    /// Favorites only: flat list.
    nodes: Vec<usize>,
}

thread_local! {
    static GROUPS: std::cell::RefCell<Option<(u64, SortMode, std::rc::Rc<Vec<Section>>)>> = const { std::cell::RefCell::new(None) };
}

/// Cached: rebuilt only when nodes, pings, favorites or the sort mode change.
fn groups(app: &App) -> std::rc::Rc<Vec<Section>> {
    GROUPS.with(|c| {
        let mut c = c.borrow_mut();
        match &*c {
            Some((rev, s, g)) if *rev == app.rev && *s == app.settings.sort => g.clone(),
            _ => {
                let g = std::rc::Rc::new(build_sections(app));
                *c = Some((app.rev, app.settings.sort, g.clone()));
                g
            }
        }
    })
}

fn build_sections(app: &App) -> Vec<Section> {
    let mut out = vec![];
    let favs: Vec<usize> = (0..app.nodes.len()).filter(|&i| app.settings.favorites.contains(&app.nodes[i].key())).collect();
    if !favs.is_empty() {
        let mut nodes = favs;
        if app.settings.sort == SortMode::Ping {
            nodes.sort_by_key(|&i| ping_rank(app, i));
        }
        out.push(Section { sub: None, count: nodes.len(), groups: vec![], nodes });
    }
    let subs = app.src.iter().copied().max().map_or(1, |m| m + 1);
    for k in 0..subs {
        let idx: Vec<usize> = (0..app.nodes.len()).filter(|&i| app.src.get(i).copied().unwrap_or(0) == k).collect();
        if idx.is_empty() {
            continue;
        }
        out.push(Section { sub: Some(k), count: idx.len(), groups: build_groups(app, k, &idx), nodes: vec![] });
    }
    out
}

/// Groups in subscription order (first appearance), LTE first; optionally by ping.
fn build_groups(app: &App, sub: usize, idx: &[usize]) -> Vec<Group> {
    let mode = app.settings.sort;
    let mut map: Vec<Group> = vec![];
    for &i in idx {
        let n = &app.nodes[i];
        let code = if is_lte(&n.name) { LTE.to_string() } else { n.country.clone() };
        match map.iter_mut().find(|g| g.code == code) {
            Some(g) => g.nodes.push(i),
            None => {
                let name = if code == LTE {
                    "Обход белых списков · LTE".to_string()
                } else if code.is_empty() {
                    "Другие".to_string()
                } else {
                    country_name(&code).map(str::to_string).unwrap_or_else(|| base_name(&n.name))
                };
                map.push(Group { key: format!("{sub}/{code}"), code, name, nodes: vec![i], best: None });
            }
        }
    }
    for g in &mut map {
        match mode {
            SortMode::Ping => g.nodes.sort_by_key(|&i| ping_rank(app, i)),
            SortMode::Name => g.nodes.sort_by_cached_key(|&i| app.nodes[i].name.to_lowercase()),
            SortMode::Subscription => {}
        }
        g.best = g.nodes.iter().filter_map(|&i| ping_of(app, i).flatten()).min();
    }
    // Stable sorts: LTE always first, "other" last; ties keep the provider's order.
    match mode {
        SortMode::Ping => map.sort_by_key(|g| (g.code != LTE, g.code.is_empty(), g.best.map(|p| (0, p)).unwrap_or((1, 0)))),
        SortMode::Name => map.sort_by_cached_key(|g| (g.code != LTE, g.code.is_empty(), g.name.to_lowercase())),
        SortMode::Subscription => map.sort_by_key(|g| g.code != LTE),
    }
    map
}

// ---------- root ----------

pub fn draw(app: &mut App, ui: &mut Ui) {
    keyboard(app, ui);
    egui::CentralPanel::default().frame(egui::Frame::new().fill(BG)).show(ui, |ui| {
        let win = ui.max_rect();
        // Headers share one row with the window buttons: content starts at the very top.
        let full = win;
        let wide = win.width() >= WIDE && !app.settings.sub_url.is_empty();
        let side_w = (win.width() * 0.4).clamp(340.0, 440.0);
        if wide {
            ui.painter().rect_filled(Rect::from_min_size(win.min, vec2(side_w, win.height())), 0, SIDE);
            ui.painter().vline(win.left() + side_w - 0.5, win.y_range(), Stroke::new(1.0, BORDER));
        }
        // The pattern belongs to the connect screen; settings sit on a plain background.
        let st0 = anim(ui, "settings-open", app.screen == Screen::Settings, MED);
        pattern(ui, if wide { Rect::from_min_max(pos2(win.left() + side_w, win.top()), win.max) } else { win }, 1.0 - st0);
        title_drag(ui, win);
        if app.settings.sub_url.is_empty() {
            onboarding(app, ui, full);
            window_buttons(ui, win);
            window_frame(ui, win);
            return;
        }
        let st = anim(ui, "settings-open", app.screen == Screen::Settings, MED);
        if wide {
            let side = Rect::from_min_size(full.min, vec2(side_w, full.height()));
            let main = Rect::from_min_max(pos2(side.right(), full.top()), full.max);
            let mut su = ui.new_child(UiBuilder::new().max_rect(side).id_salt("side").layout(egui::Layout::top_down(egui::Align::Min)));
            su.set_clip_rect(side);
            sidebar(app, &mut su, true);
            layer(ui, main, "main", 1.0 - st, 0.0, |ui| connection_panel(app, ui, main));
            layer(ui, main, "settings", st, (1.0 - st) * 24.0, |ui| settings_panel(app, ui, true));
        } else {
            layer(ui, full, "narrow", 1.0 - st, 0.0, |ui| {
                compact_panel(app, ui);
                sidebar(app, ui, false);
            });
            layer(ui, full, "settings-n", st, (1.0 - st) * 24.0, |ui| settings_panel(app, ui, false));
        }
        window_buttons(ui, win);
        window_frame(ui, win);
    });
}


// ---------- window chrome (no system title bar) ----------

/// Height of the top row (app headers + window buttons), the drag area of the window.
const TITLE_H: f32 = 60.0;
const BTN_W: f32 = 40.0;
/// Width reserved on the right for the three window buttons.
const CTRL_W: f32 = BTN_W * 3.0 + 16.0;

fn maximized(ui: &Ui) -> bool {
    ui.input(|i| i.viewport().maximized.unwrap_or(false))
}

/// Registered first, so buttons placed in the top row later still get their clicks.
fn title_drag(ui: &mut Ui, win: Rect) {
    use egui::ViewportCommand as V;
    let drag = Rect::from_min_max(win.min, pos2(win.right() - CTRL_W, win.top() + TITLE_H));
    let r = ui.interact(drag, Id::unique("titlebar"), Sense::click_and_drag());
    let max = maximized(ui);
    if r.double_clicked() {
        ui.ctx().send_viewport_cmd(V::Maximized(!max));
    } else if r.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(V::StartDrag);
    }
}

/// Minimize / maximize / close, centred on the header row.
fn window_buttons(ui: &mut Ui, win: Rect) {
    use egui::ViewportCommand as V;
    let max = maximized(ui);
    let left = win.right() - CTRL_W + 4.0;
    let cy = win.top() + TITLE_H / 2.0;
    let buttons = [
        ("minimize", "Свернуть"),
        (if max { "restore" } else { "maximize" }, if max { "Восстановить" } else { "Развернуть" }),
        ("x", "Закрыть"),
    ];
    for (k, (name, tip)) in buttons.into_iter().enumerate() {
        let rect = Rect::from_center_size(pos2(left + BTN_W * (k as f32 + 0.5), cy), vec2(BTN_W - 4.0, 34.0));
        let resp = ui.interact(rect, Id::unique(("winbtn", k)), Sense::click()).on_hover_text_at_pointer(tip);
        let h = anim(ui, ("winbtn-h", k), resp.hovered(), FAST);
        let close = k == 2;
        let bg = if close { c(0xC42B1C).gamma_multiply(h) } else { Color32::from_white_alpha(14).gamma_multiply(h) };
        if h > 0.0 {
            ui.painter().rect_filled(rect, 8, bg);
        }
        let tint = if close { mix(MUTED, Color32::WHITE, h) } else { mix(MUTED, TEXT, h) };
        icon(ui, name, Rect::from_center_size(rect.center(), vec2(15.0, 15.0)), tint);
        if resp.clicked() {
            ui.ctx().send_viewport_cmd(match k {
                0 => V::Minimized(true),
                1 => V::Maximized(!max),
                _ => V::Close,
            });
        }
    }
}

/// 1 px outline and invisible resize edges (the window has no native frame).
fn window_frame(ui: &mut Ui, win: Rect) {
    use egui::{CursorIcon as C, ResizeDirection as D};
    if maximized(ui) {
        return;
    }
    let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("frame")));
    p.rect_stroke(win, 0, Stroke::new(1.0, BORDER_HI), StrokeKind::Inside);
    let e = 5.0;
    let (l, t, r, b) = (win.left(), win.top(), win.right(), win.bottom());
    let edges = [
        (Rect::from_min_max(pos2(l, t), pos2(l + e, t + e)), D::NorthWest, C::ResizeNorthWest),
        (Rect::from_min_max(pos2(r - e, t), pos2(r, t + e)), D::NorthEast, C::ResizeNorthEast),
        (Rect::from_min_max(pos2(l, b - e), pos2(l + e, b)), D::SouthWest, C::ResizeSouthWest),
        (Rect::from_min_max(pos2(r - e, b - e), pos2(r, b)), D::SouthEast, C::ResizeSouthEast),
        (Rect::from_min_max(pos2(l + e, t), pos2(r - e, t + 3.0)), D::North, C::ResizeNorth),
        (Rect::from_min_max(pos2(l + e, b - e), pos2(r - e, b)), D::South, C::ResizeSouth),
        (Rect::from_min_max(pos2(l, t + e), pos2(l + e, b - e)), D::West, C::ResizeWest),
        (Rect::from_min_max(pos2(r - e, t + e), pos2(r, b - e)), D::East, C::ResizeEast),
    ];
    for (k, (rect, dir, cur)) in edges.into_iter().enumerate() {
        let resp = ui.interact(rect, Id::unique(("resize", k)), Sense::drag()).on_hover_cursor(cur);
        if resp.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
        }
    }
}

/// A sub-area drawn with `opacity` and shifted right by `dx` (used for crossfades).
fn layer(ui: &mut Ui, rect: Rect, salt: &str, opacity: f32, dx: f32, f: impl FnOnce(&mut Ui)) {
    if opacity <= 0.001 {
        return;
    }
    let r = rect.translate(vec2(dx, 0.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(r).id_salt(salt).layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    if opacity < 1.0 {
        // Opaque backing so the two layers don't bleed into each other mid-fade.
        child.painter().rect_filled(rect, 0, BG.gamma_multiply(opacity));
        pattern(&child, rect, opacity);
    }
    child.set_opacity(opacity);
    if opacity < 0.5 {
        child.disable();
    }
    f(&mut child);
}

/// "Поиск · Ctrl+F": the shortcut part is dimmer and fades out once the field has focus.
fn search_hint(focus: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let fmt = |color| egui::TextFormat { font_id: regular(13.5), color, ..Default::default() };
    job.append("Поиск", 0.0, fmt(FAINT));
    let dim = mix(FAINT, SURF, 0.55).gamma_multiply(1.0 - focus);
    if dim.a() > 0 {
        job.append("  ·  Ctrl+F", 0.0, fmt(dim));
    }
    job
}

fn search_id() -> Id {
    Id::unique("search-field")
}

fn keyboard(app: &mut App, ui: &mut Ui) {
    let (find, enter, esc) = ui.input_mut(|i| {
        (i.consume_key(Modifiers::COMMAND, Key::F), i.key_pressed(Key::Enter), i.key_pressed(Key::Escape))
    });
    let typing = ui.ctx().memory(|m| m.focused().is_some());
    // Ctrl+V outside text fields: a subscription link from the clipboard is added right away.
    if !typing {
        let pasted = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Paste(t) => Some(t.clone()),
                _ => None,
            })
        });
        let ctrl_v = pasted.is_none() && ui.input(|i| i.modifiers.command && i.key_pressed(Key::V));
        if let Some(t) = pasted.or_else(|| ctrl_v.then(crate::clipboard_text).flatten()) {
            app.screen = Screen::Main;
            app.paste_sub(&t);
        }
    }
    if find {
        app.screen = Screen::Main;
        app.focus_search = true;
    }
    if esc {
        if app.screen == Screen::Settings {
            app.screen = Screen::Main;
        } else if !app.search.is_empty() {
            app.search.clear();
            ui.ctx().memory_mut(|m| m.surrender_focus(search_id()));
        }
    }
    if enter && !typing && app.screen == Screen::Main && !app.settings.sub_url.is_empty() {
        app.toggle();
    }
}

// ---------- onboarding ----------

fn onboarding(app: &mut App, ui: &mut Ui, full: Rect) {
    // Same brand mark as the server list header, in the window's top-left corner.
    let cy = full.top() + TITLE_H / 2.0;
    icon(ui, "logo", Rect::from_min_size(pos2(full.left() + 18.0, cy - 11.0), vec2(22.0, 22.0)), Color32::WHITE);
    text(ui, pos2(full.left() + 50.0, cy), Align2::LEFT_CENTER, "pulse", bold(17.0), TEXT, 100.0);
    let w = (full.width() - 48.0).min(440.0);
    let r = Rect::from_center_size(full.center(), vec2(w, 240.0));
    let mut ui = ui.new_child(UiBuilder::new().max_rect(r).layout(egui::Layout::top_down(egui::Align::Min)));
    let (tr, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
    text(&ui, tr.left_center(), Align2::LEFT_CENTER, "Добавьте подписку", bold(28.0), TEXT, w);
    ui.add_space(8.0);
    para(&mut ui, "Вставьте ссылку из бота или личного кабинета. Серверы загрузятся сами и будут обновляться каждую минуту.", regular(14.0), MUTED, 3);
    ui.add_space(24.0);
    let submitted = url_field(app, &mut ui);
    ui.add_space(12.0);
    let ok = looks_like_sub(&app.url_input);
    let (br, _) = ui.allocate_exact_size(vec2(w, 46.0), Sense::hover());
    if plain_button(&mut ui, "onb", br, "Продолжить", ok).clicked() || (submitted && ok) {
        let u = app.url_input.clone();
        app.set_subscription(u);
        app.screen = Screen::Main;
        app.connect_soon();
    }
}

fn plain_button(ui: &mut Ui, id: &str, rect: Rect, label: &str, enabled: bool) -> Response {
    let r = ui.interact(rect, Id::unique(("pb", id)), if enabled { Sense::click() } else { Sense::hover() });
    let h = anim(ui, ("pb-h", id), enabled && r.hovered(), FAST);
    let e = anim(ui, ("pb-e", id), enabled, MED);
    let bg = mix(SURF_HI, mix(LIGHT, Color32::WHITE, h), e);
    ui.painter().rect_filled(rect, 10, bg);
    text(ui, rect.center(), Align2::CENTER_CENTER, label, semi(14.5), mix(FAINT, BG, e), rect.width());
    if enabled {
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        r
    }
}

/// Subscription URL input. Returns true when Enter was pressed in it.
fn url_field(app: &mut App, ui: &mut Ui) -> bool {
    let id = Id::unique("url-field");
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
    let f = anim(ui, "url-focus", ui.memory(|m| m.has_focus(id)), FAST);
    ui.painter().rect_filled(rect, 10, SURF);
    ui.painter().rect_stroke(rect, 10, Stroke::new(1.0, mix(BORDER, FOCUS, f)), StrokeKind::Inside);
    icon(ui, "link", Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(16.0, 16.0)), mix(FAINT, MUTED, f));
    let edit_rect = Rect::from_min_max(pos2(rect.left() + 38.0, rect.top()), pos2(rect.right() - 44.0, rect.bottom()));
    let mut child = ui.new_child(UiBuilder::new().max_rect(edit_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    // The link is a personal access key: keep it masked unless the user is editing it,
    // so it never leaks through screen sharing or screenshots.
    let editing = ui.memory(|m| m.has_focus(id));
    let out = child.add(
        egui::TextEdit::singleline(&mut app.url_input)
            .id(id)
            .password(!editing)
            .frame(egui::Frame::NONE)
            .hint_text(egui::RichText::new("https://…/sub/…").color(FAINT))
            .font(regular(13.5))
            .desired_width(edit_rect.width()),
    );
    let btn = Rect::from_center_size(pos2(rect.right() - 22.0, rect.center().y), vec2(30.0, 30.0));
    if icon_button(ui, "paste", btn, "paste", "Вставить из буфера").clicked() {
        if let Some(t) = crate::clipboard_text() {
            app.url_input = t.trim().to_string();
        }
    }
    out.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}

// ---------- sidebar (server list) ----------

fn sidebar(app: &mut App, ui: &mut Ui, with_header: bool) {
    let pad = 16.0;
    let w = ui.available_width();
    if with_header {
        let (hr, _) = ui.allocate_exact_size(vec2(w, TITLE_H), Sense::hover());
        icon(ui, "logo", Rect::from_min_size(pos2(hr.left() + pad + 2.0, hr.center().y - 11.0), vec2(22.0, 22.0)), Color32::WHITE);
        text(ui, pos2(hr.left() + pad + 34.0, hr.center().y), Align2::LEFT_CENTER, "pulse", bold(17.0), TEXT, 100.0);
        if app.fetching {
            spinner(ui, pos2(hr.right() - pad - 8.0, hr.center().y), 6.0, FAINT);
        } else if !app.nodes.is_empty() {
            let s = format!("{} серверов", app.nodes.len());
            text(ui, pos2(hr.right() - pad, hr.center().y), Align2::RIGHT_CENTER, &s, regular(12.0), FAINT, 140.0);
        }
    }

    // search + ping
    let (row, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
    let row = row.shrink2(vec2(pad, 0.0));
    let ping_w = 92.0;
    let sort_w = 36.0;
    let sr = Rect::from_min_max(row.min, pos2(row.right() - ping_w - sort_w - 16.0, row.bottom()));
    let so = Rect::from_min_size(pos2(sr.right() + 8.0, row.top()), vec2(sort_w, row.height()));
    sort_menu(app, ui, so);
    let f = anim(ui, "search-focus", ui.memory(|m| m.has_focus(search_id())), FAST);
    ui.painter().rect_filled(sr, 9, SURF);
    ui.painter().rect_stroke(sr, 9, Stroke::new(1.0, mix(BORDER, FOCUS, f)), StrokeKind::Inside);
    icon(ui, "search", Rect::from_center_size(pos2(sr.left() + 17.0, sr.center().y), vec2(15.0, 15.0)), mix(FAINT, MUTED, f));
    let er = Rect::from_min_max(pos2(sr.left() + 32.0, sr.top()), pos2(sr.right() - 8.0, sr.bottom()));
    let mut child = ui.new_child(UiBuilder::new().max_rect(er).layout(egui::Layout::left_to_right(egui::Align::Center)));
    if app.focus_search {
        app.focus_search = false;
        child.ctx().memory_mut(|m| m.request_focus(search_id()));
    }
    child.add(
        egui::TextEdit::singleline(&mut app.search)
            .id(search_id())
            .frame(egui::Frame::NONE)
            .hint_text(search_hint(f))
            .font(regular(13.5))
            .desired_width(er.width()),
    );

    let br = Rect::from_min_max(pos2(row.right() - ping_w, row.top()), row.max);
    let resp = ui.interact(br, Id::unique("ping-btn"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = anim(ui, "ping-h", resp.hovered(), FAST);
    let (done, total) = app.ping_progress;
    let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
    // Progress moves in coalesced steps (~8/s); animating it would mean continuous frames.
    let shown = if app.pinging { frac } else { 0.0 };
    let vis = anim(ui, "ping-on", app.pinging, MED);
    let p = ui.painter();
    p.rect_filled(br, 9, mix(SURF, SURF_HI, h));
    if vis > 0.0 {
        let fill = Rect::from_min_max(br.min, pos2(br.left() + br.width() * shown, br.bottom()));
        // Clip a full-size rounded rect so the fill keeps the button's shape at any percentage.
        p.with_clip_rect(fill.intersect(p.clip_rect())).rect_filled(br, 9, c(0x2F2F38).gamma_multiply(vis));
    }
    p.rect_stroke(br, 9, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    icon(ui, "gauge", Rect::from_center_size(pos2(br.left() + 20.0, br.center().y), vec2(15.0, 15.0)), mix(MUTED, TEXT, h));
    let label = if app.pinging { format!("{:.0}%", frac * 100.0) } else { "Пинг".into() };
    text(ui, pos2(br.left() + 34.0, br.center().y), Align2::LEFT_CENTER, &label, semi(13.0), TEXT, 56.0);
    let resp = resp.on_hover_text(if app.pinging { "Начать заново" } else { "Проверить задержку всех серверов" });
    if resp.clicked() {
        app.ping_all();
    }
    ui.add_space(10.0);

    // list
    let q = app.search.trim().to_lowercase();
    let mut chosen: Option<Option<usize>> = None;
    let mut toggle_group: Option<String> = None;
    let mut toggle_section: Option<Option<usize>> = None;
    let mut fav: Option<usize> = None;
    let mut delete_sub: Option<(usize, bool)> = None;
    let sel = if app.settings.auto_server { None } else { app.selected_index() };
    egui::ScrollArea::vertical().id_salt(("list", with_header)).auto_shrink(false).show(ui, |ui| {
        let w = ui.available_width();
        if app.nodes.is_empty() {
            ui.add_space(40.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
            let msg = if app.fetching { "Загружаем серверы…" } else { app.sub_error.as_deref().unwrap_or("Список серверов пуст") };
            text(ui, r.center(), Align2::CENTER_CENTER, msg, regular(13.0), FAINT, w - 32.0);
            return;
        }
        if q.is_empty() {
            if auto_row(app, ui, w) {
                chosen = Some(None);
            }
            ui.add_space(6.0);
            for sec in groups(app).iter() {
            let sec_key = sec.sub.map_or("fav".to_string(), |k| format!("sub:{k}"));
            let folded = match sec.sub {
                Some(k) => app.settings.folded_subs.contains(&k),
                None => app.expanded.contains("fav-folded"),
            };
            let title = sec.sub.map_or("Избранное".to_string(), |k| app.sub_name(k));
            let err = sec.sub.is_some_and(|k| app.sub_errors.get(k).is_some_and(|e| e.is_some()));
            let confirm = sec.sub.is_some() && app.del_confirm.is_some_and(|(k, t)| Some(k) == sec.sub && t.elapsed().as_secs() < 4);
            let (fold, del) = section_row(ui, w, &sec_key, &title, sec.count, sec.sub.is_none(), !folded, err, confirm);
            if fold {
                toggle_section = Some(sec.sub);
            }
            if del {
                delete_sub = sec.sub.map(|k| (k, confirm));
            }
            if folded {
                ui.add_space(4.0);
                continue;
            }
            if sec.sub.is_none() {
                for &i in &sec.nodes {
                    let label = country_name(&app.nodes[i].country).unwrap_or("");
                    if node_row(app, ui, w, i, sel == Some(i), label, &mut fav) {
                        chosen = Some(Some(i));
                    }
                }
                ui.add_space(6.0);
                continue;
            }
            for g in sec.groups.iter() {
                if g.nodes.len() == 1 {
                    let i = g.nodes[0];
                    if node_row(app, ui, w, i, sel == Some(i), &g.name, &mut fav) {
                        chosen = Some(Some(i));
                    }
                    continue;
                }
                let open = app.expanded.contains(&g.key) != (g.code == LTE);
                let contains_sel = sel.is_some_and(|s| g.nodes.contains(&s));
                // Off-screen group headers only reserve space.
                let top = ui.cursor().top();
                let clip = ui.clip_rect();
                if top > clip.bottom() || top + 52.0 < clip.top() {
                    ui.add_space(52.0 + ui.spacing().item_spacing.y);
                } else if group_row(app, ui, w, g, open, contains_sel) {
                    toggle_group = Some(g.key.clone());
                }
                let t = anim(ui, ("grp", &g.key), open, 0.22);
                if t > 0.001 {
                    let row_h = 40.0;
                    let full_h = row_h * g.nodes.len() as f32;
                    let (area, _) = ui.allocate_exact_size(vec2(w, full_h * t), Sense::hover());
                    let clip = area.intersect(ui.clip_rect());
                    let mut cu = ui.new_child(
                        UiBuilder::new()
                            .max_rect(Rect::from_min_size(area.min, vec2(w, full_h)))
                            .id_salt(("grp-body", &g.key))
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    cu.set_clip_rect(clip);
                    cu.set_opacity(t);
                    for (k, &i) in g.nodes.iter().enumerate() {
                        let top = area.top() + k as f32 * row_h;
                        // Rows outside the visible area only reserve space.
                        if top > clip.bottom() || top + row_h < clip.top() {
                            cu.add_space(row_h);
                            continue;
                        }
                        if child_row(app, &mut cu, w, i, sel == Some(i), &mut fav) && t > 0.9 {
                            chosen = Some(Some(i));
                        }
                    }
                }
            }
            ui.add_space(6.0);
            }
            add_sub_row(app, ui, w);
        } else {
            let mut hits: Vec<usize> = (0..app.nodes.len())
                .filter(|&i| {
                    let n = &app.nodes[i];
                    let cn = country_name(&n.country).unwrap_or("").to_lowercase();
                    n.name.to_lowercase().contains(&q)
                        || cn.contains(&q)
                        || n.country.to_lowercase() == q
                        || n.proto.to_lowercase().contains(&q)
                })
                .collect();
            match app.settings.sort {
                SortMode::Ping => hits.sort_by_key(|&i| ping_rank(app, i)),
                SortMode::Name => hits.sort_by_cached_key(|&i| app.nodes[i].name.to_lowercase()),
                SortMode::Subscription => {}
            }
            if hits.is_empty() {
                ui.add_space(30.0);
                let (r, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
                text(ui, r.center(), Align2::CENTER_CENTER, "Ничего не найдено", regular(13.0), FAINT, w);
            }
            let clip = ui.clip_rect();
            for i in hits {
                let top = ui.cursor().top();
                if top > clip.bottom() + 200.0 || top + 52.0 < clip.top() - 200.0 {
                    ui.add_space(52.0);
                    continue;
                }
                let label = country_name(&app.nodes[i].country).unwrap_or("");
                if node_row(app, ui, w, i, sel == Some(i), label, &mut fav) {
                    chosen = Some(Some(i));
                }
            }
        }
        ui.add_space(12.0);
    });
    if let Some(i) = fav {
        app.toggle_favorite(i);
    }
    match delete_sub {
        Some((k, true)) => {
            app.del_confirm = None;
            app.remove_subscription_at(k);
            app.notice = Some(("Подписка удалена".into(), std::time::Instant::now()));
        }
        Some((k, false)) => {
            app.del_confirm = Some((k, std::time::Instant::now()));
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(4));
        }
        None => {}
    }
    if let Some(sec) = toggle_section {
        match sec {
            Some(k) => {
                if let Some(p) = app.settings.folded_subs.iter().position(|&x| x == k) {
                    app.settings.folded_subs.remove(p);
                } else {
                    app.settings.folded_subs.push(k);
                }
                app.save();
            }
            None => {
                if !app.expanded.remove("fav-folded") {
                    app.expanded.insert("fav-folded".into());
                }
            }
        }
    }
    if let Some(code) = toggle_group {
        if !app.expanded.remove(&code) {
            app.expanded.insert(code);
        }
    }
    if let Some(c) = chosen {
        app.choose(c);
    }
}

/// Sort button: opens a small menu with the available orders.
fn sort_menu(app: &mut App, ui: &mut Ui, so: Rect) {
    let menu_id = Id::unique("sort-menu");
    let open = egui::Popup::is_id_open(ui.ctx(), menu_id);
    let r = ui.interact(so, Id::unique("sort-btn"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = anim(ui, "sort-h", r.hovered() || open, FAST);
    let a = anim(ui, "sort-on", app.settings.sort != SortMode::Subscription, MED);
    ui.painter().rect_filled(so, 9, mix(mix(SURF, SURF_HI, h), c(0x2A2A32), a));
    ui.painter().rect_stroke(so, 9, Stroke::new(1.0, mix(BORDER, FOCUS, a.max(if open { 1.0 } else { 0.0 }))), StrokeKind::Inside);
    icon(ui, "sort", Rect::from_center_size(so.center(), vec2(16.0, 16.0)), mix(mix(MUTED, TEXT, h), TEXT, a));
    let r = if open { r } else { r.on_hover_text("Сортировка") };
    let mut pick = None;
    egui::Popup::menu(&r)
        .id(menu_id)
        .align(egui::RectAlign::BOTTOM_END)
        .gap(6.0)
        .width(236.0)
        .frame(
            egui::Frame::new()
                .fill(c(0x1C1C21))
                .stroke(Stroke::new(1.0, BORDER_HI))
                .corner_radius(12)
                .inner_margin(6)
                .shadow(egui::Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(140) }),
        )
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let items = [
                (SortMode::Subscription, "list", "Как в подписке", "LTE-обход первым"),
                (SortMode::Ping, "gauge", "По пингу", "быстрые сверху"),
                (SortMode::Name, "az", "По названию", "по алфавиту"),
            ];
            for (m, ic, title, sub) in items {
                let (rect, resp) = ui.allocate_exact_size(vec2(224.0, 44.0), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let hv = anim(ui, ("sm-h", m), resp.hovered(), FAST);
                if hv > 0.0 {
                    ui.painter().rect_filled(rect, 8, SURF_HI.gamma_multiply(hv));
                }
                let on = app.settings.sort == m;
                icon(ui, ic, Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(15.0, 15.0)), if on { TEXT } else { MUTED });
                let x = rect.left() + 40.0;
                text(ui, pos2(x, rect.center().y - 8.0), Align2::LEFT_CENTER, title, semi(13.5), TEXT, 150.0);
                text(ui, pos2(x, rect.center().y + 9.0), Align2::LEFT_CENTER, sub, regular(11.5), FAINT, 150.0);
                check(ui, ("sm", m), on, pos2(rect.right() - 18.0, rect.center().y));
                if resp.clicked() {
                    pick = Some(m);
                }
            }
        });
    if let Some(m) = pick {
        if app.settings.sort != m {
            app.settings.sort = m;
            app.save();
        }
        egui::Popup::close_id(ui.ctx(), menu_id);
    }
}

/// Shared row background: rounded, inset, eased hover + selection.
fn row_bg(ui: &mut Ui, w: f32, h: f32, id: impl Hash + std::fmt::Debug + Clone, active: bool) -> (Rect, Response) {
    let (outer, r) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let rect = outer.shrink2(vec2(8.0, 1.0));
    let hv = anim(ui, ("rh", id.clone()), r.hovered(), FAST);
    let ac = anim(ui, ("ra", id), active, MED);
    let bg = mix(mix(Color32::TRANSPARENT, SURF, hv), SURF_HI, ac);
    if bg.a() > 0 {
        ui.painter().rect_filled(rect, 10, bg);
    }
    (rect.shrink2(vec2(10.0, 0.0)), r.on_hover_cursor(egui::CursorIcon::PointingHand))
}

fn ping_text(app: &App, ui: &Ui, i: usize, right: Pos2) {
    // No fade here: hundreds of results arrive during a ping run and each fade would
    // keep the window repainting at the monitor's refresh rate.
    let a = 1.0;
    match ping_of(app, i) {
        Some(Some(p)) => {
            text(ui, right, Align2::RIGHT_CENTER, &format!("{p} ms"), semi(12.5), ping_color(p).gamma_multiply(a), 70.0);
        }
        _ => {
            text(ui, right, Align2::RIGHT_CENTER, "—", regular(12.5), FAINT.gamma_multiply(a), 40.0);
        }
    }
}

fn check(ui: &Ui, id: impl Hash + std::fmt::Debug, on: bool, center: Pos2) {
    let t = anim(ui, ("ck", id), on, MED);
    if t > 0.0 {
        let s = (12.0 + 4.0 * t).round();
        icon(ui, "check", Rect::from_center_size(center, vec2(s, s)), TEXT.gamma_multiply(t));
    }
}

fn auto_row(app: &App, ui: &mut Ui, w: f32) -> bool {
    let active = app.settings.auto_server;
    let (rect, r) = row_bg(ui, w, 56.0, "auto", active);
    let ir = Rect::from_min_size(pos2(rect.left(), rect.center().y - 13.0), vec2(28.0, 26.0));
    ui.painter().rect_filled(ir, 7, SURF_HI);
    ui.painter().rect_stroke(ir, 7, Stroke::new(1.0, BORDER_HI), StrokeKind::Inside);
    icon(ui, "zap", ir.shrink2(vec2(7.0, 6.0)), TEXT);
    let x = rect.left() + 40.0;
    text(ui, pos2(x, rect.center().y - 9.0), Align2::LEFT_CENTER, "Авто — самый быстрый", semi(14.0), TEXT, rect.right() - x - 28.0);
    let cur = app.auto_now.or_else(|| if app.engine.is_none() { app.by_ping().first().copied() } else { None });
    let sub = match cur.and_then(|i| app.nodes.get(i).map(|n| (i, n))) {
        Some((i, n)) if active => {
            let p = ping_of(app, i).flatten().map(|p| format!(" · {p} ms")).unwrap_or_default();
            let cn = country_name(&n.country).unwrap_or(&n.name);
            format!("{}{cn}{p}", if app.engine.is_some() { "сейчас: " } else { "будет: " })
        }
        _ => "выбирает сервер по задержке и переключает сам".into(),
    };
    text(ui, pos2(x, rect.center().y + 10.0), Align2::LEFT_CENTER, &sub, regular(12.0), FAINT, rect.right() - x - 28.0);
    check(ui, "auto", active, pos2(rect.right() - 8.0, rect.center().y));
    r.clicked()
}

fn group_row(app: &App, ui: &mut Ui, w: f32, g: &Group, open: bool, contains_sel: bool) -> bool {
    let (rect, r) = row_bg(ui, w, 52.0, ("g", g.key.clone()), false);
    let fr = Rect::from_min_size(pos2(rect.left(), rect.center().y - 10.5), vec2(28.0, 21.0));
    if g.code == LTE {
        ui.painter().rect_filled(fr, 4, SURF_HI);
        ui.painter().rect_stroke(fr, 4, Stroke::new(1.0, BORDER_HI), StrokeKind::Inside);
        icon(ui, "signal", Rect::from_center_size(fr.center(), vec2(14.0, 14.0)), GREEN);
    } else {
        flag(ui, &g.code, fr);
    }
    let x = rect.left() + 40.0;
    let nr = text(ui, pos2(x, rect.center().y - 9.0), Align2::LEFT_CENTER, &g.name, semi(14.0), TEXT, rect.width() - 130.0);
    text(ui, pos2(x, rect.center().y + 10.0), Align2::LEFT_CENTER, &plural_servers(g.nodes.len()), regular(12.0), FAINT, 120.0);
    if contains_sel {
        ui.painter().circle_filled(pos2(nr.right() + 10.0, nr.center().y), 3.0, TEXT);
    }
    let t = anim(ui, ("grp-ch", &g.key), open, 0.22);
    chevron(ui, Rect::from_center_size(pos2(rect.right() - 8.0, rect.center().y), vec2(16.0, 16.0)), t, mix(FAINT, MUTED, t));
    let right = pos2(rect.right() - 26.0, rect.center().y);
    if let Some(p) = g.best {
        let a = anim(ui, ("gp", &g.key), true, 0.3);
        text(ui, right, Align2::RIGHT_CENTER, &format!("{p} ms"), semi(12.5), ping_color(p).gamma_multiply(a), 70.0);
    } else if g.nodes.iter().all(|&i| ping_of(app, i) == Some(None)) {
        text(ui, right, Align2::RIGHT_CENTER, "нет ответа", regular(12.0), FAINT, 80.0);
    }
    r.clicked()
}

/// Star left of the ping: always on favorites, on hover for the rest. Click = toggle.
fn star(app: &App, ui: &mut Ui, i: usize, row: Rect, x: f32, fav: &mut Option<usize>) {
    let on = app.nodes.get(i).is_some_and(|n| app.settings.favorites.contains(&n.key()));
    let sr = Rect::from_center_size(pos2(x, row.center().y), vec2(26.0, 26.0));
    let hover_row = ui.rect_contains_pointer(row.expand2(vec2(18.0, 1.0)));
    let r = ui.interact(sr, Id::unique(("star", i, row.top() as i32)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let vis = anim(ui, ("star-v", i), on || hover_row, FAST);
    if vis > 0.01 {
        let tint = if on { AMBER } else if r.hovered() { TEXT } else { FAINT };
        icon(ui, if on { "starfill" } else { "star" }, Rect::from_center_size(sr.center(), vec2(15.0, 15.0)), tint.gamma_multiply(vis));
    }
    let r = r.on_hover_text(if on { "Убрать из избранного" } else { "В избранное" });
    if r.clicked() {
        *fav = Some(i);
    }
}

fn node_row(app: &App, ui: &mut Ui, w: f32, i: usize, active: bool, country: &str, fav: &mut Option<usize>) -> bool {
    let n = &app.nodes[i];
    let (rect, r) = row_bg(ui, w, 52.0, ("n", i), active);
    if is_lte(&n.name) {
        lte_badge(ui, Rect::from_min_size(pos2(rect.left(), rect.center().y - 10.5), vec2(28.0, 21.0)));
    } else {
        flag(ui, &n.country, Rect::from_min_size(pos2(rect.left(), rect.center().y - 10.5), vec2(28.0, 21.0)));
    }
    let x = rect.left() + 40.0;
    let right_pad = if active { 124.0 } else { 102.0 };
    let title = if country.is_empty() || n.name.contains(country) || country == n.country {
        n.name.clone()
    } else {
        format!("{country} · {}", n.name)
    };
    text(ui, pos2(x, rect.center().y - 9.0), Align2::LEFT_CENTER, &title, semi(14.0), TEXT, rect.right() - x - right_pad);
    text(ui, pos2(x, rect.center().y + 10.0), Align2::LEFT_CENTER, &n.proto, regular(12.0), FAINT, 160.0);
    let px = rect.right() - if active { 26.0 } else { 0.0 };
    ping_text(app, ui, i, pos2(px, rect.center().y));
    star(app, ui, i, rect, px - 70.0, fav);
    check(ui, ("n", i), active, pos2(rect.right() - 8.0, rect.center().y));
    r.clicked()
}

/// LTE / whitelist-bypass mark: signal bars on a tinted chip.
fn lte_badge(ui: &Ui, fr: Rect) {
    ui.painter().rect_filled(fr, 4, GREEN.gamma_multiply(0.14));
    ui.painter().rect_stroke(fr, 4, Stroke::new(1.0, GREEN.gamma_multiply(0.35)), StrokeKind::Inside);
    icon(ui, "signal", Rect::from_center_size(fr.center(), vec2(14.0, 14.0)), GREEN);
}

/// Subscription (or favorites) header: name, server count, fold chevron.
#[allow(clippy::too_many_arguments)]
/// Subscription / favorites header. Returns (clicked to fold, trash clicked).
fn section_row(ui: &mut Ui, w: f32, key: &str, title: &str, count: usize, favs: bool, open: bool, err: bool, confirm: bool) -> (bool, bool) {
    let (outer, r) = ui.allocate_exact_size(vec2(w, 34.0), Sense::click());
    let rect = outer.shrink2(vec2(18.0, 0.0));
    let ic = Rect::from_center_size(pos2(rect.left() + 7.0, rect.center().y), vec2(14.0, 14.0));
    // Trash left of the chevron: on hover, or while waiting for the confirming click.
    let tb = Rect::from_center_size(pos2(rect.right() - 30.0, rect.center().y), vec2(26.0, 26.0));
    let tr_resp = (!favs).then(|| ui.interact(tb, Id::unique(("sec-del", key)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand));
    let on_trash = tr_resp.as_ref().is_some_and(|t| t.hovered());
    let r = if on_trash { r } else { r.on_hover_cursor(egui::CursorIcon::PointingHand) };
    let hovered = r.hovered() || on_trash;
    let h = anim(ui, ("sec-h", key), hovered, FAST);
    if favs {
        icon(ui, "starfill", ic, AMBER);
    } else {
        icon(ui, "link", ic, mix(FAINT, MUTED, h));
    }
    let tr = text(ui, pos2(rect.left() + 24.0, rect.center().y), Align2::LEFT_CENTER, &title.to_uppercase(), semi(11.5), mix(MUTED, TEXT, h), rect.width() - 150.0);
    let mut x = tr.right() + 8.0;
    if err {
        icon(ui, "alert", Rect::from_center_size(pos2(x + 6.0, rect.center().y), vec2(13.0, 13.0)), RED);
        x += 18.0;
    }
    text(ui, pos2(x, rect.center().y), Align2::LEFT_CENTER, &count.to_string(), regular(11.5), FAINT, 60.0);
    let t = anim(ui, ("sec-ch", key), open, 0.22);
    chevron(ui, Rect::from_center_size(pos2(rect.right() - 2.0, rect.center().y), vec2(14.0, 14.0)), t, mix(FAINT, MUTED, h));
    let mut line_end = rect.right() - 18.0;
    let mut del = false;
    if let Some(tresp) = tr_resp {
        let show = anim(ui, ("sec-del-v", key), hovered || confirm, FAST);
        let th = anim(ui, ("sec-del-h", key), on_trash, FAST);
        if show > 0.01 {
            line_end = tb.left() - 6.0 - if confirm { 64.0 } else { 0.0 };
            if confirm {
                let lr = Rect::from_min_max(pos2(tb.left() - 66.0, tb.top()), pos2(tb.right(), tb.bottom()));
                ui.painter().rect_filled(lr, 8, c(0x3A1F22).gamma_multiply(show));
                text(ui, pos2(tb.left() - 58.0, tb.center().y), Align2::LEFT_CENTER, "Удалить?", semi(11.5), RED.gamma_multiply(show), 64.0);
            } else if th > 0.0 {
                ui.painter().rect_filled(tb, 8, SURF_HI.gamma_multiply(th));
            }
            icon(ui, "trash", Rect::from_center_size(tb.center(), vec2(14.0, 14.0)), mix(FAINT, RED, th.max(confirm as u8 as f32)).gamma_multiply(show));
        }
        let tresp = tresp.on_hover_text(if confirm { "Нажмите ещё раз, чтобы удалить" } else { "Удалить подписку" });
        del = tresp.clicked();
    }
    if line_end > x + 26.0 {
        ui.painter().hline((x + 26.0)..=line_end, rect.center().y, Stroke::new(1.0, BORDER.gamma_multiply(0.7)));
    }
    (r.clicked() && !del && !on_trash, del)
}

/// "+ Добавить подписку" under the list: pastes from the clipboard right away, otherwise opens a field.
fn add_sub_row(app: &mut App, ui: &mut Ui, w: f32) {
    let open = anim(ui, "add-sub-open", app.add_open, MED);
    let (outer, r) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
    let rect = outer.shrink2(vec2(14.0, 2.0));
    let h = anim(ui, "add-sub-h", r.hovered(), FAST);
    let press = anim(ui, "add-sub-p", r.is_pointer_button_down_on(), FAST);
    let br = rect.shrink(press * 1.5);
    ui.painter().rect_filled(br, 10, SURF.gamma_multiply(h));
    // Dashed-looking border: solid but faint, brighter on hover.
    ui.painter().rect_stroke(br, 10, Stroke::new(1.0, mix(BORDER, BORDER_HI, h)), StrokeKind::Inside);
    let cx = br.left() + 22.0;
    let ang = open * std::f32::consts::FRAC_PI_4;
    // Plus that turns into an x while the field is open.
    let p = ui.painter();
    let col = mix(MUTED, TEXT, h);
    for k in 0..2 {
        let a = ang + k as f32 * std::f32::consts::FRAC_PI_2;
        let d = vec2(a.cos(), a.sin()) * 6.0;
        p.line_segment([pos2(cx, br.center().y) - d, pos2(cx, br.center().y) + d], Stroke::new(1.6, col));
    }
    text(ui, pos2(cx + 18.0, br.center().y), Align2::LEFT_CENTER, "Добавить подписку", semi(13.0), col, br.width() - 140.0);
    text(ui, pos2(br.right() - 12.0, br.center().y), Align2::RIGHT_CENTER, "Ctrl+V", regular(11.5), FAINT, 80.0);
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Ссылка из буфера добавится сразу");
    if r.clicked() {
        if app.add_open {
            app.add_open = false;
        } else {
            match crate::clipboard_text().filter(|t| crate::looks_like_sub(t)) {
                Some(t) => {
                    app.paste_sub(&t);
                }
                None => {
                    app.add_open = true;
                    app.add_buf.clear();
                    ui.ctx().memory_mut(|m| m.request_focus(Id::unique(("field", "add-sub"))));
                }
            }
        }
    }
    if open > 0.01 {
        let (area, _) = ui.allocate_exact_size(vec2(w, 46.0 * open), Sense::hover());
        let mut cu = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(area.min, vec2(w, 46.0))));
        cu.set_clip_rect(area.intersect(ui.clip_rect()));
        cu.set_opacity(open);
        let fr = Rect::from_min_size(pos2(area.left() + 14.0, area.top() + 4.0), vec2(w - 28.0 - 96.0, 36.0));
        let committed = field(&mut cu, "add-sub", &mut app.add_buf, "https://…", fr);
        let enter = committed && cu.input(|i| i.key_pressed(Key::Enter));
        let bb = Rect::from_min_size(pos2(fr.right() + 8.0, fr.top()), vec2(88.0, 36.0));
        if (small_button(&mut cu, "add-sub-go", bb, "Добавить").clicked() || enter) && app.paste_sub(&app.add_buf.clone()) {
            app.add_open = false;
            app.add_buf.clear();
        }
    }
}

fn child_row(app: &App, ui: &mut Ui, w: f32, i: usize, active: bool, fav: &mut Option<usize>) -> bool {
    let n = &app.nodes[i];
    let (rect, r) = row_bg(ui, w, 40.0, ("c", i), active);
    let x = rect.left() + 40.0;
    ui.painter().circle_filled(pos2(rect.left() + 14.0, rect.center().y), 2.0, BORDER_HI);
    let right_pad = if active { 124.0 } else { 102.0 };
    let avail = rect.right() - x - right_pad;
    let nr = text(ui, pos2(x, rect.center().y), Align2::LEFT_CENTER, &n.name, regular(13.5), TEXT, (avail - 80.0).max(60.0));
    if nr.right() + 90.0 < rect.right() - right_pad {
        text(ui, pos2(nr.right() + 8.0, rect.center().y), Align2::LEFT_CENTER, &n.proto, regular(12.0), FAINT, 80.0);
    }
    let px = rect.right() - if active { 26.0 } else { 0.0 };
    ping_text(app, ui, i, pos2(px, rect.center().y));
    star(app, ui, i, rect, px - 70.0, fav);
    check(ui, ("c", i), active, pos2(rect.right() - 8.0, rect.center().y));
    r.clicked()
}

// ---------- connection panel ----------

struct Look {
    label: String,
    color: Color32,
    title: String,
    country: String,
    meta: String,
    is_auto_pick: bool,
}

fn status_color(app: &App, ui: &Ui) -> Color32 {
    let on = anim(ui, "st-on", matches!(app.status, Status::On { .. }), MED);
    let cn = anim(ui, "st-cn", matches!(app.status, Status::Connecting), MED);
    let er = anim(ui, "st-er", matches!(app.status, Status::Error(_)), MED);
    mix(mix(mix(MUTED, AMBER, cn), GREEN, on), RED, er)
}

fn look(app: &App, ui: &Ui) -> Look {
    let label = match &app.status {
        Status::On { since, .. } => format!("ЗАЩИЩЕНО  ·  {}", fmt_dur(since.elapsed().as_secs())),
        Status::Connecting => "ПОДКЛЮЧЕНИЕ…".to_string(),
        Status::Off => "НЕ ПОДКЛЮЧЕНО".to_string(),
        Status::Error(_) => "ОШИБКА".to_string(),
    };
    let mode = match &app.status {
        Status::On { mode, .. } => *mode,
        _ => app.resolve_mode(),
    };
    let (title, country, meta, is_auto_pick) = match app.current_index().and_then(|i| app.nodes.get(i).map(|n| (i, n))) {
        Some((i, n)) => {
            let mut parts = vec![n.proto.clone()];
            if let Some(p) = ping_of(app, i).flatten() {
                parts.push(format!("{p} ms"));
            }
            parts.push(mode_label(mode).to_string());
            if app.settings.auto_server {
                parts.push("автовыбор".into());
            }
            let title = match country_name(&n.country) {
                Some(cn) if !n.name.contains(cn) => format!("{cn} · {}", n.name),
                _ => n.name.clone(),
            };
            (title, n.country.clone(), parts.join("  ·  "), false)
        }
        None if app.nodes.is_empty() && app.fetching => ("Загрузка серверов…".into(), String::new(), String::new(), false),
        None if app.nodes.is_empty() => ("Нет серверов".into(), String::new(), app.sub_error.clone().unwrap_or_default(), false),
        None => ("Самый быстрый".into(), String::new(), format!("{}  ·  автовыбор", mode_label(mode)), true),
    };
    Look { label, color: status_color(app, ui), title, country, meta, is_auto_pick }
}

fn status_line(app: &App, ui: &Ui, pos: Pos2, lk: &Look, w: f32) {
    let col = lk.color;
    let d = pos2(pos.x + 4.0, pos.y);
    match app.status {
        Status::Connecting => {
            let a = 0.55 + 0.45 * (time(ui) * 5.0).sin();
            ui.painter().circle_filled(d, 4.0, col.gamma_multiply(a));
        }
        Status::On { .. } => {
            ui.painter().circle_filled(d, 8.0, col.gamma_multiply(0.18));
            ui.painter().circle_filled(d, 4.0, col);
        }
        _ => {
            ui.painter().circle_filled(d, 4.0, col);
        }
    }
    text(ui, pos2(pos.x + 16.0, pos.y), Align2::LEFT_CENTER, &lk.label, semi(11.5), col, w - 16.0);
}

fn connect_button(app: &mut App, ui: &mut Ui, rect: Rect) {
    let r = ui.interact(rect, Id::unique("connect"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let active = matches!(app.status, Status::On { .. } | Status::Connecting);
    let on = anim(ui, "cb-on", active, MED);
    let h = anim(ui, "cb-h", r.hovered(), FAST);
    let press = anim(ui, "cb-p", r.is_pointer_button_down_on(), 0.08);
    let rect = rect.shrink(press * 1.5);
    let p = ui.painter();
    let off_bg = mix(LIGHT, Color32::WHITE, h);
    let on_bg = mix(SURF_HI, c(0x222228), h);
    p.rect_filled(rect, 12, mix(off_bg, on_bg, on));
    p.rect_stroke(rect, 12, Stroke::new(1.0, BORDER_HI.gamma_multiply(on)), StrokeKind::Inside);
    if matches!(app.status, Status::Connecting) {
        // Indeterminate progress sweeping along the bottom edge.
        let t = (time(ui) * 0.9).fract();
        let seg = rect.width() * 0.3;
        let x0 = rect.left() - seg + (rect.width() + seg) * t;
        let bar = Rect::from_min_max(pos2(x0, rect.bottom() - 2.0), pos2(x0 + seg, rect.bottom()));
        ui.painter_at(rect.shrink2(vec2(8.0, 0.0))).rect_filled(bar, 1, AMBER);
    }
    let fg = mix(BG, TEXT, on);
    let label = match app.status {
        Status::On { .. } => "Отключить",
        Status::Connecting => "Отменить",
        _ => "Подключить",
    };
    let font = semi(15.0);
    let lw = ui.painter().layout_no_wrap(label.into(), font.clone(), fg).size().x;
    let x = rect.center().x - (lw + 28.0) / 2.0;
    icon(ui, "power", Rect::from_center_size(pos2(x + 9.0, rect.center().y), vec2(18.0, 18.0)), fg);
    text(ui, pos2(x + 28.0, rect.center().y), Align2::LEFT_CENTER, label, font, fg, rect.width());
    if r.clicked() {
        app.toggle();
    }
}

fn stat_tile(ui: &Ui, rect: Rect, icon_name: &str, label: &str, value: u64, live: f32) {
    let p = ui.painter();
    p.rect_filled(rect, 12, SURF);
    p.rect_stroke(rect, 12, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    let l = rect.left() + 16.0;
    icon(ui, icon_name, Rect::from_min_size(pos2(l, rect.top() + 14.0), vec2(14.0, 14.0)), MUTED);
    text(ui, pos2(l + 20.0, rect.top() + 21.0), Align2::LEFT_CENTER, label, regular(12.0), MUTED, 100.0);
    let (v, unit) = fmt_speed(value);
    let col = mix(FAINT, TEXT, live);
    let vr = text(ui, pos2(l, rect.bottom() - 20.0), Align2::LEFT_CENTER, &v, semi(20.0), col, 120.0);
    text(ui, pos2(vr.right() + 5.0, rect.bottom() - 18.0), Align2::LEFT_CENTER, unit, regular(12.0), MUTED, 60.0);
}

/// "Обновить до vX" pill left of the gear, shown once a verified update is downloaded.
fn update_button(app: &mut App, ui: &mut Ui, right: f32, cy: f32) {
    // Called every frame (also without an update) so the pill can fade/slide in when one appears.
    let show = anim(ui, "update-show", app.upd.latest().is_some(), 0.35);
    let Some(l) = app.upd.latest().cloned() else { return };
    let cur = env!("CARGO_PKG_VERSION");
    let (label, ico, fill, ink) = match &app.upd {
        crate::Upd::Downloading(_, p) => {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
            (format!("Загрузка {}%", p.load(std::sync::atomic::Ordering::Relaxed) / 10), "down", SURF_HI, TEXT)
        }
        crate::Upd::Ready(..) => ("Установить v".to_string() + &l.version, "check", LIGHT, BG),
        crate::Upd::Failed(..) => ("Ошибка обновления".to_string(), "alert", c(0x3A1F22), RED),
        _ => (format!("Обновление {cur} → {}", l.version), "down", LIGHT, BG),
    };
    let w = 40.0 + label.chars().count() as f32 * 7.2;
    let ease = 1.0 - (1.0 - show).powi(3);
    let full = Rect::from_min_max(pos2(right - w, cy - 15.0), pos2(right, cy + 15.0));
    let r = ui.interact(full, Id::unique("update-btn"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = anim(ui, "update-btn-h", r.hovered() || app.upd_open, FAST);
    let press = anim(ui, "update-btn-p", r.is_pointer_button_down_on(), FAST);
    let rect = full.translate(vec2((1.0 - ease) * 24.0, -h * 1.0)).shrink(press * 1.5);
    let p = ui.painter().clone();
    let alpha = ease;
    // Soft breathing halo while a new version waits, so it catches the eye.
    if matches!(app.upd, crate::Upd::Available(_)) && !app.upd_open {
        let t = ui.input(|i| i.time) as f32;
        let b = (t * 1.6).sin() * 0.5 + 0.5;
        p.rect_stroke(rect.expand(1.5 + b * 2.5), 18, Stroke::new(1.5, LIGHT.gamma_multiply(0.22 * (1.0 - b) * alpha)), StrokeKind::Outside);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
    }
    if show < 1.0 {
        ui.ctx().request_repaint();
    }
    p.rect_filled(rect, 15, mix(fill, if ink == BG { Color32::WHITE } else { SURF_HI }, h * 0.6).gamma_multiply(alpha));
    if let crate::Upd::Downloading(_, pr) = &app.upd {
        let f = pr.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0;
        let fr = Rect::from_min_max(rect.min, pos2(rect.left() + rect.width() * f, rect.bottom()));
        p.with_clip_rect(fr.intersect(p.clip_rect())).rect_filled(rect, 15, GREEN.gamma_multiply(0.22 * alpha));
    }
    // The arrow nudges down on hover: "скачать".
    let nudge = if ico == "down" { h * 2.0 } else { 0.0 };
    icon(ui, ico, Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y + nudge), vec2(14.0, 14.0)), ink.gamma_multiply(alpha));
    text(ui, pos2(rect.left() + 32.0, rect.center().y), Align2::LEFT_CENTER, &label, semi(13.0), ink.gamma_multiply(alpha), w - 36.0);
    let r = if app.upd_open { r } else { r.on_hover_text("Что нового и установка") };
    if r.clicked() {
        app.upd_open = !app.upd_open;
    }
    if app.upd_open {
        update_popup(app, ui, full, &l, cur);
    }
}

/// Changelog + progress + errors of the self-update, under the top pill.
fn update_popup(app: &mut App, ui: &mut Ui, anchor: Rect, l: &crate::update::Latest, cur: &str) {
    let w = 340.0;
    let pos = pos2((anchor.right() - w).max(8.0), anchor.bottom() + 8.0);
    let area = egui::Area::new(Id::unique("upd-pop")).order(egui::Order::Foreground).fixed_pos(pos);
    let resp = area.show(ui.ctx(), |ui| {
        egui::Frame::new()
            .fill(c(0x1C1C21))
            .stroke(Stroke::new(1.0, BORDER_HI))
            .corner_radius(14)
            .inner_margin(16)
            .shadow(egui::Shadow { offset: [0, 12], blur: 32, spread: 0, color: Color32::from_black_alpha(150) })
            .show(ui, |ui| {
                ui.set_width(w - 32.0);
                let (r, _) = ui.allocate_exact_size(vec2(w - 32.0, 22.0), Sense::hover());
                text(ui, r.left_center(), Align2::LEFT_CENTER, &format!("Pulse {}", l.version), bold(16.0), TEXT, 200.0);
                text(ui, r.right_center(), Align2::RIGHT_CENTER, &format!("сейчас {cur}"), regular(12.0), FAINT, 120.0);
                ui.add_space(10.0);
                let (r, _) = ui.allocate_exact_size(vec2(w - 32.0, 14.0), Sense::hover());
                text(ui, r.left_center(), Align2::LEFT_CENTER, "ЧТО НОВОГО", semi(10.5), FAINT, 200.0);
                ui.add_space(4.0);
                egui::ScrollArea::vertical().max_height(200.0).id_salt("upd-notes").show(ui, |ui| {
                    let notes = if l.notes.is_empty() { "Исправления и улучшения." } else { l.notes.as_str() };
                    for line in notes.lines().map(str::trim).filter(|x| !x.is_empty()) {
                        let (head, body) = match line.strip_prefix('#') {
                            Some(h) => (true, h.trim_start_matches('#').trim().to_string()),
                            None => (false, match line.strip_prefix("- ").or(line.strip_prefix("* ")) {
                                Some(b) => format!("•  {b}"),
                                None => line.to_string(),
                            }),
                        };
                        let body = body.replace("**", "").replace('`', "");
                        if head {
                            ui.add_space(4.0);
                            para(ui, &body, semi(13.0), TEXT, 2);
                        } else {
                            para(ui, &body, regular(12.5), MUTED, 6);
                        }
                        ui.add_space(3.0);
                    }
                });
                ui.add_space(12.0);
                match &app.upd {
                    crate::Upd::Downloading(_, p) => {
                        let f = p.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0;
                        let (r, _) = ui.allocate_exact_size(vec2(w - 32.0, 6.0), Sense::hover());
                        ui.painter().rect_filled(r, 3, SURF_HI);
                        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(r.width() * f, 6.0)), 3, GREEN);
                        ui.add_space(6.0);
                        para(ui, &format!("Скачивается… {}%  · подпись проверится перед установкой", (f * 100.0) as u32), regular(12.0), FAINT, 2);
                    }
                    crate::Upd::Ready(..) => {
                        let (r, _) = ui.allocate_exact_size(vec2(w - 32.0, 38.0), Sense::hover());
                        if plain_button(ui, "upd-apply", r, "Перезапустить и установить", true).clicked() {
                            app.apply_update();
                        }
                        ui.add_space(6.0);
                        para(ui, "Окно откроется на том же месте, VPN переподключится сам.", regular(12.0), FAINT, 2);
                    }
                    other => {
                        if let crate::Upd::Failed(_, e) = other {
                            para(ui, e, regular(12.5), RED, 4);
                            ui.add_space(8.0);
                        }
                        let (r, _) = ui.allocate_exact_size(vec2(w - 32.0, 38.0), Sense::hover());
                        let label = if matches!(other, crate::Upd::Failed(..)) { "Повторить" } else { "Скачать" };
                        if plain_button(ui, "upd-get", r, label, true).clicked() {
                            app.download_update();
                        }
                    }
                }
            });
    });
    // Click anywhere else closes it.
    let outside = ui.input(|i| i.pointer.any_click())
        && !resp.response.hovered()
        && !ui.input(|i| i.pointer.interact_pos().is_some_and(|p| anchor.contains(p)));
    if outside || ui.input(|i| i.key_pressed(Key::Escape)) {
        app.upd_open = false;
    }
}

fn connection_panel(app: &mut App, ui: &mut Ui, rect: Rect) {
    let top_btn = Rect::from_center_size(pos2(rect.right() - CTRL_W - 17.0, rect.top() + TITLE_H / 2.0), vec2(34.0, 34.0));
    if gear_button(ui, "settings", top_btn).clicked() {
        app.open_settings();
    }
    update_button(app, ui, top_btn.left() - 8.0, top_btn.center().y);

    let lk = look(app, ui);
    let cw = (rect.width() - 80.0).clamp(280.0, 440.0);
    let left = rect.center().x - cw / 2.0;
    let block_h = 300.0;
    let sub_h = if app.info.is_some() { 130.0 } else { 0.0 };
    let mut y = rect.top() + ((rect.height() - sub_h - block_h) / 2.0).max(TITLE_H + 8.0);

    let tone = match app.status {
        Status::On { .. } => GREEN,
        Status::Connecting => AMBER,
        Status::Error(_) => RED,
        Status::Off => Color32::WHITE,
    };
    let tone = anim_color(ui, "glow-tone", tone);
    let lit = anim(ui, "glow-lit", matches!(app.status, Status::On { .. } | Status::Connecting), 0.6);
    let breathe = if matches!(app.status, Status::Connecting) { 0.7 + 0.3 * (time(ui) * 3.0).sin() } else { 1.0 };
    glow(ui, pos2(rect.center().x, y + 120.0), cw * 1.05, tone.gamma_multiply((0.04 + 0.08 * lit) * breathe));

    status_line(app, ui, pos2(left, y + 8.0), &lk, cw);
    y += 30.0;
    let mut x = left;
    if !lk.country.is_empty() {
        flag(ui, &lk.country, Rect::from_min_size(pos2(x, y + 3.0), vec2(36.0, 27.0)));
        x += 50.0;
    } else if lk.is_auto_pick {
        icon(ui, "zap", Rect::from_min_size(pos2(x, y + 3.0), vec2(28.0, 28.0)), TEXT);
        x += 42.0;
    }
    text(ui, pos2(x, y + 17.0), Align2::LEFT_CENTER, &lk.title, bold(28.0), TEXT, left + cw - x);
    y += 44.0;
    text(ui, pos2(left, y + 9.0), Align2::LEFT_CENTER, &lk.meta, regular(13.5), MUTED, cw);
    y += 40.0;

    connect_button(app, ui, Rect::from_min_size(pos2(left, y), vec2(cw, 54.0)));
    y += 54.0 + 16.0;

    let live = anim(ui, "live", matches!(app.status, Status::On { .. }), MED);
    let tw = (cw - 12.0) / 2.0;
    stat_tile(ui, Rect::from_min_size(pos2(left, y), vec2(tw, 72.0)), "down", "Загрузка", app.down.load(Ordering::Relaxed), live);
    stat_tile(ui, Rect::from_min_size(pos2(left + tw + 12.0, y), vec2(tw, 72.0)), "up", "Отдача", app.up.load(Ordering::Relaxed), live);
    y += 72.0;

    if let Status::Error(e) = &app.status {
        let e = e.clone();
        let mut eu = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(left, y + 16.0), vec2(cw, 40.0))));
        para(&mut eu, &e, regular(12.5), RED, 2);
    } else if let Some((n, _)) = &app.notice {
        let n = n.clone();
        let mut eu = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(left, y + 16.0), vec2(cw, 40.0))));
        para(&mut eu, &n, regular(12.5), AMBER, 2);
    }

    if let Some(info) = &app.info {
        let card = Rect::from_min_size(pos2(left, rect.bottom() - 24.0 - 96.0), vec2(cw, 96.0));
        sub_card(ui, card, info, app.fetching);
    }
}

fn sub_card(ui: &Ui, card: Rect, info: &pulse_core::SubInfo, fetching: bool) {
    let p = ui.painter();
    p.rect_stroke(card, 12, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    let l = card.left() + 16.0;
    let r = card.right() - 16.0;
    let y1 = card.top() + 22.0;
    icon(ui, "link", Rect::from_center_size(pos2(l + 7.0, y1), vec2(14.0, 14.0)), MUTED);
    let title = if info.title.is_empty() { "Подписка" } else { &info.title };
    let tr = text(ui, pos2(l + 22.0, y1), Align2::LEFT_CENTER, title, semi(13.5), TEXT, card.width() * 0.5);
    if fetching {
        spinner(ui, pos2(tr.right() + 14.0, y1), 5.0, FAINT);
    }
    if info.expire > 0 {
        text(ui, pos2(r, y1), Align2::RIGHT_CENTER, &format!("до {}", fmt_date(info.expire)), regular(12.5), MUTED, 140.0);
    }
    let y2 = y1 + 26.0;
    let used = if info.total > 0 {
        format!("{} из {}", fmt_bytes(info.used), fmt_bytes(info.total))
    } else {
        format!("{} использовано · без лимита", fmt_bytes(info.used))
    };
    text(ui, pos2(l, y2), Align2::LEFT_CENTER, &used, regular(12.5), MUTED, card.width() - 32.0);
    if info.total > 0 {
        let frac = (info.used as f32 / info.total as f32).clamp(0.0, 1.0);
        let track = Rect::from_min_max(pos2(l, y2 + 14.0), pos2(r, y2 + 17.0));
        p.rect_filled(track, 2, BORDER);
        let fill = Rect::from_min_max(track.min, pos2(track.left() + track.width() * frac, track.bottom()));
        p.rect_filled(fill, 2, if frac > 0.9 { RED } else { TEXT });
    }
    let note = if !info.info_text.is_empty() { &info.info_text } else { &info.announce };
    if let Some(line) = note.lines().next().filter(|l| !l.trim().is_empty()) {
        let y3 = card.bottom() - 18.0;
        p.circle_filled(pos2(l + 3.0, y3), 2.5, AMBER);
        text(ui, pos2(l + 12.0, y3), Align2::LEFT_CENTER, line, regular(12.0), MUTED, card.width() - 44.0);
    }
}

/// Narrow window: header + status + button above the list.
fn compact_panel(app: &mut App, ui: &mut Ui) {
    let w = ui.available_width();
    let pad = 18.0;
    let (hr, _) = ui.allocate_exact_size(vec2(w, TITLE_H), Sense::hover());
    icon(ui, "logo", Rect::from_min_size(pos2(hr.left() + pad, hr.center().y - 11.0), vec2(22.0, 22.0)), Color32::WHITE);
    text(ui, pos2(hr.left() + pad + 32.0, hr.center().y), Align2::LEFT_CENTER, "pulse", bold(17.0), TEXT, 100.0);
    if app.fetching {
        spinner(ui, pos2(hr.right() - CTRL_W - 50.0, hr.center().y), 6.0, FAINT);
    }
    let sb = Rect::from_center_size(pos2(hr.right() - CTRL_W - 17.0, hr.center().y), vec2(34.0, 34.0));
    if gear_button(ui, "settings-n", sb).clicked() {
        app.open_settings();
    }
    update_button(app, ui, sb.left() - 8.0, sb.center().y);
    let lk = look(app, ui);
    let cw = w - pad * 2.0;
    let (r, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
    status_line(app, ui, pos2(r.left() + pad, r.center().y), &lk, cw);
    ui.add_space(6.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, 32.0), Sense::hover());
    let mut x = r.left() + pad;
    if !lk.country.is_empty() {
        flag(ui, &lk.country, Rect::from_min_size(pos2(x, r.center().y - 10.5), vec2(28.0, 21.0)));
        x += 38.0;
    }
    text(ui, pos2(x, r.center().y), Align2::LEFT_CENTER, &lk.title, bold(22.0), TEXT, r.right() - pad - x);
    let (r, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
    text(ui, pos2(r.left() + pad, r.center().y), Align2::LEFT_CENTER, &lk.meta, regular(13.0), MUTED, cw);
    if let Status::Error(e) = &app.status {
        ui.add_space(4.0);
        let (r, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
        text(ui, pos2(r.left() + pad, r.center().y), Align2::LEFT_CENTER, e.lines().next().unwrap_or(""), regular(12.0), RED, cw);
    } else if let Some((n, _)) = &app.notice {
        ui.add_space(4.0);
        let (r, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
        text(ui, pos2(r.left() + pad, r.center().y), Align2::LEFT_CENTER, n, regular(12.0), AMBER, cw);
    }
    ui.add_space(14.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, 50.0), Sense::hover());
    connect_button(app, ui, r.shrink2(vec2(pad, 0.0)));
    ui.add_space(16.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0, BORDER);
    ui.add_space(12.0);
}

// ---------- settings ----------

fn section_title(ui: &mut Ui, s: &str) {
    ui.add_space(26.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
    text(ui, r.left_center(), Align2::LEFT_CENTER, s, semi(11.5), FAINT, r.width());
    ui.add_space(10.0);
}

fn toggle_row(ui: &mut Ui, id: &str, title: &str, hint: &str, v: &mut bool) -> bool {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
    text(ui, pos2(r.left(), r.center().y - 9.0), Align2::LEFT_CENTER, title, regular(14.0), TEXT, r.width() - 56.0);
    text(ui, pos2(r.left(), r.center().y + 10.0), Align2::LEFT_CENTER, hint, regular(12.0), FAINT, r.width() - 56.0);
    let tr = Rect::from_min_size(pos2(r.right() - 36.0, r.center().y - 10.0), vec2(36.0, 20.0));
    toggle(ui, id, tr, v)
}

/// Segmented control with a sliding thumb. `cur == None` → nothing highlighted.
/// Returns the clicked option when it differs from `cur`.
fn seg(ui: &mut Ui, id: &str, labels: &[&str], cur: Option<usize>, h: f32) -> Option<usize> {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    ui.painter().rect_filled(r, 10, SURF);
    ui.painter().rect_stroke(r, 10, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    let n = labels.len().max(1);
    let seg_w = (r.width() - 6.0) / n as f32;
    let vis = anim(ui, ("seg-v", id), cur.is_some(), FAST);
    let x = anim_value(ui, ("seg-x", id), cur.unwrap_or(0) as f32, MED);
    if vis > 0.0 {
        let thumb = Rect::from_min_size(pos2(r.left() + 3.0 + seg_w * x, r.top() + 3.0), vec2(seg_w, r.height() - 6.0));
        ui.painter().rect_filled(thumb, 8, c(0x26262C).gamma_multiply(vis));
    }
    let mut out = None;
    for (k, label) in labels.iter().enumerate() {
        let sr = Rect::from_min_size(pos2(r.left() + 3.0 + seg_w * k as f32, r.top() + 3.0), vec2(seg_w, r.height() - 6.0));
        let resp = ui.interact(sr, Id::unique(("seg", id, k)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let on = (1.0 - (x - k as f32).abs().min(1.0)) * vis;
        let hv = anim(ui, ("seg-h", id, k), resp.hovered(), FAST);
        let font = if h < 38.0 { semi(12.5) } else { semi(13.0) };
        text(ui, sr.center(), Align2::CENTER_CENTER, label, font, mix(mix(MUTED, c(0xC8C8CE), hv), TEXT, on), sr.width() - 4.0);
        if resp.clicked() && cur != Some(k) {
            out = Some(k);
        }
    }
    out
}

/// Small framed single-line input. Returns true when the user committed it (Enter / focus lost).
fn field(ui: &mut Ui, id: &str, buf: &mut String, hint: &str, rect: Rect) -> bool {
    let fid = Id::unique(("field", id));
    let f = anim(ui, ("field-f", id), ui.memory(|m| m.has_focus(fid)), FAST);
    ui.painter().rect_filled(rect, 10, SURF);
    ui.painter().rect_stroke(rect, 10, Stroke::new(1.0, mix(BORDER, FOCUS, f)), StrokeKind::Inside);
    let er = rect.shrink2(vec2(12.0, 0.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(er).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let out = child.add(
        egui::TextEdit::singleline(buf)
            .id(fid)
            .frame(egui::Frame::NONE)
            .hint_text(egui::RichText::new(hint).color(FAINT))
            .font(regular(13.5))
            .desired_width(er.width()),
    );
    out.lost_focus()
}

fn small_button(ui: &mut Ui, id: &str, rect: Rect, label: &str) -> Response {
    let r = ui.interact(rect, Id::unique(("sb", id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = anim(ui, ("sb-h", id), r.hovered() || r.is_pointer_button_down_on(), FAST);
    ui.painter().rect_filled(rect, 10, mix(SURF_HI, c(0x26262C), h));
    ui.painter().rect_stroke(rect, 10, Stroke::new(1.0, BORDER_HI), StrokeKind::Inside);
    text(ui, rect.center(), Align2::CENTER_CENTER, label, semi(13.0), mix(c(0xC8C8CE), TEXT, h), rect.width() - 8.0);
    r
}

fn row_label(ui: &mut Ui, title: &str, hint: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
    text(ui, pos2(r.left(), r.top() + 11.0), Align2::LEFT_CENTER, title, regular(14.0), TEXT, r.width());
    text(ui, pos2(r.left(), r.top() + 30.0), Align2::LEFT_CENTER, hint, regular(12.0), FAINT, r.width());
    ui.add_space(4.0);
}

fn settings_panel(app: &mut App, ui: &mut Ui, wide: bool) {
    let rect = ui.max_rect();
    let (hr, _) = ui.allocate_exact_size(vec2(rect.width(), TITLE_H), Sense::hover());
    let pad = if wide { 40.0 } else { 18.0 };
    let appear = anim(ui, "settings-open", app.screen == Screen::Settings, MED);
    let bx = if wide { hr.left() + pad - 9.0 } else { hr.left() + 10.0 };
    let b = Rect::from_min_size(pos2(bx, hr.center().y - 17.0), vec2(34.0, 34.0));
    if back_button(ui, "back-settings", b, appear).clicked() {
        app.screen = Screen::Main;
    }
    let font = if wide { bold(18.0) } else { semi(16.0) };
    text(ui, pos2(b.right() + 8.0, hr.center().y), Align2::LEFT_CENTER, "Настройки", font, TEXT, 300.0);

    // Tab bar stays put; only the page below scrolls.
    let tab_id = settings_tab_id();
    let tab = ui.data(|d| d.get_temp::<usize>(tab_id)).unwrap_or(0);
    let cw = (rect.width() - pad * 2.0).min(600.0);
    let (bar, _) = ui.allocate_exact_size(vec2(rect.width(), 46.0), Sense::hover());
    let mut bar_ui = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(bar.left() + pad, bar.top() + 2.0), vec2(cw, 38.0))));
    if let Some(k) = seg(&mut bar_ui, "settings-tabs", &SETTINGS_TABS, Some(tab), 38.0) {
        // Read the time first: `ui.input` inside `data_mut` re-locks the context and deadlocks.
        let now = ui.input(|i| i.time);
        ui.data_mut(|d| {
            d.insert_temp(tab_id, k);
            d.insert_temp(tab_id.with("t"), now);
        });
    }
    let since = ui.input(|i| i.time) - ui.data(|d| d.get_temp::<f64>(tab_id.with("t"))).unwrap_or(-10.0);
    let fade = egui::emath::easing::cubic_out((since as f32 / 0.22).clamp(0.0, 1.0));
    if fade < 1.0 {
        ui.ctx().request_repaint_after(crate::FRAME);
    }

    egui::ScrollArea::vertical().id_salt(("settings", wide, tab)).auto_shrink(false).show(ui, |ui| {
        ui.set_opacity(fade);
        ui.add_space((1.0 - fade) * 10.0);
        ui.horizontal(|ui| {
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_width(cw);
                ui.add_space(-12.0);
                match tab {
                    0 => settings_general(app, ui),
                    1 => {
                        net::routing(app, ui);
                        net::apps(app, ui);
                    }
                    2 => {
                        net::dns(app, ui);
                        net::connection(app, ui);
                        net::ping(app, ui);
                    }
                    _ => settings_account(app, ui),
                }
                ui.add_space(28.0);
            });
        });
    });
    saved_toast(app, ui, rect);
}

/// "Изменения применены": a second after the last change, for two seconds.
fn saved_toast(app: &App, ui: &mut Ui, rect: Rect) {
    let Some(t) = app.saved_at.get() else { return };
    let e = t.elapsed().as_secs_f32();
    if e > 3.4 {
        return;
    }
    ui.ctx().request_repaint_after(if e < 1.0 { std::time::Duration::from_secs_f32(1.0 - e) } else { crate::FRAME });
    let a = ((e - 1.0) / 0.2).clamp(0.0, 1.0) * ((3.4 - e) / 0.3).clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let applying = app.engine.is_some() && crate::net_key(&app.settings) != app.applied_net;
    let label = if applying { "Применяем…" } else { "Изменения применены" };
    let w = 58.0 + label.chars().count() as f32 * 7.4;
    let cp = pos2(rect.center().x, rect.bottom() - 40.0 + (1.0 - a) * 10.0);
    let r = Rect::from_center_size(cp, vec2(w, 36.0));
    let p = ui.painter();
    p.rect_filled(r.translate(vec2(0.0, 4.0)), 18, Color32::from_black_alpha((90.0 * a) as u8));
    p.rect_filled(r, 18, c(0x1F2A23).gamma_multiply(a));
    p.rect_stroke(r, 18, Stroke::new(1.0, GREEN.gamma_multiply(0.45 * a)), StrokeKind::Inside);
    icon(ui, "check", Rect::from_center_size(pos2(r.left() + 22.0, cp.y), vec2(15.0, 15.0)), GREEN.gamma_multiply(a));
    text(ui, pos2(r.left() + 38.0, cp.y), Align2::LEFT_CENTER, label, semi(13.0), TEXT.gamma_multiply(a), w);
}

fn settings_tab_id() -> Id {
    Id::unique("settings-tab")
}

pub fn set_settings_tab(ctx: &egui::Context, tab: usize) {
    ctx.data_mut(|d| d.insert_temp(settings_tab_id(), tab.min(SETTINGS_TABS.len() - 1)));
}

const SETTINGS_TABS: [&str; 4] = ["Общие", "Маршруты", "Сеть", "Подписка"];

/// "Служба Pulse": state + install/remove. The service runs TUN as SYSTEM, so the window
/// itself never needs admin rights.
fn service_row(app: &mut App, ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
    let (title, hint) = match (app.service_busy, app.service) {
        (true, _) if crate::service::confirmed() => ("Служба Pulse", "Устанавливается…"),
        (true, _) => ("Служба Pulse", "Подтвердите запрос Windows…"),
        (_, ServiceState::Running) => ("Служба Pulse · работает", "TUN без запуска от администратора"),
        (_, ServiceState::Stopped) => ("Служба Pulse · остановлена", "Запустится сама при подключении"),
        (_, ServiceState::NotInstalled) => ("Служба Pulse · не установлена", "Нужна для TUN без прав администратора"),
    };
    let bw = 116.0;
    text(ui, pos2(r.left(), r.top() + 13.0), Align2::LEFT_CENTER, title, regular(14.0), TEXT, r.width() - bw - 12.0);
    text(ui, pos2(r.left(), r.top() + 32.0), Align2::LEFT_CENTER, hint, regular(12.0), FAINT, r.width() - bw - 12.0);
    let br = Rect::from_min_size(pos2(r.right() - bw, r.center().y - 16.0), vec2(bw, 32.0));
    if app.service_busy {
        spinner(ui, br.center(), 8.0, MUTED);
        ui.ctx().request_repaint_after(crate::FRAME);
    } else {
        let installed = app.service != ServiceState::NotInstalled;
        if small_button(ui, "svc", br, if installed { "Удалить" } else { "Установить" }).clicked() {
            app.set_service(!installed);
        }
    }
}

/// "Способ подключения": four cards. The one carrying the live connection gets a green dot.
fn method_cards(app: &mut App, ui: &mut Ui) {
    let opts = [
        (ModePref::Auto, "zap", "Авто", "Служба, если есть,", "иначе прокси"),
        (ModePref::Service, "shield", "Служба", "TUN для всех программ,", "без прав администратора"),
        (ModePref::Tun, "gauge", "Драйвер", "TUN прямо в окне,", "нужен администратор"),
        (ModePref::Proxy, "globe", "Прокси", "Только системный", "прокси, без TUN"),
    ];
    let live = match (&app.status, app.engine.as_ref()) {
        (Status::On { mode: Mode::Proxy, .. }, _) => Some(ModePref::Proxy),
        (Status::On { mode: Mode::Tun, .. }, Some(e)) if e.is_remote() => Some(ModePref::Service),
        (Status::On { mode: Mode::Tun, .. }, _) => Some(ModePref::Tun),
        _ => None,
    };
    let w = ui.available_width();
    let cols = if w >= 560.0 { 4 } else { 2 };
    let gap = 10.0;
    let ch = 104.0;
    let rows = 4 / cols;
    let (r, _) = ui.allocate_exact_size(vec2(w, rows as f32 * ch + (rows - 1) as f32 * gap), Sense::hover());
    let cw = (w - gap * (cols - 1) as f32) / cols as f32;
    for (k, (m, ic, title, l1, l2)) in opts.into_iter().enumerate() {
        let (col, row) = (k % cols, k / cols);
        let base = Rect::from_min_size(pos2(r.left() + col as f32 * (cw + gap), r.top() + row as f32 * (ch + gap)), vec2(cw, ch));
        let resp = ui.interact(base, Id::unique(("method", k)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let sel = anim(ui, ("method-s", k), app.settings.mode == m, MED);
        let hv = anim(ui, ("method-h", k), resp.hovered(), FAST);
        let press = anim(ui, ("method-p", k), resp.is_pointer_button_down_on(), FAST);
        let cr = base.shrink(press * 2.0).translate(vec2(0.0, -hv * 2.0 * (1.0 - press)));
        ui.painter().rect_filled(cr, 14, mix(mix(SURF, SURF_HI, hv), c(0x202026), sel));
        ui.painter().rect_stroke(cr, 14, Stroke::new(1.0 + sel * 0.5, mix(mix(BORDER, BORDER_HI, hv), LIGHT, sel * 0.8)), StrokeKind::Inside);
        let x = cr.left() + 14.0;
        let ib = Rect::from_min_size(pos2(x, cr.top() + 14.0), vec2(30.0, 30.0));
        ui.painter().rect_filled(ib, 9, mix(SURF_HI, LIGHT, sel));
        icon(ui, ic, Rect::from_center_size(ib.center(), vec2(15.0, 15.0)), mix(MUTED, BG, sel));
        if live == Some(m) {
            let p = pos2(cr.right() - 16.0, cr.top() + 22.0);
            let t = ui.input(|i| i.time) as f32;
            let pulse = (t * 2.2).sin() * 0.5 + 0.5;
            ui.painter().circle_filled(p, 4.0 + pulse * 3.0, GREEN.gamma_multiply(0.18 * (1.0 - pulse)));
            ui.painter().circle_filled(p, 3.5, GREEN);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        }
        text(ui, pos2(x, cr.top() + 58.0), Align2::LEFT_CENTER, title, semi(14.0), TEXT, cw - 28.0);
        text(ui, pos2(x, cr.top() + 75.0), Align2::LEFT_CENTER, l1, regular(11.5), mix(FAINT, MUTED, sel), cw - 24.0);
        text(ui, pos2(x, cr.top() + 89.0), Align2::LEFT_CENTER, l2, regular(11.5), mix(FAINT, MUTED, sel), cw - 24.0);
        if resp.clicked() && app.settings.mode != m {
            app.settings.mode = m;
            app.save();
            // Switch right away; "Драйвер" without admin rights restarts the window elevated.
            if app.engine.is_some() || matches!(app.status, Status::Connecting) {
                app.connect();
            }
        }
    }
}

fn settings_general(app: &mut App, ui: &mut Ui) {
    section_title(ui, "СПОСОБ ПОДКЛЮЧЕНИЯ");
    method_cards(app, ui);
    ui.add_space(12.0);
    let hint = match app.settings.mode {
        ModePref::Auto if app.is_admin => "Сейчас TUN: окно запущено от администратора.",
        ModePref::Auto if app.service == ServiceState::Running => "Сейчас TUN через службу Pulse: через VPN идут все программы и игры.",
        ModePref::Auto => "Сейчас системный прокси. Установите службу ниже, и Авто перейдёт на TUN.",
        ModePref::Service => "Служба Pulse держит виртуальный адаптер (wintun) от имени системы. Через VPN идут все программы и игры, окну права не нужны.",
        ModePref::Tun if app.is_admin => "TUN прямо в этом окне: служба не нужна, окно запущено от администратора.",
        ModePref::Tun => "При подключении окно перезапустится от администратора (один запрос Windows). Без запроса — выберите «Служба».",
        ModePref::Proxy => "Системный HTTP/SOCKS-прокси на 127.0.0.1. Браузеры и большинство программ, но игры и часть приложений его игнорируют.",
    };
    para(ui, hint, regular(12.5), MUTED, 3);
    ui.add_space(8.0);
    service_row(app, ui);

    section_title(ui, "ПОВЕДЕНИЕ");
    let mut auto = app.settings.auto_server;
    toggle_row(ui, "auto", "Автовыбор сервера", "Самый быстрый, переключается сам при падении", &mut auto);
    let mut cos = app.settings.connect_on_start;
    let c1 = toggle_row(ui, "cos", "Подключаться при запуске", "Сразу после загрузки подписки", &mut cos);
    let mut lan = app.settings.bypass_lan;
    let c2 = toggle_row(ui, "lan", "Локальная сеть напрямую", "Роутер, принтеры и LAN мимо VPN", &mut lan);
    let mut au = app.settings.auto_update;
    if toggle_row(ui, "autoupd", "Проверять обновления", "Сверху появится плашка с версией и списком изменений, скачивание по кнопке", &mut au) {
        app.settings.auto_update = au;
        app.save();
        app.last_update_check = None;
    }
    update_check_row(app, ui);
    if auto != app.settings.auto_server {
        if auto {
            app.choose(None);
        } else if let Some(i) = app.selected_index().or(app.by_ping().first().copied()).or((!app.nodes.is_empty()).then_some(0)) {
            app.choose(Some(i));
        }
    }
    if c1 || c2 {
        app.settings.connect_on_start = cos;
        app.settings.bypass_lan = lan;
        app.save();
        if c2 && app.engine.is_some() {
            app.connect();
        }
    }
}

/// "Версия X" + "Проверить" with visible progress and result.
fn update_check_row(app: &mut App, ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
    let bw = 116.0;
    let title = format!("Версия {}", env!("CARGO_PKG_VERSION"));
    let hint = if app.update_busy {
        "Проверяем…".to_string()
    } else if let Some(l) = app.upd.latest() {
        format!("Доступна {} — плашка сверху", l.version)
    } else {
        app.upd_msg.clone().unwrap_or_else(|| "Ещё не проверяли".into())
    };
    text(ui, pos2(r.left(), r.top() + 13.0), Align2::LEFT_CENTER, &title, regular(14.0), TEXT, r.width() - bw - 12.0);
    text(ui, pos2(r.left(), r.top() + 32.0), Align2::LEFT_CENTER, &hint, regular(12.0), FAINT, r.width() - bw - 12.0);
    let br = Rect::from_min_size(pos2(r.right() - bw, r.center().y - 16.0), vec2(bw, 32.0));
    if app.update_busy {
        spinner(ui, br.center(), 8.0, MUTED);
        ui.ctx().request_repaint_after(crate::FRAME);
    } else if app.upd.latest().is_some() {
        if small_button(ui, "upd-open", br, "Открыть").clicked() {
            app.upd_open = true;
        }
    } else if small_button(ui, "upd-check", br, "Проверить").clicked() {
        app.check_update();
    }
}

fn settings_account(app: &mut App, ui: &mut Ui) {
    section_title(ui, "ПОДПИСКИ");
    let n_subs = app.sub_urls().len();
    let mut remove = None;
    for k in 0..n_subs {
        let (card, _) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::hover());
        ui.painter().rect_filled(card, 12, SURF);
        ui.painter().rect_stroke(card, 12, Stroke::new(1.0, BORDER), StrokeKind::Inside);
        let ir = Rect::from_center_size(pos2(card.left() + 26.0, card.center().y), vec2(30.0, 30.0));
        ui.painter().rect_filled(ir, 8, SURF_HI);
        icon(ui, "link", ir.shrink(8.0), MUTED);
        let x = card.left() + 52.0;
        let bw = 92.0;
        let tw = card.width() - 52.0 - bw - 24.0;
        let title = app.sub_name(k);
        let tr = text(ui, pos2(x, card.center().y - 9.0), Align2::LEFT_CENTER, &title, semi(14.0), TEXT, tw);
        if k == 0 && n_subs > 1 {
            text(ui, pos2(tr.right() + 8.0, card.center().y - 9.0), Align2::LEFT_CENTER, "основная", regular(11.0), FAINT, 80.0);
        }
        let count = app.src.iter().filter(|&&s| s == k).count();
        let err = app.sub_errors.get(k).cloned().flatten();
        let info = app.sub_infos.get(k).cloned().flatten();
        let (line, col) = match (&err, app.fetching && count == 0) {
            (_, true) => ("Загружается…".to_string(), FAINT),
            (Some(e), _) => (e.clone(), RED),
            _ => {
                let mut l = plural_servers(count);
                if let Some(i) = info.as_ref().filter(|i| i.expire > 0) {
                    l += &format!(" · до {}", fmt_date(i.expire));
                }
                if let Some(i) = info.as_ref().filter(|i| i.total > 0) {
                    l += &format!(" · {} из {}", fmt_bytes(i.used), fmt_bytes(i.total));
                }
                (l, FAINT)
            }
        };
        text(ui, pos2(x, card.center().y + 10.0), Align2::LEFT_CENTER, &line, regular(12.0), col, tw);
        let dr = Rect::from_min_size(pos2(card.right() - bw - 12.0, card.center().y - 15.0), vec2(bw, 30.0));
        let hint = if n_subs == 1 { "Отключиться и ввести другой ключ" } else { "Убрать эту подписку и её серверы" };
        if small_button(ui, &format!("del-sub-{k}"), dr, "Удалить").on_hover_text(hint).clicked() {
            remove = Some(k);
        }
        ui.add_space(8.0);
    }
    if let Some(k) = remove {
        app.remove_subscription_at(k);
        return;
    }
    // One more link: servers of all subscriptions share one list, each under its own header.
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    let bw = 112.0;
    let fr = Rect::from_min_max(r.min, pos2(r.right() - bw - 8.0, r.bottom()));
    let lost = field(ui, "add-sub", &mut app.add_sub_input, "Ссылка на ещё одну подписку", fr);
    let enter = lost && ui.input(|i| i.key_pressed(Key::Enter));
    let br = Rect::from_min_size(pos2(r.right() - bw, r.top()), vec2(bw, 40.0));
    let empty = app.add_sub_input.trim().is_empty();
    let label = if empty { "Вставить" } else { "Добавить" };
    let clicked = small_button(ui, "add-sub-btn", br, label).clicked();
    let err_id = Id::unique("add-sub-err");
    if clicked && empty {
        if let Some(c) = crate::clipboard_text().filter(|c| looks_like_sub(c)) {
            app.add_sub_input = c.trim().to_string();
        }
    } else if (clicked || enter) && !empty {
        match app.add_subscription(app.add_sub_input.clone()) {
            Ok(()) => {
                app.add_sub_input.clear();
                ui.data_mut(|d| d.remove::<String>(err_id));
            }
            Err(e) => {
                ui.data_mut(|d| d.insert_temp(err_id, e));
            }
        }
    }
    if let Some(e) = ui.data(|d| d.get_temp::<String>(err_id)) {
        ui.add_space(6.0);
        para(ui, &e, regular(12.0), RED, 2);
    }
    ui.add_space(8.0);
    let status = if app.fetching {
        "Обновляются…".to_string()
    } else if let Some(t) = app.last_fetch {
        format!("Обновлено {} с назад · проверяются каждую минуту", t.elapsed().as_secs())
    } else {
        String::new()
    };
    para(ui, &status, regular(12.0), FAINT, 1);

    section_title(ui, "УСТРОЙСТВО");
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    text(ui, r.left_center(), Align2::LEFT_CENTER, "HWID", regular(13.5), MUTED, 80.0);
    let hw = if app.hwid.len() > 12 { format!("{}…{}", &app.hwid[..8], &app.hwid[app.hwid.len() - 4..]) } else { app.hwid.clone() };
    let hr = text(ui, r.right_center(), Align2::RIGHT_CENTER, &hw, regular(13.0), TEXT, 200.0);
    let resp = ui.interact(hr.expand(4.0), Id::unique("hwid"), Sense::click()).on_hover_text("Скопировать").on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        ui.ctx().copy_text(app.hwid.clone());
    }
    if let Some(url) = app.info.as_ref().map(|i| i.support_url.clone()).filter(|u| !u.is_empty()) {
        ui.add_space(10.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
        text(ui, r.left_center(), Align2::LEFT_CENTER, "Поддержка", regular(13.5), MUTED, 120.0);
        let lr = text(ui, r.right_center(), Align2::RIGHT_CENTER, &url, regular(13.0), TEXT, 260.0);
        let resp = ui.interact(lr.expand(4.0), Id::unique("support"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
    }

    section_title(ui, "КЛАВИШИ");
    for (k, d) in [("Enter", "подключить / отключить"), ("Ctrl+F", "поиск сервера"), ("Esc", "закрыть настройки, очистить поиск")] {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        let kr = Rect::from_min_size(pos2(r.left(), r.center().y - 10.0), vec2(56.0, 20.0));
        ui.painter().rect_stroke(kr, 5, Stroke::new(1.0, BORDER_HI), StrokeKind::Inside);
        text(ui, kr.center(), Align2::CENTER_CENTER, k, semi(11.5), MUTED, 56.0);
        text(ui, pos2(r.left() + 68.0, r.center().y), Align2::LEFT_CENTER, d, regular(13.0), MUTED, r.width() - 68.0);
    }

    ui.add_space(28.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
    text(ui, r.left_center(), Align2::LEFT_CENTER, &format!("Pulse {} · sing-box + Xray", env!("CARGO_PKG_VERSION")), regular(11.5), FAINT, r.width());
    let lr = Rect::from_min_size(pos2(r.right() - 110.0, r.center().y - 15.0), vec2(110.0, 30.0));
    if small_button(ui, "open-log", lr, "Открыть лог").clicked() {
        let _ = std::process::Command::new("explorer").arg(format!("/select,{}", crate::log::file().display())).spawn();
    }
}
