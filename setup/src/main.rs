//! PulseSetup.exe — per-user installer with the app and the cores inside.
//! Copies pulse.exe + core/ into a folder, makes shortcuts, autostart, an entry in
//! "Installed apps" (uninstall = `pulse.exe --uninstall`) and optionally the Pulse service.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, RichText, Stroke};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

static PULSE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pulse.exe"));
static CORE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pulse-core-windows-x64.zip"));
const VERSION: &str = env!("CARGO_PKG_VERSION");

const BG: Color32 = Color32::from_rgb(0x0A, 0x0A, 0x0C);
const SURF: Color32 = Color32::from_rgb(0x14, 0x14, 0x18);
const BORDER: Color32 = Color32::from_rgb(0x24, 0x24, 0x2A);
const TEXT: Color32 = Color32::from_rgb(0xF4, 0xF4, 0xF5);
const MUTED: Color32 = Color32::from_rgb(0x8B, 0x8B, 0x94);
const GREEN: Color32 = Color32::from_rgb(0x34, 0xD3, 0x99);
const RED: Color32 = Color32::from_rgb(0xF8, 0x71, 0x71);

#[derive(Clone, PartialEq)]
enum Stage {
    Options,
    Working(String),
    Done(Vec<String>),
    Failed(String),
}

struct Setup {
    dir: String,
    desktop: bool,
    start_menu: bool,
    autostart: bool,
    service: bool,
    launch: bool,
    stage: Arc<Mutex<Stage>>,
    logo: Option<egui::TextureHandle>,
}

fn default_dir() -> String {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| "C:\\Users\\Public".into());
    format!("{base}\\Programs\\Pulse")
}

fn hidden(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000) // CREATE_NO_WINDOW
}

/// Run a PowerShell snippet; values go through environment variables, never into the script text.
fn ps(script: &str, env: &[(&str, &Path)]) -> Result<String, String> {
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script]);
    for (k, v) in env {
        c.env(k, v);
    }
    let o = hidden(&mut c).output().map_err(|e| e.to_string())?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&o.stderr).lines().next().unwrap_or("ошибка PowerShell").to_string())
    }
}

fn reg_add(key: &str, name: &str, kind: &str, data: &str) {
    let _ = hidden(Command::new("reg").args(["add", key, "/v", name, "/t", kind, "/d", data, "/f"])).output();
}

fn shortcut(lnk: &Path, exe: &Path) -> Result<(), String> {
    ps(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut($env:P_LNK);$s.TargetPath=$env:P_EXE;\
         $s.WorkingDirectory=Split-Path $env:P_EXE;$s.IconLocation=\"$env:P_EXE,0\";$s.Description='Pulse VPN';$s.Save()",
        &[("P_LNK", lnk), ("P_EXE", exe)],
    )
    .map(|_| ())
}

fn known(folder: &str) -> Option<PathBuf> {
    ps(&format!("[Environment]::GetFolderPath('{folder}')"), &[]).ok().filter(|s| !s.is_empty()).map(PathBuf::from)
}

fn write_exe(exe: &Path) -> Result<(), String> {
    let try_write = || std::fs::write(exe, PULSE);
    if try_write().is_ok() {
        return Ok(());
    }
    // An older Pulse from this folder is running: close it and retry.
    let _ = hidden(Command::new("taskkill").args(["/f", "/im", "pulse.exe"])).output();
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        if try_write().is_ok() {
            return Ok(());
        }
    }
    try_write().map_err(|e| format!("Не удалось записать pulse.exe: {e}"))
}

fn install(o: &Setup, say: &dyn Fn(&str)) -> Result<Vec<String>, String> {
    if PULSE.is_empty() {
        return Err("Установщик собран без файлов Pulse".into());
    }
    let dir = PathBuf::from(o.dir.trim());
    if !dir.is_absolute() {
        return Err("Укажите полный путь к папке".into());
    }
    let mut notes = vec![];
    say("Копирую Pulse…");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Папка {}: {e}", dir.display()))?;
    let exe = dir.join("pulse.exe");
    write_exe(&exe)?;

    say("Распаковываю ядро sing-box и Xray…");
    let core = dir.join("core");
    std::fs::create_dir_all(&core).map_err(|e| e.to_string())?;
    let zip = std::env::temp_dir().join(format!("pulse-core-{}.zip", std::process::id()));
    std::fs::write(&zip, CORE).map_err(|e| e.to_string())?;
    let tar = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into())).join("System32\\tar.exe");
    let r = hidden(Command::new(&tar).arg("-xf").arg(&zip).arg("-C").arg(&core)).output();
    let _ = std::fs::remove_file(&zip);
    match r {
        Ok(x) if x.status.success() => {}
        Ok(x) => return Err(format!("Ядро не распаковалось: {}", String::from_utf8_lossy(&x.stderr).trim())),
        Err(e) => return Err(format!("Нет tar.exe ({e})")),
    }

    say("Ярлыки и запись в «Установленные приложения»…");
    if o.desktop {
        if let Some(d) = known("Desktop") {
            if let Err(e) = shortcut(&d.join("Pulse.lnk"), &exe) {
                notes.push(format!("Ярлык на рабочем столе не создан: {e}"));
            }
        }
    }
    if o.start_menu {
        if let Some(d) = known("Programs") {
            if let Err(e) = shortcut(&d.join("Pulse.lnk"), &exe) {
                notes.push(format!("Ярлык в «Пуске» не создан: {e}"));
            }
        }
    }
    let run = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    if o.autostart {
        reg_add(run, "Pulse", "REG_SZ", &format!("\"{}\" --autoconnect", exe.display()));
    } else {
        let _ = hidden(Command::new("reg").args(["delete", run, "/v", "Pulse", "/f"])).output();
    }
    let un = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Pulse";
    let exe_s = exe.display().to_string();
    reg_add(un, "DisplayName", "REG_SZ", "Pulse");
    reg_add(un, "DisplayVersion", "REG_SZ", VERSION);
    reg_add(un, "Publisher", "REG_SZ", "Pulse");
    reg_add(un, "DisplayIcon", "REG_SZ", &exe_s);
    reg_add(un, "InstallLocation", "REG_SZ", &dir.display().to_string());
    reg_add(un, "UninstallString", "REG_SZ", &format!("\"{exe_s}\" --uninstall"));
    reg_add(un, "NoModify", "REG_DWORD", "1");
    reg_add(un, "NoRepair", "REG_DWORD", "1");
    reg_add(un, "EstimatedSize", "REG_DWORD", &((PULSE.len() + 140_000_000) / 1024).to_string());

    if o.service {
        say("Служба Pulse: подтвердите запрос Windows…");
        let code = ps(
            "try{$p=Start-Process -FilePath $env:P_EXE -ArgumentList '--install-service' -Verb RunAs -Wait -PassThru;$p.ExitCode}catch{-1}",
            &[("P_EXE", &exe)],
        );
        match code.as_deref() {
            Ok("0") => notes.push("Служба Pulse установлена — TUN без прав администратора".into()),
            Ok("-1") => notes.push("Служба не установлена (запрос отклонён). Её можно поставить позже в настройках".into()),
            Ok(c) => notes.push(format!("Служба не установлена (код {c}). Её можно поставить позже в настройках")),
            Err(e) => notes.push(format!("Служба не установлена: {e}")),
        }
    }
    if o.launch {
        let _ = Command::new(&exe).current_dir(&dir).spawn();
    }
    Ok(notes)
}

impl Setup {
    fn start(&mut self) {
        let snapshot = Setup {
            dir: self.dir.clone(),
            desktop: self.desktop,
            start_menu: self.start_menu,
            autostart: self.autostart,
            service: self.service,
            launch: self.launch,
            stage: self.stage.clone(),
            logo: None,
        };
        *self.stage.lock().unwrap() = Stage::Working("Подготовка…".into());
        std::thread::spawn(move || {
            let st = snapshot.stage.clone();
            let say = |s: &str| *st.lock().unwrap() = Stage::Working(s.into());
            let r = install(&snapshot, &say);
            *snapshot.stage.lock().unwrap() = match r {
                Ok(n) => Stage::Done(n),
                Err(e) => Stage::Failed(e),
            };
        });
    }
}

fn check(ui: &mut egui::Ui, v: &mut bool, title: &str, hint: &str) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::click());
    if resp.clicked() {
        *v = !*v;
    }
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(0x18, 0x18, 0x1D));
    }
    let b = egui::Rect::from_center_size(egui::pos2(rect.left() + 20.0, rect.center().y), egui::vec2(18.0, 18.0));
    if *v {
        p.rect_filled(b, CornerRadius::same(5), GREEN);
        p.line_segment([b.left_center() + egui::vec2(4.0, 0.0), b.center_bottom() + egui::vec2(-1.0, -4.5)], Stroke::new(2.0, BG));
        p.line_segment([b.center_bottom() + egui::vec2(-1.0, -4.5), b.right_top() + egui::vec2(-4.0, 4.5)], Stroke::new(2.0, BG));
    } else {
        p.rect_stroke(b, CornerRadius::same(5), Stroke::new(1.5, Color32::from_rgb(0x4A, 0x4A, 0x52)), egui::StrokeKind::Inside);
    }
    let x = rect.left() + 42.0;
    let semi = FontId::new(14.5, FontFamily::Name("semi".into()));
    if hint.is_empty() {
        p.text(egui::pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, title, semi, TEXT);
    } else {
        p.text(egui::pos2(x, rect.top() + 7.0), egui::Align2::LEFT_TOP, title, semi, TEXT);
        p.text(egui::pos2(x, rect.top() + 26.0), egui::Align2::LEFT_TOP, hint, FontId::proportional(12.0), MUTED);
    }
}

fn button(ui: &mut egui::Ui, text: &str, primary: bool) -> bool {
    let (fill, fg) = if primary { (TEXT, BG) } else { (SURF, TEXT) };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(170.0, 42.0), egui::Sense::click());
    let fill = if resp.hovered() { fill.gamma_multiply(0.88) } else { fill };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(10), fill);
    if !primary {
        p.rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.0, BORDER), egui::StrokeKind::Inside);
    }
    p.text(rect.center(), egui::Align2::CENTER_CENTER, text, FontId::new(14.5, FontFamily::Name("semi".into())), fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

impl eframe::App for Setup {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let stage = self.stage.lock().unwrap().clone();
        if matches!(stage, Stage::Working(_)) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        egui::Frame::new().fill(BG).inner_margin(28).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.horizontal(|ui| {
                if let Some(t) = &self.logo {
                    ui.add(egui::Image::new((t.id(), egui::vec2(44.0, 44.0))));
                }
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new("Установка Pulse").font(FontId::new(22.0, FontFamily::Name("bold".into()))));
                    ui.label(RichText::new(format!("Версия {VERSION} · sing-box + Xray")).color(MUTED).size(13.0));
                });
            });
            ui.add_space(20.0);
            match stage {
                Stage::Options => {
                    ui.label(RichText::new("ПАПКА").color(MUTED).size(11.5));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.dir).desired_width(ui.available_width() - 90.0).margin(egui::vec2(10.0, 8.0)));
                        if ui.add(egui::Button::new("Сбросить").min_size(egui::vec2(80.0, 32.0))).clicked() {
                            self.dir = default_dir();
                        }
                    });
                    ui.add_space(12.0);
                    check(ui, &mut self.service, "Служба Pulse", "TUN без прав администратора · один запрос UAC");
                    check(ui, &mut self.desktop, "Ярлык на рабочем столе", "");
                    check(ui, &mut self.start_menu, "Ярлык в меню «Пуск»", "");
                    check(ui, &mut self.autostart, "Запускать вместе с Windows", "Pulse стартует и подключается сам");
                    check(ui, &mut self.launch, "Открыть Pulse после установки", "");
                    ui.add_space(8.0);
                    ui.label(RichText::new("Драйвер Wintun входит в ядро и подписан Microsoft — отдельно ставить не нужно.").color(MUTED).size(12.0));
                    ui.with_layout(egui::Layout::bottom_up(egui::Align::Max), |ui| {
                        if button(ui, "Установить", true) {
                            self.start();
                        }
                    });
                }
                Stage::Working(s) => {
                    ui.add_space(60.0);
                    ui.vertical_centered(|ui| {
                        ui.add(egui::Spinner::new().size(36.0).color(TEXT));
                        ui.add_space(16.0);
                        ui.label(RichText::new(s).size(15.0));
                    });
                }
                Stage::Done(notes) => {
                    ui.add_space(30.0);
                    ui.label(RichText::new("✔ Pulse установлен").color(GREEN).font(FontId::new(20.0, FontFamily::Name("bold".into()))));
                    ui.add_space(6.0);
                    ui.label(RichText::new(self.dir.trim()).color(MUTED).size(12.5));
                    ui.add_space(14.0);
                    for n in notes {
                        ui.label(RichText::new(format!("• {n}")).size(13.5));
                    }
                    ui.with_layout(egui::Layout::bottom_up(egui::Align::Max), |ui| {
                        if button(ui, "Готово", true) {
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                }
                Stage::Failed(e) => {
                    ui.add_space(30.0);
                    ui.label(RichText::new("Установка не удалась").color(RED).font(FontId::new(20.0, FontFamily::Name("bold".into()))));
                    ui.add_space(8.0);
                    ui.label(RichText::new(e).size(13.5));
                    ui.with_layout(egui::Layout::bottom_up(egui::Align::Max), |ui| {
                        if button(ui, "Назад", false) {
                            *self.stage.lock().unwrap() = Stage::Options;
                        }
                    });
                }
            }
        });
    }
}

fn style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let win = Path::new("C:\\Windows\\Fonts");
    let base = fonts.families[&FontFamily::Proportional].clone();
    for (key, file, fam) in [("ui", "segoeui.ttf", None), ("ui-semi", "seguisb.ttf", Some("semi")), ("ui-bold", "segoeuib.ttf", Some("bold"))] {
        let ok = std::fs::read(win.join(file)).map(|b| fonts.font_data.insert(key.into(), Arc::new(egui::FontData::from_owned(b)))).is_ok();
        let family = fam.map_or(FontFamily::Proportional, |f| FontFamily::Name(f.into()));
        let mut list: Vec<String> = if ok { vec![key.into()] } else { vec![] };
        list.extend(base.iter().cloned());
        fonts.families.insert(family, list);
    }
    ctx.set_fonts(fonts);
    ctx.set_visuals(egui::Visuals::dark());
    ctx.all_styles_mut(|s| {
        s.visuals.panel_fill = BG;
        s.visuals.extreme_bg_color = SURF;
        s.visuals.override_text_color = Some(TEXT);
        s.visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
        s.visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
        s.visuals.widgets.active.corner_radius = CornerRadius::same(8);
    });
}

fn logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let i = eframe::icon_data::from_png_bytes(include_bytes!("../../assets/pulse.png")).ok()?;
    let img = egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba);
    Some(ctx.load_texture("logo", img, egui::TextureOptions::LINEAR))
}

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../assets/pulse.png")).ok();
    let mut vp = egui::ViewportBuilder::default().with_title("Установка Pulse").with_inner_size([560.0, 560.0]).with_resizable(false);
    if let Some(i) = icon {
        vp = vp.with_icon(Arc::new(i));
    }
    let opts = eframe::NativeOptions { viewport: vp, centered: true, ..Default::default() };
    eframe::run_native(
        "PulseSetup",
        opts,
        Box::new(|cc| {
            style(&cc.egui_ctx);
            Ok(Box::new(Setup {
                dir: default_dir(),
                desktop: true,
                start_menu: true,
                autostart: false,
                service: true,
                launch: true,
                stage: Arc::new(Mutex::new(Stage::Options)),
                logo: logo(&cc.egui_ctx),
            }))
        }),
    )
}
