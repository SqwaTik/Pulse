//! Settings sections for routing, per-app split, DNS, connection and ping.
//! Changes are saved at once; a running connection shows "reconnect to apply".

use super::*;
use pulse_core::AppsMode;

fn popup_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(c(0x1C1C21))
        .stroke(Stroke::new(1.0, BORDER_HI))
        .corner_radius(12)
        .inner_margin(6)
        .shadow(egui::Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(140) })
}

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
        AppsMode::All => "Через VPN идёт всё. Выберите режим, чтобы пустить игры или банки напрямую.",
        AppsMode::Exclude => "Эти программы ходят напрямую, остальные через VPN. Работает в режиме TUN.",
        AppsMode::Only => "Через VPN только эти программы, остальное напрямую. Работает в режиме TUN.",
    };
    para(ui, hint, regular(12.5), MUTED, 3);
    if app.settings.apps_mode == AppsMode::All {
        return;
    }
    ui.add_space(10.0);

    // Chips with the chosen programs, wrapped into rows.
    let mut remove = None;
    if !app.settings.apps.is_empty() {
        let w = ui.available_width();
        let font = regular(12.5);
        let mut rows: Vec<Vec<(usize, f32)>> = vec![vec![]];
        let mut x = 0.0;
        for (i, a) in app.settings.apps.iter().enumerate() {
            let tw = ui.fonts_mut(|f| f.layout_no_wrap(a.clone(), font.clone(), TEXT).size().x).min(w - 44.0);
            let cw = tw + 40.0;
            if x + cw > w && x > 0.0 {
                rows.push(vec![]);
                x = 0.0;
            }
            rows.last_mut().unwrap().push((i, cw));
            x += cw + 6.0;
        }
        for row in rows {
            let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
            let mut x = r.left();
            for (i, cw) in row {
                let cr = Rect::from_min_size(pos2(x, r.top()), vec2(cw, 30.0));
                ui.painter().rect_filled(cr, 8, SURF_HI);
                ui.painter().rect_stroke(cr, 8, Stroke::new(1.0, BORDER_HI), StrokeKind::Inside);
                text(ui, pos2(cr.left() + 12.0, cr.center().y), Align2::LEFT_CENTER, &app.settings.apps[i], font.clone(), TEXT, cw - 40.0);
                let xr = Rect::from_center_size(pos2(cr.right() - 15.0, cr.center().y), vec2(22.0, 22.0));
                let name = app.settings.apps[i].clone();
                let resp = ui
                    .interact(xr, Id::unique(("chip-x", &name)), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let h = anim(ui, ("chip-h", &name), resp.hovered(), FAST);
                if h > 0.0 {
                    ui.painter().rect_filled(xr, 6, c(0x2F2F38).gamma_multiply(h));
                }
                icon(ui, "x", Rect::from_center_size(xr.center(), vec2(11.0, 11.0)), mix(FAINT, TEXT, h));
                if resp.clicked() {
                    remove = Some(i);
                }
                x += cw + 6.0;
            }
            ui.add_space(6.0);
        }
        ui.add_space(4.0);
    }
    if let Some(i) = remove {
        app.settings.apps.remove(i);
        app.save();
    }

    // Input + "add" + "pick from running".
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    let (pick_w, add_w) = (150.0, 96.0);
    let fr = Rect::from_min_max(r.min, pos2(r.right() - pick_w - add_w - 12.0, r.bottom()));
    let committed = field(ui, "app-in", &mut app.app_input, "Discord.exe", fr);
    let enter = committed && ui.input(|i| i.key_pressed(Key::Enter));
    let ar = Rect::from_min_size(pos2(fr.right() + 6.0, r.top()), vec2(add_w, 38.0));
    let add = small_button(ui, "app-add", ar, "Добавить").clicked();
    if (add || enter) && !app.app_input.trim().is_empty() {
        let name = app.app_input.trim().to_string();
        app.add_app(name);
        app.app_input.clear();
    }
    let pr = Rect::from_min_size(pos2(ar.right() + 6.0, r.top()), vec2(pick_w, 38.0));
    let resp = small_button(ui, "app-pick", pr, "Из запущенных…");
    if resp.clicked() {
        app.load_processes();
    }
    let menu_id = Id::unique("proc-menu");
    let mut picked = None;
    // Open towards whichever side has more room, so the list is never squashed to 2 rows.
    let screen = ui.ctx().content_rect();
    let below = screen.bottom() - resp.rect.bottom();
    let above = resp.rect.top() - screen.top();
    let (align, room) = if below >= above { (egui::RectAlign::BOTTOM_END, below) } else { (egui::RectAlign::TOP_END, above) };
    let list_h = (room - 40.0).clamp(120.0, 340.0);
    egui::Popup::menu(&resp)
        .id(menu_id)
        .align(align)
        .align_alternatives(&[])
        .gap(6.0)
        .width(280.0)
        .frame(popup_frame())
        .show(|ui| {
            let list = app.processes.lock().map(|l| l.clone()).unwrap_or_default();
            if list.is_empty() {
                let (r, _) = ui.allocate_exact_size(vec2(268.0, 40.0), Sense::hover());
                text(ui, r.center(), Align2::CENTER_CENTER, "Загрузка…", regular(12.5), FAINT, 260.0);
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            egui::ScrollArea::vertical().max_height(list_h).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for name in list.iter().filter(|n| !app.settings.apps.iter().any(|a| a.eq_ignore_ascii_case(n))) {
                    let (rect, resp) = ui.allocate_exact_size(vec2(262.0, 32.0), Sense::click());
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.hovered() {
                        ui.painter().rect_filled(rect, 7, SURF_HI);
                    }
                    text(ui, pos2(rect.left() + 12.0, rect.center().y), Align2::LEFT_CENTER, name, regular(13.0), TEXT, 240.0);
                    if resp.clicked() {
                        picked = Some(name.clone());
                    }
                }
            });
        });
    if let Some(n) = picked {
        app.add_app(n);
        egui::Popup::close_id(ui.ctx(), menu_id);
    }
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
    let th = [4u32, 8, 16, 32];
    let cur = th.iter().position(|t| *t == app.settings.ping_threads);
    if let Some(k) = seg(ui, "ping-th", &["4", "8", "16", "32"], cur, 34.0) {
        app.settings.ping_threads = th[k];
        app.save();
    }
}
