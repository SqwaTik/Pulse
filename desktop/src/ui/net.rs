//! Settings sections for routing, per-app split, DNS, connection and ping.
//! Changes are saved at once; a running connection shows "reconnect to apply".

use super::*;
use pulse_core::AppsMode;

pub(super) fn routing(app: &mut App, ui: &mut Ui) {
    section_title(ui, "МАРШРУТИЗАЦИЯ");
    let mut ru = app.settings.ru_direct;
    let mut ads = app.settings.block_ads;
    let c1 = toggle_row(ui, "ru", "Российские сайты напрямую", "Домены .ru / .рф и российские IP мимо VPN: быстрее, без капчи", &mut ru);
    let c2 = toggle_row(ui, "ads", "Блокировать рекламу и трекеры", "Для всех приложений, на уровне DNS и маршрутов", &mut ads);
    if c1 || c2 {
        app.settings.ru_direct = ru;
        app.settings.block_ads = ads;
        app.save();
        app.prefetch_rules();
    }
    share_routing(app, ui);
}

/// Export / import of the routing setup (apps, RU direct, ads, LAN, DNS) via the clipboard,
/// as a `pulse://routing/…` link — like Happ's routing profiles.
fn share_routing(app: &mut App, ui: &mut Ui) {
    ui.add_space(6.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
    let msg_id = Id::unique("routing-msg");
    let now = ui.input(|i| i.time);
    let msg: Option<(String, bool, f64)> = ui.data(|d| d.get_temp(msg_id));
    let (title, hint, col) = match &msg {
        Some((m, ok, t)) if now - t < 4.0 => {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
            ("Маршруты", m.as_str(), if *ok { GREEN } else { RED })
        }
        _ => ("Поделиться маршрутами", "Ссылка pulse://routing/… в буфере обмена", FAINT),
    };
    let bw = 104.0;
    text(ui, pos2(r.left(), r.top() + 13.0), Align2::LEFT_CENTER, title, regular(14.0), TEXT, r.width() - bw * 2.0 - 20.0);
    text(ui, pos2(r.left(), r.top() + 32.0), Align2::LEFT_CENTER, hint, regular(12.0), col, r.width() - bw * 2.0 - 20.0);
    let ir = Rect::from_min_size(pos2(r.right() - bw, r.center().y - 16.0), vec2(bw, 32.0));
    let er = Rect::from_min_size(pos2(ir.left() - bw - 8.0, ir.top()), vec2(bw, 32.0));
    let mut out = None;
    if small_button(ui, "rt-export", er, "Экспорт").on_hover_text("Скопировать маршруты в буфер обмена").clicked() {
        ui.ctx().copy_text(pulse_core::Routing::of(&app.settings).export());
        out = Some(("Скопировано в буфер обмена".to_string(), true));
    }
    if small_button(ui, "rt-import", ir, "Импорт").on_hover_text("Вставить маршруты из буфера обмена").clicked() {
        out = Some(match crate::clipboard_text().map(|t| pulse_core::Routing::import(&t)) {
            Some(Ok(rt)) => {
                rt.apply(&mut app.settings);
                app.dns_input.clear();
                app.save();
                app.prefetch_rules();
                ("Маршруты импортированы".to_string(), true)
            }
            Some(Err(e)) => (e, false),
            None => ("Буфер обмена пуст".to_string(), false),
        });
    }
    if let Some((m, ok)) = out {
        ui.data_mut(|d| d.insert_temp(msg_id, (m, ok, now)));
    }
}

pub(super) fn apps(app: &mut App, ui: &mut Ui) {
    section_title(ui, "ПРИЛОЖЕНИЯ");
    let modes = [AppsMode::All, AppsMode::Exclude, AppsMode::Only];
    let cur = modes.iter().position(|m| *m == app.settings.apps_mode);
    if let Some(k) = seg(ui, "apps-mode", &["Все через VPN", "Кроме выбранных", "Только выбранные"], cur, 36.0) {
        app.settings.apps_mode = modes[k];
        app.save();
    }
    ui.add_space(8.0);
    let hint = match app.settings.apps_mode {
        AppsMode::All => "Через VPN идёт всё. Добавьте программы и выберите режим, чтобы пустить игры или банки напрямую.",
        AppsMode::Exclude => "Эти программы ходят напрямую, остальные через VPN. Для всех программ выберите Авто или Службу.",
        AppsMode::Only => "Через VPN только эти программы, остальное напрямую. Для всех программ выберите Авто или Службу.",
    };
    para(ui, hint, regular(12.5), MUTED, 3);
    if app.settings.apps_mode == AppsMode::All && !app.settings.apps.is_empty() {
        ui.add_space(8.0);
        warn_box(ui, "Список пока не действует: выберите режим выше.");
    }
    if app.settings.apps_mode == AppsMode::Only && app.settings.apps.is_empty() {
        warn_box(ui, "Для подключения выберите хотя бы одну программу.");
    } else if app.settings.apps_mode != AppsMode::All && app.settings.mode == ModePref::Proxy {
        warn_box(ui, "Учитываются только программы с системным прокси.");
    }
    ui.add_space(12.0);
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 38.0), Sense::hover());
    let button = small_button(ui, "pick-apps", r, &format!("Выбрать приложения  ·  {}", app.settings.apps.len()));
    if button.clicked() {
        app.load_processes();
    }
    egui::Popup::from_toggle_button_response(&button)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(w)
        .show(|ui| {
            let height = (ui.ctx().content_rect().height() * 0.6).min(480.0);
            egui::ScrollArea::vertical().max_height(height).show(ui, |ui| app_picker(app, ui));
        });
}

fn app_picker(app: &mut App, ui: &mut Ui) {
    // ---- search / manual add ----
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    let (add_w, ref_w) = (96.0, 38.0);
    let fr = Rect::from_min_max(r.min, pos2(r.right() - add_w - ref_w - 12.0, r.bottom()));
    let committed = field(ui, "app-in", &mut app.app_input, "Найти программу или вписать game.exe", fr);
    let enter = committed && ui.input(|i| i.key_pressed(Key::Enter));
    let ar = Rect::from_min_size(pos2(fr.right() + 6.0, r.top()), vec2(add_w, 38.0));
    let add = small_button(ui, "app-add", ar, "Добавить").on_hover_text("Добавить по имени файла или полному пути").clicked();
    let rr = Rect::from_min_size(pos2(ar.right() + 6.0, r.top()), vec2(ref_w, 38.0));
    let refresh = small_button(ui, "app-refresh", rr, "").on_hover_text("Обновить список программ");
    icon(ui, "refresh", Rect::from_center_size(rr.center(), vec2(15.0, 15.0)), if refresh.hovered() { TEXT } else { MUTED });
    if refresh.clicked() {
        app.load_processes();
    }
    let query = app.app_input.trim().to_lowercase();
    let list = app.processes.lock().map(|l| l.clone()).unwrap_or_default();
    let found: Vec<_> = list
        .into_iter()
        .filter(|p| !app.settings.apps.iter().any(|a| a.eq_ignore_ascii_case(&p.name)))
        .filter(|p| query.is_empty() || p.name.to_lowercase().contains(&query))
        .collect();
    if (add || enter) && !query.is_empty() {
        // Enter on a search that matches exactly one program adds that one.
        let (name, path) = match found.as_slice() {
            [one] if enter => (one.name.clone(), one.path.clone()),
            _ => (app.app_input.trim().to_string(), None),
        };
        app.add_app(name, path);
        app.app_input.clear();
    }
    ui.add_space(14.0);

    // ---- chosen programs ----
    if !app.settings.apps.is_empty() {
        sub_label(ui, &format!("ВЫБРАНО · {}", app.settings.apps.len()));
        let w = ui.available_width();
        let cols = ((w + 8.0) / 228.0).floor().max(1.0) as usize;
        let cw = (w - 8.0 * (cols - 1) as f32) / cols as f32;
        let mut remove = None;
        let n = app.settings.apps.len();
        for row in 0..n.div_ceil(cols) {
            let (r, _) = ui.allocate_exact_size(vec2(w, 46.0), Sense::hover());
            for col in 0..cols {
                let i = row * cols + col;
                if i >= n {
                    break;
                }
                let name = app.settings.apps[i].clone();
                let cr = Rect::from_min_size(pos2(r.left() + col as f32 * (cw + 8.0), r.top()), vec2(cw, 46.0));
                let card = ui.interact(cr, Id::unique(("app-card", &name)), Sense::hover());
                let h = anim(ui, ("app-card-h", &name), card.hovered(), FAST);
                ui.painter().rect_filled(cr, 10, mix(SURF, SURF_HI, 0.6 + 0.4 * h));
                ui.painter().rect_stroke(cr, 10, Stroke::new(1.0, mix(BORDER_HI, FOCUS, h)), StrokeKind::Inside);
                let path = app.settings.app_paths.get(&name.to_lowercase()).cloned().or_else(|| running_path(app, &name));
                let ir = Rect::from_center_size(pos2(cr.left() + 25.0, cr.center().y), vec2(26.0, 26.0));
                app_glyph(app, ui, &name, path.as_deref(), ir);
                text(ui, pos2(cr.left() + 46.0, cr.center().y), Align2::LEFT_CENTER, pretty(&name), regular(13.0), TEXT, cw - 84.0);
                let xr = Rect::from_center_size(pos2(cr.right() - 20.0, cr.center().y), vec2(26.0, 26.0));
                let resp = ui
                    .interact(xr, Id::unique(("chip-x", &name)), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Убрать");
                let xh = anim(ui, ("chip-h", &name), resp.hovered(), FAST);
                if xh > 0.0 {
                    ui.painter().rect_filled(xr, 7, c(0x2F2F38).gamma_multiply(xh));
                }
                icon(ui, "x", Rect::from_center_size(xr.center(), vec2(11.0, 11.0)), mix(FAINT, TEXT, xh.max(h * 0.5)));
                if resp.clicked() {
                    remove = Some(i);
                }
            }
            ui.add_space(8.0);
        }
        if let Some(i) = remove {
            app.remove_app(i);
        }
        ui.add_space(6.0);
    }

    // ---- suggestions: running programs ----
    sub_label(ui, if query.is_empty() { "ДОСТУПНЫЕ ПРОГРАММЫ" } else { "НАЙДЕНО" });
    if found.is_empty() {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
        let msg = if app.processes.lock().map(|l| l.is_empty()).unwrap_or(true) {
            "Загрузка списка программ…"
        } else if query.is_empty() {
            "Все программы уже в списке"
        } else {
            "Не найдено. Нажмите «Добавить», чтобы вписать это имя"
        };
        text(ui, pos2(r.left() + 2.0, r.center().y), Align2::LEFT_CENTER, msg, regular(12.5), FAINT, r.width());
        return;
    }
    let w = ui.available_width();
    let cols = ((w + 8.0) / 132.0).floor().max(2.0) as usize;
    let tw = (w - 8.0 * (cols - 1) as f32) / cols as f32;
    let shown = found.len();
    let mut picked = None;
    for row in 0..shown.div_ceil(cols) {
        let (r, _) = ui.allocate_exact_size(vec2(w, 84.0), Sense::hover());
        for col in 0..cols {
            let i = row * cols + col;
            if i >= shown {
                break;
            }
            let p = &found[i];
            let tr = Rect::from_min_size(pos2(r.left() + col as f32 * (tw + 8.0), r.top()), vec2(tw, 84.0));
            if !ui.is_rect_visible(tr) { continue; }
            let resp = ui
                .interact(tr, Id::unique(("app-sug", &p.name)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(p.path.as_deref().unwrap_or(&p.name));
            let h = anim(ui, ("app-sug-h", &p.name), resp.hovered(), FAST);
            let down = resp.is_pointer_button_down_on();
            let tr2 = tr.shrink(if down { 1.5 } else { 0.0 }).translate(vec2(0.0, -1.5 * h));
            ui.painter().rect_filled(tr2, 12, mix(SURF, SURF_HI, h));
            ui.painter().rect_stroke(tr2, 12, Stroke::new(1.0, mix(BORDER, BORDER_HI, 0.4 + 0.6 * h)), StrokeKind::Inside);
            let ir = Rect::from_center_size(pos2(tr2.center().x, tr2.top() + 30.0), vec2(32.0, 32.0));
            app_glyph(app, ui, &p.name, p.path.as_deref(), ir);
            text(ui, pos2(tr2.center().x, tr2.bottom() - 18.0), Align2::CENTER_CENTER, pretty(&p.name), regular(12.0), mix(MUTED, TEXT, h), tw - 16.0);
            if h > 0.01 {
                let br = Rect::from_center_size(pos2(tr2.right() - 14.0, tr2.top() + 14.0), vec2(18.0, 18.0));
                ui.painter().circle_filled(br.center(), 9.0, LIGHT.gamma_multiply(h));
                icon(ui, "plus", br.shrink(4.0), c(0x111114).gamma_multiply(h));
            }
            if resp.clicked() {
                picked = Some((p.name.clone(), p.path.clone()));
            }
        }
        ui.add_space(8.0);
    }
    if let Some((n, path)) = picked {
        app.add_app(n, path);
    }
}

/// "Discord.exe" → "Discord" for display; the stored name keeps the extension.
fn pretty(name: &str) -> &str {
    name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(name)
}

fn running_path(app: &App, name: &str) -> Option<String> {
    let l = app.processes.lock().ok()?;
    l.iter().find(|p| p.name.eq_ignore_ascii_case(name)).and_then(|p| p.path.clone())
}

/// The program's icon, or a coloured letter tile while it loads / when it has none.
fn app_glyph(app: &mut App, ui: &Ui, name: &str, path: Option<&str>, rect: Rect) {
    if let Some(tex) = app.app_icon(ui.ctx(), name, path) {
        ui.painter().image(tex, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        return;
    }
    let hue = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    let tints = [0x3B82F6, 0x8B5CF6, 0x10B981, 0xF59E0B, 0xEF4444, 0x06B6D4, 0xEC4899, 0x84CC16];
    let col = c(tints[(hue % tints.len() as u32) as usize]);
    ui.painter().rect_filled(rect, rect.width() * 0.28, col.gamma_multiply(0.22));
    ui.painter().rect_stroke(rect, rect.width() * 0.28, Stroke::new(1.0, col.gamma_multiply(0.5)), StrokeKind::Inside);
    let letter: String = pretty(name).chars().find(|ch| ch.is_alphanumeric()).map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
    text(ui, rect.center(), Align2::CENTER_CENTER, &letter, bold(rect.width() * 0.48), col, rect.width());
}

fn sub_label(ui: &mut Ui, s: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    text(ui, pos2(r.left() + 2.0, r.center().y), Align2::LEFT_CENTER, s, regular(11.0), FAINT, r.width());
    ui.add_space(4.0);
}

fn warn_box(ui: &mut Ui, s: &str) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
    ui.painter().rect_filled(r, 10, AMBER.gamma_multiply(0.08));
    ui.painter().rect_stroke(r, 10, Stroke::new(1.0, AMBER.gamma_multiply(0.35)), StrokeKind::Inside);
    icon(ui, "alert", Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), vec2(15.0, 15.0)), AMBER);
    text(ui, pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, s, regular(12.5), AMBER, w - 48.0);
}

pub(super) fn dns(app: &mut App, ui: &mut Ui) {
    section_title(ui, "DNS");
    let presets = pulse_core::DNS_PRESETS;
    let mut labels: Vec<&str> = presets.iter().map(|p| p.1).collect();
    labels.push("Свой");
    let preset = presets.iter().position(|p| p.0 == app.settings.dns);
    let custom = app.dns_custom || preset.is_none();
    let shown = if custom { Some(presets.len()) } else { preset };
    if let Some(k) = seg(ui, "dns", &labels, shown, 36.0) {
        if k < presets.len() {
            app.dns_custom = false;
            app.settings.dns = presets[k].0.to_string();
            app.save();
        } else {
            app.dns_custom = true;
        }
    }
    ui.add_space(8.0);
    if !custom {
        para(ui, "Запросы шифруются (DNS-over-HTTPS) и идут через VPN: провайдер их не видит и не подменяет.", regular(12.5), MUTED, 2);
        return;
    }
    if app.dns_input.is_empty() && preset.is_none() {
        app.dns_input = app.settings.dns.clone();
    }
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    let fr = Rect::from_min_max(r.min, pos2(r.right() - 108.0, r.bottom()));
    let committed = field(ui, "dns-in", &mut app.dns_input, "https://dns.example/dns-query", fr);
    let br = Rect::from_min_size(pos2(fr.right() + 6.0, r.top()), vec2(102.0, 38.0));
    let ok = crate::valid_dns(&app.dns_input);
    let apply = small_button(ui, "dns-save", br, "Применить").clicked() || (committed && ui.input(|i| i.key_pressed(Key::Enter)));
    if apply && ok {
        app.settings.dns = app.dns_input.trim().to_string();
        app.save();
    }
    ui.add_space(6.0);
    let empty = app.dns_input.trim().is_empty();
    let (msg, col) = if !empty && !ok {
        ("Формат: https://хост/путь, tls://хост, quic://хост или просто IP", RED)
    } else {
        ("DoH / DoT / DoQ или обычный IP. Запросы идут через VPN.", FAINT)
    };
    para(ui, msg, regular(12.0), col, 2);
}

pub(super) fn connection(app: &mut App, ui: &mut Ui) {
    section_title(ui, "СОЕДИНЕНИЕ");
    let mut strict = app.settings.strict_route;
    let mut v6 = app.settings.ipv6;
    let mut tfo = app.settings.tcp_fast_open;
    let mut lan = app.settings.allow_lan;
    let mut changed = toggle_row(ui, "strict", "Защита от утечек", "В TUN весь трафик строго через туннель, мимо ничего не уходит", &mut strict);
    changed |= toggle_row(ui, "ipv6", "IPv6", "Выключено: IPv6 отсекается, сайты сразу идут по IPv4", &mut v6);
    changed |= toggle_row(ui, "tfo", "TCP Fast Open", "Быстрее открываются новые соединения, если сервер поддерживает", &mut tfo);
    changed |= toggle_row(ui, "allow-lan", "Раздавать прокси в локальную сеть", "Телефон или ТВ смогут ходить через прокси этого ПК", &mut lan);
    if changed {
        app.settings.strict_route = strict;
        app.settings.ipv6 = v6;
        app.settings.tcp_fast_open = tfo;
        app.settings.allow_lan = lan;
        app.save();
    }

    ui.add_space(8.0);
    row_label(ui, "Стек TUN", "mixed — быстрее всего; gvisor — если плохо работают игры или звонки");
    let stacks = ["mixed", "system", "gvisor"];
    let cur = stacks.iter().position(|s| *s == app.settings.tun_stack);
    if let Some(k) = seg(ui, "stack", &stacks, cur, 34.0) {
        app.settings.tun_stack = stacks[k].into();
        app.save();
    }
    ui.add_space(14.0);
    row_label(ui, "MTU", "1400–1500, если сайты грузятся не до конца или рвутся звонки");
    let mtus = [1280u32, 1400, 1500, 9000];
    let cur = mtus.iter().position(|m| *m == app.settings.mtu);
    if let Some(k) = seg(ui, "mtu", &["1280", "1400", "1500", "9000"], cur, 34.0) {
        app.settings.mtu = mtus[k];
        app.save();
    }
    ui.add_space(14.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    text(ui, pos2(r.left(), r.center().y - 8.0), Align2::LEFT_CENTER, "Порт прокси", regular(14.0), TEXT, r.width() - 130.0);
    text(ui, pos2(r.left(), r.center().y + 10.0), Align2::LEFT_CENTER, "HTTP + SOCKS5, 1024–65535", regular(12.0), FAINT, r.width() - 130.0);
    if app.port_input.is_empty() && !ui.memory(|m| m.has_focus(Id::unique(("field", "port")))) {
        app.port_input = app.settings.proxy_port.to_string();
    }
    let fr = Rect::from_min_size(pos2(r.right() - 110.0, r.top()), vec2(110.0, 38.0));
    if field(ui, "port", &mut app.port_input, "2080", fr) {
        match app.port_input.trim().parse::<u16>() {
            Ok(p) if p >= 1024 => {
                if p != app.settings.proxy_port {
                    app.settings.proxy_port = p;
                    app.save();
                }
            }
            _ => app.port_input = app.settings.proxy_port.to_string(),
        }
    }
}

pub(super) fn ping(app: &mut App, ui: &mut Ui) {
    section_title(ui, "ПРОВЕРКА ПИНГА");
    row_label(ui, "Таймаут", "Сколько ждать ответа, прежде чем считать сервер недоступным");
    let tos = [2000u32, 3000, 5000];
    let cur = tos.iter().position(|t| *t == app.settings.ping_timeout_ms);
    if let Some(k) = seg(ui, "ping-to", &["2 с", "3 с", "5 с"], cur, 34.0) {
        app.settings.ping_timeout_ms = tos[k];
        app.save();
    }
    ui.add_space(14.0);
    row_label(ui, "Одновременно", "Больше — быстрее проверка; меньше — точнее на слабом интернете");
    let th = [4u32, 8, 16, 32, 96];
    let cur = th.iter().position(|t| *t == app.settings.ping_threads);
    if let Some(k) = seg(ui, "ping-th", &["4", "8", "16", "32", "96"], cur, 34.0) {
        app.settings.ping_threads = th[k];
        app.settings.ping_configured = true;
        app.save();
    }
}
