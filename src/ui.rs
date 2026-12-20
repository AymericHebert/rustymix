//! The window: the ChatMix bar on top, then Game, Chat, Media and Aux side by side, each with its volume, its mute and the apps that
//! play in it. An app is moved by dragging it to another column, or with its menu.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Vec2};

use crate::model::{AppKey, Balance, Category, Config, display_name};
use crate::shared::{LiveApp, Shared, save_config};

pub fn color(c: Category) -> Color32 {
    match c {
        Category::Game => Color32::from_rgb(0xff, 0x7a, 0x3d),
        Category::Chat => Color32::from_rgb(0x4f, 0xc3, 0xf7),
        Category::Media => Color32::from_rgb(0xb3, 0x88, 0xff),
        Category::Aux => Color32::from_rgb(0x7c, 0xdc, 0x8c),
    }
}

const BG: Color32 = Color32::from_rgb(0x16, 0x17, 0x1b);
const CARD: Color32 = Color32::from_rgb(0x21, 0x23, 0x29);
const ROW: Color32 = Color32::from_rgb(0x2a, 0x2c, 0x33);
const DIM: Color32 = Color32::from_rgb(0x8a, 0x8d, 0x96);

/// Asks from other threads (the notification-area icon, a second copy started): handled in [`App::logic`].
#[derive(Clone, Default)]
pub struct Requests {
    pub show: Arc<AtomicBool>,
    pub quit: Arc<AtomicBool>,
}

/// The payload of a dragged app.
struct Dragged(AppKey);

pub struct App {
    shared: Shared,
    requests: Requests,
    /// Whether closing the window hides it in the notification area (there is one) or quits.
    hide_on_close: bool,
    quitting: Option<Instant>,
    last_save: Instant,
    new_rule: String,
    #[cfg(windows)]
    _tray: Option<tray_icon::TrayIcon>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, shared: Shared, requests: Requests) -> App {
        style(&cc.egui_ctx);
        #[cfg(windows)]
        let tray = crate::tray::create(&cc.egui_ctx, &requests);
        App {
            shared,
            requests,
            #[cfg(windows)]
            hide_on_close: tray.is_some(),
            #[cfg(not(windows))]
            hide_on_close: false,
            quitting: None,
            last_save: Instant::now(),
            new_rule: String::new(),
            #[cfg(windows)]
            _tray: tray,
        }
    }

    fn save_now(&mut self) {
        let config = {
            let mut s = self.shared.lock();
            s.dirty = false;
            s.config.clone()
        };
        if let Err(e) = save_config(&config) {
            log::warn!("settings not saved: {e}");
        }
        self.last_save = Instant::now();
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.requests.show.swap(false, Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }

        let close = ctx.input(|i| i.viewport().close_requested());
        if close && self.quitting.is_none() {
            if self.hide_on_close {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else {
                self.requests.quit.store(true, Ordering::Relaxed);
            }
        }

        // quitting: every app gets its own volume back (without the categories and the wheel) before the program ends
        if self.requests.quit.swap(false, Ordering::Relaxed) && self.quitting.is_none() {
            self.shared.lock().restore_and_stop = true;
            self.quitting = Some(Instant::now());
        }
        if let Some(since) = self.quitting {
            if self.shared.lock().stopped || since.elapsed() > Duration::from_millis(1500) {
                self.save_now();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(Duration::from_millis(20));
            }
            return;
        }

        if self.shared.lock().dirty && self.last_save.elapsed() > Duration::from_secs(1) {
            self.save_now();
        }
        // the meters move and the wheel turns: keep up while the window is shown, and come back now and then to save
        ctx.request_repaint_after(Duration::from_millis(50));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let shared = self.shared.clone();
        let mut st = shared.lock();
        let before = st.config.clone();
        let balance = st.balance();
        let apps = st.apps.clone();
        let headset = st.headset.clone();
        let engine_error = st.engine_error.clone();
        let mut quit = false;

        egui::CentralPanel::default().frame(Frame::new().fill(BG).inner_margin(Margin::same(16))).show(ui, |ui| {
            // header
            ui.horizontal(|ui| {
                ui.label(RichText::new("mixwheel").size(20.0).strong().color(Color32::WHITE));
                ui.add_space(12.0);
                let (text, col) = match &headset {
                    Some(h) if st.config.use_wheel => {
                        let battery = match (h.battery, h.charging) {
                            (Some(b), true) => format!(" · {b}% charging"),
                            (Some(b), false) => format!(" · {b}%"),
                            (None, _) => " · headset off".into(),
                        };
                        (format!("{}{battery}", h.name), Color32::from_rgb(0x7c, 0xdc, 0x8c))
                    }
                    _ if st.config.use_wheel => ("No Arctis 7+ found: ChatMix is on screen".to_string(), DIM),
                    _ => ("Wheel turned off: ChatMix is on screen".to_string(), DIM),
                };
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.0, col);
                ui.label(RichText::new(text).color(col));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Quit").on_hover_text("Give every app its own volume back and close").clicked() {
                        quit = true;
                    }
                });
            });
            if let Some(e) = &engine_error {
                ui.colored_label(Color32::from_rgb(0xff, 0x6b, 0x6b), format!("The audio engine stopped: {e}"));
            }
            ui.add_space(10.0);

            let wheel_live = st.config.use_wheel && headset.is_some();
            chatmix_bar(ui, &mut st.config, balance, wheel_live);
            ui.add_space(14.0);

            // the four columns
            let gap = 10.0;
            // (each card adds its inner margin, 12 a side, around this)
            let width = ((ui.available_width() - gap * 3.0) / 4.0 - 26.0).max(140.0);
            let mut moves: Vec<(AppKey, Category)> = Vec::new();
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for cat in Category::ALL {
                    column(ui, cat, width, &mut st.config, &apps, balance, &mut moves);
                }
            });
            for (key, cat) in moves {
                st.config.assign.insert(key, cat);
            }

            ui.add_space(14.0);
            settings(ui, &mut st.config, &mut self.new_rule);
        });

        if st.config.start_with_windows != before.start_with_windows
            && let Err(e) = crate::platform::set_start_with_windows(st.config.start_with_windows)
        {
            log::warn!("start with Windows: {e}");
        }
        if st.config != before {
            st.dirty = true;
        }
        drop(st);
        if quit {
            self.requests.quit.store(true, Ordering::Relaxed);
            ui.ctx().request_repaint();
        }
    }

    #[cfg(not(windows))]
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_now();
    }
}

fn style(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::dark());
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.slider_width = 120.0;
        s.visuals.panel_fill = BG;
        s.visuals.selection.bg_fill = Color32::from_rgb(0xff, 0x6a, 0x1a);
    });
}

/// GAME ◀━━━●━━━▶ CHAT, with how loud each side is let be. With the headset it follows the wheel; without, it can be dragged.
fn chatmix_bar(ui: &mut egui::Ui, config: &mut Config, balance: Balance, live: bool) {
    Frame::new().fill(CARD).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new("GAME").strong().color(color(Category::Game)));
            ui.label(RichText::new(format!("{:>3.0}%", balance.game * 100.0)).monospace().color(DIM));
            let bar_w = (ui.available_width() - 110.0).max(100.0);
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(bar_w, 22.0), if live { Sense::hover() } else { Sense::click_and_drag() });
            let p = ui.painter_at(rect);
            let mid = rect.center().y;
            let left = rect.left() + 8.0;
            let right = rect.right() - 8.0;
            p.line_segment([egui::pos2(left, mid), egui::pos2(rect.center().x, mid)], Stroke::new(4.0, color(Category::Game).gamma_multiply(0.6)));
            p.line_segment([egui::pos2(rect.center().x, mid), egui::pos2(right, mid)], Stroke::new(4.0, color(Category::Chat).gamma_multiply(0.6)));
            p.line_segment([egui::pos2(rect.center().x, mid - 6.0), egui::pos2(rect.center().x, mid + 6.0)], Stroke::new(1.0, DIM));
            if !live
                && (resp.dragged() || resp.clicked())
                && let Some(pos) = resp.interact_pointer_pos()
            {
                let t = ((pos.x - left) / (right - left)).clamp(0.0, 1.0) * 2.0 - 1.0;
                // (it snaps to the middle, where both are full)
                config.manual_chatmix = if t.abs() < 0.04 { 0.0 } else { t };
            }
            if !live && resp.double_clicked() {
                config.manual_chatmix = 0.0;
            }
            let pos = if live { balance.position() } else { config.manual_chatmix };
            let x = left + (pos + 1.0) / 2.0 * (right - left);
            p.circle_filled(egui::pos2(x, mid), 8.0, Color32::WHITE);
            ui.label(RichText::new(format!("{:>3.0}%", balance.chat * 100.0)).monospace().color(DIM));
            ui.label(RichText::new("CHAT").strong().color(color(Category::Chat)));
        });
        let hint = if live { "Turn the ChatMix wheel on your headset" } else { "Drag to balance Game and Chat (double-click: middle)" };
        ui.label(RichText::new(hint).small().color(DIM));
    });
}

fn column(ui: &mut egui::Ui, cat: Category, width: f32, config: &mut Config, apps: &[LiveApp], balance: Balance, moves: &mut Vec<(AppKey, Category)>) {
    let frame = Frame::new().fill(CARD).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(12));
    let (_, dropped) = ui.dnd_drop_zone::<Dragged, ()>(frame, |ui| ui.vertical(|ui| column_inside(ui, cat, width, config, apps, balance, moves)).inner);
    if let Some(d) = dropped {
        moves.push((d.0.clone(), cat));
    }
}

fn column_inside(ui: &mut egui::Ui, cat: Category, width: f32, config: &mut Config, apps: &[LiveApp], balance: Balance, moves: &mut Vec<(AppKey, Category)>) {
    let accent = color(cat);
    {
        ui.set_width(width);
        ui.set_min_height(320.0);
        ui.visuals_mut().selection.bg_fill = accent;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::new(4.0, 18.0), Sense::hover());
            ui.painter().rect_filled(r, 2.0, accent);
            ui.label(RichText::new(cat.name()).size(16.0).strong().color(Color32::WHITE));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let muted = config.channel(cat).muted;
                let label = if muted { RichText::new("Muted").color(Color32::from_rgb(0xff, 0x6b, 0x6b)) } else { RichText::new("Mute") };
                if ui.add(egui::Button::new(label).selected(muted).small()).on_hover_text(if muted { "Unmute" } else { "Mute" }).clicked() {
                    config.channel_mut(cat).muted = !muted;
                }
            });
        });

        // the category's own volume, and what is left of it after the wheel
        let mut pct = config.channel(cat).volume * 100.0;
        ui.spacing_mut().slider_width = (ui.available_width() - 74.0).max(60.0);
        if ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).fixed_decimals(0).suffix("%").trailing_fill(true)).changed() {
            config.channel_mut(cat).volume = pct / 100.0;
        }
        let level = config.category_level(cat, balance);
        let peak = apps.iter().filter(|a| config.category_of(&a.key) == cat).map(|a| a.peak).fold(0.0, f32::max);
        meter(ui, peak * level, accent);
        let note = if config.channel(cat).muted {
            "Muted".to_string()
        } else if (level - config.channel(cat).volume).abs() > 0.005 {
            format!("{:.0}% after the wheel", level * 100.0)
        } else {
            " ".to_string()
        };
        ui.label(RichText::new(note).small().color(DIM));
        ui.separator();

        let here: Vec<&LiveApp> = apps.iter().filter(|a| config.category_of(&a.key) == cat).collect();
        if here.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new("Drag an app here").color(DIM));
        }
        for app in here {
            app_row(ui, app, cat, config, moves);
        }
    }
}

fn app_row(ui: &mut egui::Ui, app: &LiveApp, cat: Category, config: &mut Config, moves: &mut Vec<(AppKey, Category)>) {
    Frame::new().fill(ROW).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(8, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let id = ui.scope_id().with(("app", &app.key));
            ui.dnd_drag_source(id, Dragged(app.key.clone()), |ui| {
                let name = RichText::new(display_name(&app.key));
                ui.label(if app.active { name.color(Color32::WHITE) } else { name.color(DIM) });
            })
            .response
            .on_hover_text(format!("{}\nDrag to another column to move it", app.key));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::ComboBox::from_id_salt(("move", &app.key)).selected_text("").width(18.0).show_ui(ui, |ui| {
                    for other in Category::ALL {
                        if other != cat && ui.selectable_label(false, format!("Move to {}", other.name())).clicked() {
                            moves.push((app.key.clone(), other));
                        }
                    }
                });
            });
        });
        let mut pct = config.app_volume(&app.key) * 100.0;
        ui.spacing_mut().slider_width = (ui.available_width() - 74.0).max(40.0);
        if ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).fixed_decimals(0).suffix("%")).changed() {
            config.app_volume.insert(app.key.clone(), pct / 100.0);
        }
        meter(ui, app.peak, color(cat).gamma_multiply(0.8));
    });
}

fn meter(ui: &mut egui::Ui, level: f32, col: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 2.0, Color32::from_rgb(0x34, 0x37, 0x3f));
    let mut fill = rect;
    fill.set_width(rect.width() * level.clamp(0.0, 1.0));
    p.rect_filled(fill, 2.0, col);
}

fn settings(ui: &mut egui::Ui, config: &mut Config, new_rule: &mut String) {
    egui::CollapsingHeader::new(RichText::new("Settings").strong()).id_salt("settings").show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label("New apps go to");
            egui::ComboBox::from_id_salt("unassigned").selected_text(config.unassigned.name()).show_ui(ui, |ui| {
                for c in Category::ALL {
                    ui.selectable_value(&mut config.unassigned, c, c.name());
                }
            });
        });
        ui.checkbox(&mut config.use_wheel, "Use the Arctis 7+ ChatMix wheel");
        ui.horizontal(|ui| {
            ui.label("Turning the wheel toward Chat also lowers");
            ui.checkbox(&mut config.wheel_moves_media, "Media");
            ui.checkbox(&mut config.wheel_moves_aux, "Aux");
        });
        ui.checkbox(&mut config.start_with_windows, "Start with Windows");
        ui.add_enabled(config.start_with_windows, egui::Checkbox::new(&mut config.start_hidden, "…in the notification area, without the window"));
    });
    egui::CollapsingHeader::new(RichText::new("Apps").strong()).id_salt("rules").show(ui, |ui| {
        ui.label(RichText::new("Where each app goes, also when it is not playing. Add a game before you start it.").color(DIM));
        ui.horizontal(|ui| {
            let resp = ui.add(egui::TextEdit::singleline(new_rule).hint_text("program.exe").desired_width(180.0));
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.button("Add").clicked() || enter) && !new_rule.trim().is_empty() {
                let mut key = new_rule.trim().to_lowercase();
                if !key.ends_with(".exe") {
                    key.push_str(".exe");
                }
                config.assign.insert(key, config.unassigned);
                new_rule.clear();
            }
        });
        let mut remove = None;
        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
            egui::Grid::new("rules-grid").num_columns(3).spacing([12.0, 4.0]).striped(true).show(ui, |ui| {
                let keys: Vec<AppKey> = config.assign.keys().cloned().collect();
                for key in keys {
                    ui.label(display_name(&key)).on_hover_text(&key);
                    let mut c = config.assign[&key];
                    egui::ComboBox::from_id_salt(("rule", &key)).selected_text(RichText::new(c.name()).color(color(c))).show_ui(ui, |ui| {
                        for o in Category::ALL {
                            ui.selectable_value(&mut c, o, o.name());
                        }
                    });
                    config.assign.insert(key.clone(), c);
                    if ui.small_button("✕").on_hover_text("Forget: it goes where new apps go").clicked() {
                        remove = Some(key);
                    }
                    ui.end_row();
                }
            });
        });
        if let Some(k) = remove {
            config.assign.remove(&k);
        }
    });
}
