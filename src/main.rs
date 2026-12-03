//! Hyper Ouie : réglages simples du casque HyperX Cloud III sous Linux, à la place
//! de NGENUITY (Windows seulement) : égaliseur avec préréglages, son
//! surround 7.1 virtuel, micro filtré et retour micro.

mod audio;
mod hid;
mod selfupdate;

use audio::{Devices, Settings};
use egui::{Color32, CornerRadius, Margin, RichText, Stroke};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BG: Color32 = Color32::from_rgb(0x17, 0x18, 0x1B);
const CARD: Color32 = Color32::from_rgb(0x21, 0x22, 0x26);
const CARD2: Color32 = Color32::from_rgb(0x2B, 0x2C, 0x31);
const LINE: Color32 = Color32::from_rgb(0x33, 0x35, 0x3B);
const TEXT: Color32 = Color32::from_rgb(0xF2, 0xF2, 0xF4);
const MUTED: Color32 = Color32::from_rgb(0xA0, 0xA3, 0xAB);
const ACCENT: Color32 = Color32::from_rgb(0x4F, 0xC8, 0xD3);
const ON_ACCENT: Color32 = Color32::from_rgb(0x08, 0x1C, 0x1F);
const WARM: Color32 = Color32::from_rgb(0xFF, 0xA9, 0x4D);
const HOT: Color32 = Color32::from_rgb(0xFF, 0x62, 0x62);

enum Job { Apply(Settings), LiveEq([f32; 10]), Sidetone(bool), InstallRule(Settings), MicTest(String) }

struct Msg { text: String, ok: bool }

struct Shared { spatial: std::sync::atomic::AtomicBool, dev: Mutex<Devices>, busy: AtomicUsize, msg: Mutex<Option<Msg>>, mic_test: Mutex<Option<Instant>> }

fn worker(rx: Receiver<Job>, sh: Arc<Shared>, ctx: egui::Context) {
    let mut pending: Option<Job> = None;
    loop {
        let job = match pending.take() { Some(j) => j, None => match rx.recv() { Ok(j) => j, Err(_) => return } };
        sh.busy.fetch_add(1, Ordering::SeqCst);
        ctx.request_repaint();
        let result: Option<Result<String, String>> = match job {
            Job::Apply(s) => Some(audio::apply(&s)),
            Job::LiveEq(mut eq) => {
                // Seule la dernière position des curseurs compte.
                while let Ok(j) = rx.try_recv() {
                    match j { Job::LiveEq(e) => eq = e, other => { pending = Some(other); break; } }
                }
                audio::live_eq(&eq).err().map(|e| Err(format!("Égaliseur : {e}")))
            }
            Job::Sidetone(on) => Some(match hid::set_sidetone(on) {
                Ok(()) => {
                    let d = audio::scan();
                    let s = audio::load();
                    if s.enabled { let _ = audio::write_unit(&s, &d); }
                    Ok(if on { "Retour micro activé : tu t'entends dans le casque.".into() } else { "Retour micro coupé.".into() })
                }
                Err(e) => Err(e.text()),
            }),
            Job::InstallRule(s) => Some(audio::install_rule().and_then(|_| {
                if s.sidetone { let _ = hid::set_sidetone(true); }
                if s.enabled { audio::apply(&s).map(|_| ()) } else { Ok(()) }
            }).map(|_| "C'est autorisé : Hyper Ouie peut régler le casque, et les effets suivent son branchement.".into())),
            Job::MicTest(src) => {
                *sh.mic_test.lock().unwrap() = Some(Instant::now());
                ctx.request_repaint();
                let r = audio::mic_test(&src, 5);
                *sh.mic_test.lock().unwrap() = None;
                r.err().map(Err)
            }
        };
        *sh.dev.lock().unwrap() = audio::scan();
        if let Some(r) = result {
            *sh.msg.lock().unwrap() = Some(match r { Ok(t) => Msg { text: t, ok: true }, Err(t) => Msg { text: t, ok: false } });
        }
        sh.busy.fetch_sub(1, Ordering::SeqCst);
        ctx.request_repaint();
    }
}

struct App {
    s: Settings,
    sh: Arc<Shared>,
    tx: Sender<Job>,
    save_at: Option<Instant>,
    fine: bool,
    test: TestHook,
    update: selfupdate::SelfUpdate,
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        style(&cc.egui_ctx);
        let s = audio::load();
        let sh = Arc::new(Shared { spatial: std::sync::atomic::AtomicBool::new(s.enabled && s.spatial), dev: Mutex::new(audio::scan()), busy: AtomicUsize::new(0), msg: Mutex::new(None), mic_test: Mutex::new(None) });
        let (tx, rx) = mpsc::channel();
        { let sh = sh.clone(); let ctx = cc.egui_ctx.clone(); std::thread::spawn(move || worker(rx, sh, ctx)); }
        {
            // Surveille le branchement du casque et la sortie choisie.
            let sh = sh.clone(); let ctx = cc.egui_ctx.clone();
            let demo = std::env::var_os("APP_DEMO").is_some();
            std::thread::spawn(move || {
                let mut done = std::collections::HashSet::new();
                loop {
                    if !demo && sh.spatial.load(Ordering::SeqCst) { audio::fix_streams(&mut done); } else { done.clear(); }
                    std::thread::sleep(Duration::from_secs(2));
                    if sh.busy.load(Ordering::SeqCst) == 0 { *sh.dev.lock().unwrap() = audio::scan(); ctx.request_repaint(); }
                }
            });
        }
        let mut s = s;
        let demo = std::env::var_os("APP_DEMO").is_some();
        if !demo { audio::set_upmix_dropins(s.enabled && s.spatial); }
        if demo {
            // Captures d'écran seulement : l'app paraît active, sans rien toucher au son.
            s = Settings { enabled: true, preset: "Jeux".into(), eq: audio::PRESETS[1].2, spatial: true, noise: true, agc: false, sidetone: true };
        }
        let fine = s.preset == "Perso" || demo;
        if !demo && s.enabled {
            let d = sh.dev.lock().unwrap().clone();
            if audio::conf_outdated(&s, &d) { let _ = tx.send(Job::Apply(s.clone())); }
        }
        App { s, sh, tx, save_at: None, fine, test: TestHook::default(), update: selfupdate::SelfUpdate::new() }
    }

    fn send(&self, j: Job) { let _ = self.tx.send(j); }

    fn apply(&mut self) {
        audio::save(&self.s);
        self.sh.spatial.store(self.s.enabled && self.s.spatial, Ordering::SeqCst);
        self.send(Job::Apply(self.s.clone()));
    }

    fn eq_changed(&mut self) {
        if self.s.enabled { self.send(Job::LiveEq(self.s.eq)); }
        self.save_at = Some(Instant::now());
    }
}

impl eframe::App for App {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) { self.update.relaunch_if_needed(); }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.save_at.is_some_and(|t| t.elapsed() > Duration::from_millis(600)) {
            audio::save(&self.s);
            // Le fichier PipeWire garde aussi les nouveaux gains pour le prochain démarrage.
            self.save_at = None;
            if self.s.enabled { let d = self.sh.dev.lock().unwrap().clone(); let s = self.s.clone(); std::thread::spawn(move || { let _ = audio::write_conf(&s, &d); }); }
        }
        if self.save_at.is_some() { ctx.request_repaint_after(Duration::from_millis(200)); }
        let mut dev = self.sh.dev.lock().unwrap().clone();
        if std::env::var_os("APP_DEMO").is_some() {
            dev.ouie_sink = true; dev.ouie_source = true; dev.rule_installed = true; dev.default_sink = audio::SINK.into();
        }
        let busy = self.sh.busy.load(Ordering::SeqCst) > 0;
        let testing = *self.sh.mic_test.lock().unwrap();
        if busy { ctx.request_repaint_after(Duration::from_millis(100)); }

        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(Margin::same(18))).show(ctx, |ui| {
            let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
            if let Some(y) = self.test.scroll { area = area.vertical_scroll_offset(y); }
            area.show(ui, |ui| {
                ui.set_max_width(ui.available_width() - 14.0);
                self.header(ui, &dev, busy);
                ui.add_space(10.0);
                self.effects_card(ui, &dev, busy);
                ui.add_space(10.0);
                ui.add_enabled_ui(self.s.enabled, |ui| self.sound_card(ui));
                ui.add_space(10.0);
                ui.add_enabled_ui(self.s.enabled, |ui| self.spatial_card(ui, busy));
                ui.add_space(10.0);
                self.mic_card(ui, &dev, busy, testing);
                ui.add_space(12.0);
                small(ui, "Ce modèle n'a pas de réduction de bruit active (ANC) dans les écouteurs : l'isolation est passive. La mise à jour du firmware du casque se fait seulement avec NGENUITY sous Windows.");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    small_inline(ui, format!("Version {}", env!("CARGO_PKG_VERSION")));
                    let label = if self.update.busy() { "Recherche…" } else { "Rechercher les mises à jour" };
                    if ui.add_enabled(!self.update.busy(), egui::Button::new(RichText::new(label).size(12.5)).small()).clicked() {
                        self.update.check_now(ui.ctx());
                    }
                    let mut auto = self.update.prefs.automatic;
                    if ui.checkbox(&mut auto, RichText::new("automatiquement").size(12.5).color(MUTED)).changed() {
                        self.update.prefs.automatic = auto;
                        self.update.prefs.save();
                    }
                });
            });
        });
        self.update.ui(ctx, ACCENT, ON_ACCENT, CARD2);
        self.test.ui(ctx);
    }
}

impl App {
    fn header(&mut self, ui: &mut egui::Ui, dev: &Devices, busy: bool) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Hyper Ouie Cloud III Bazzite").size(24.0).strong());
                small(ui, "Réglages du casque HyperX Cloud III");
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (txt, col) = if dev.plugged() { ("Casque branché", ACCENT) } else { ("Casque débranché", MUTED) };
                ui.label(RichText::new(txt).color(col).strong());
                dot(ui, col);
                if busy { ui.add(egui::Spinner::new().color(ACCENT)); }
            });
        });
        let msg = self.sh.msg.lock().unwrap().as_ref().map(|m| (m.text.clone(), m.ok));
        if let Some((text, ok)) = msg {
            ui.add_space(8.0);
            egui::Frame::new().fill(CARD2).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    dot(ui, if ok { ACCENT } else { WARM });
                    ui.add(egui::Label::new(RichText::new(text)).wrap());
                });
            });
        }
    }

    fn effects_card(&mut self, ui: &mut egui::Ui, dev: &Devices, busy: bool) {
        card(ui, "Effets", |ui| {
            let mut on = self.s.enabled;
            if switch_row(ui, &mut on, !busy && (dev.plugged() || self.s.enabled), "Activer Hyper Ouie",
                "Ajoute la sortie « Casque HyperX (Hyper Ouie) » avec tes réglages, et la choisit pour tout le son de l'ordinateur.") {
                self.s.enabled = on;
                *self.sh.msg.lock().unwrap() = None;
                self.apply();
            }
            if !dev.plugged() && !self.s.enabled {
                ui.add_space(4.0);
                ui.label(RichText::new("Branche le casque (prise USB) pour commencer.").color(WARM));
            }
            if self.s.enabled && !busy {
                ui.add_space(4.0);
                if !dev.plugged() {
                    small(ui, "En attente du casque : les effets reprendront quand tu le rebrancheras.");
                } else if !dev.ouie_sink {
                    ui.horizontal_wrapped(|ui| {
                        let txt = if dev.service_failed { "Les effets ont planté plusieurs fois : le son passe directement par le casque." } else { "Les effets ne tournent pas." };
                        ui.label(RichText::new(txt).color(WARM));
                        if ui.button("Relancer").clicked() { self.apply(); }
                    });
                } else if dev.default_sink != audio::SINK {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Une autre sortie son est choisie en ce moment.").color(WARM));
                        if ui.button("Repasser sur Hyper Ouie").clicked() { self.apply(); }
                    });
                } else {
                    ui.horizontal(|ui| { dot(ui, ACCENT); ui.label(RichText::new("Tout le son passe par Hyper Ouie.").color(ACCENT)); });
                }
                if dev.plugged() && !dev.rule_installed {
                    ui.add_space(6.0);
                    self.rule_box(ui, "Pour que les effets s'arrêtent et repartent tout seuls quand tu débranches et rebranches le casque, autorise Hyper Ouie une fois.");
                }
            }
        });
    }

    fn rule_box(&mut self, ui: &mut egui::Ui, why: &str) {
        egui::Frame::new().fill(CARD2).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(why).size(13.5)).wrap());
            ui.add_space(4.0);
            if big_button(ui, true, "Autoriser Hyper Ouie (mot de passe demandé une fois)", true) {
                self.send(Job::InstallRule(self.s.clone()));
            }
        });
    }

    fn sound_card(&mut self, ui: &mut egui::Ui) {
        card(ui, "Son", |ui| {
            let mut chosen = None;
            for row in audio::PRESETS.chunks(3) {
                ui.columns(3, |c| {
                    for (i, (name, _, eq)) in row.iter().enumerate() {
                        let sel = self.s.preset == *name;
                        let rt = RichText::new(*name).strong().color(if sel { ON_ACCENT } else { TEXT });
                        let mut b = egui::Button::new(rt).min_size(egui::vec2(c[i].available_width(), 38.0)).corner_radius(CornerRadius::same(10));
                        if sel { b = b.fill(ACCENT); }
                        if c[i].add(b).clicked() { chosen = Some((name.to_string(), *eq)); }
                    }
                });
            }
            if let Some((name, eq)) = chosen {
                self.s.preset = name;
                self.s.eq = eq;
                self.eq_changed();
            }
            let desc = audio::PRESETS.iter().find(|p| p.0 == self.s.preset).map(|p| p.1).unwrap_or("Ton propre réglage.");
            ui.add_space(2.0);
            small(ui, desc);
            ui.add_space(6.0);
            let label = if self.fine { "Masquer le réglage fin" } else { "Réglage fin (égaliseur)…" };
            if ui.add(egui::Button::new(RichText::new(label).color(ACCENT))).clicked() { self.fine = !self.fine; }
            if self.fine { self.equalizer(ui); }
        });
    }

    fn equalizer(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        let mut changed = false;
        let w = ui.available_width() / 10.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.spacing_mut().slider_width = 150.0;
            for (i, f) in audio::BANDS.iter().enumerate() {
                ui.allocate_ui_with_layout(egui::vec2(w, 210.0), egui::Layout::top_down(egui::Align::Center), |ui| {
                    let g = self.s.eq[i];
                    ui.label(RichText::new(if g == 0.0 { "0".into() } else { format!("{g:+.0}") }).size(12.5).color(if g == 0.0 { MUTED } else { ACCENT }));
                    let r = ui.add(egui::Slider::new(&mut self.s.eq[i], -audio::EQ_MAX..=audio::EQ_MAX).vertical().step_by(1.0).show_value(false));
                    if r.changed() { changed = true; }
                    if r.double_clicked() { self.s.eq[i] = 0.0; changed = true; }
                    let label = if *f >= 1000 { format!("{}k", f / 1000) } else { f.to_string() };
                    ui.label(RichText::new(label).size(12.0).color(MUTED));
                });
            }
        });
        ui.horizontal(|ui| {
            small(ui, "Graves à gauche, aigus à droite. Double-clic sur un curseur : remis à 0.");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Tout à 0").clicked() { self.s.eq = [0.0; 10]; changed = true; }
            });
        });
        if changed {
            self.s.preset = audio::PRESETS.iter().find(|p| p.2 == self.s.eq).map(|p| p.0.to_string()).unwrap_or("Perso".into());
            self.eq_changed();
        }
    }

    fn spatial_card(&mut self, ui: &mut egui::Ui, busy: bool) {
        card(ui, "Son 3D", |ui| {
            let mut on = self.s.spatial;
            if switch_row(ui, &mut on, !busy, "Son surround 7.1 virtuel",
                "Les jeux et les films voient un casque 7.1 : chaque son est placé autour de toi (devant, côtés, derrière), comme le DTS de NGENUITY.") {
                self.s.spatial = on;
                self.apply();
            }
            if self.s.spatial {
                ui.add_space(2.0);
                small(ui, "Dans les options audio du jeu, choisis « 7.1 » ou « Home cinéma » (pas « Casque », sinon le jeu ferait son propre 3D en plus). Les vidéos et la musique en stéréo restent en stéréo, placées devant toi comme deux enceintes.");
            }
        });
    }

    fn mic_card(&mut self, ui: &mut egui::Ui, dev: &Devices, busy: bool, testing: Option<Instant>) {
        card(ui, "Micro", |ui| {
            ui.add_enabled_ui(self.s.enabled, |ui| {
                let mut on = self.s.noise;
                if switch_row(ui, &mut on, !busy, "Réduction du bruit", "Enlève clavier, ventilateur et bruits de fond de ta voix.") {
                    self.s.noise = on;
                    self.apply();
                }
                ui.add_space(6.0);
                let mut on = self.s.agc;
                if switch_row(ui, &mut on, !busy, "Volume de voix automatique", "Garde ta voix au même niveau, que tu parles doucement ou fort.") {
                    self.s.agc = on;
                    self.apply();
                }
            });
            ui.add_space(8.0);
            let src = if self.s.enabled && self.s.mic_filter() && dev.ouie_source { Some(audio::SOURCE.to_string()) } else { dev.source.clone() };
            ui.horizontal(|ui| {
                match testing {
                    Some(t) => {
                        let left = 5.0 - t.elapsed().as_secs_f32();
                        let txt = if left > 0.0 { format!("Parle maintenant… {:.0} s", left.ceil()) } else { "Écoute ce que les autres entendent…".into() };
                        let col = if left > 0.0 { HOT } else { ACCENT };
                        dot(ui, col);
                        ui.label(RichText::new(txt).color(col).strong());
                        ui.ctx().request_repaint_after(Duration::from_millis(200));
                    }
                    None => {
                        if big_button(ui, src.is_some() && !busy, "Tester le micro", false) {
                            if let Some(s) = src { self.send(Job::MicTest(s)); }
                        }
                        small(ui, "Enregistre 5 s puis te les fait réécouter.");
                    }
                }
            });
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(4.0);
            let mut on = self.s.sidetone;
            if switch_row(ui, &mut on, !busy && dev.plugged() && dev.rule_installed, "Retour micro",
                "T'entendre dans le casque quand tu parles, pour ne pas crier.") {
                self.s.sidetone = on;
                audio::save(&self.s);
                self.send(Job::Sidetone(on));
            }
            if dev.plugged() && !dev.rule_installed {
                ui.add_space(6.0);
                self.rule_box(ui, "Pour régler le retour micro, Hyper Ouie doit pouvoir parler au casque. Il faut l'autoriser une seule fois.");
            }
        });
    }
}

// ---------------------------------------------------------------- widgets

fn style(ctx: &egui::Context) {
    let mut s = (*ctx.style()).clone();
    s.visuals = egui::Visuals::dark();
    let v = &mut s.visuals;
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0_f32, ON_ACCENT);
    v.slider_trailing_fill = true;
    v.clip_rect_margin = 0.0;
    v.widgets.inactive.bg_fill = CARD2;
    v.widgets.inactive.weak_bg_fill = CARD2;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINE);
    v.widgets.inactive.corner_radius = CornerRadius::same(8);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x36, 0x38, 0x3E);
    v.widgets.hovered.bg_fill = Color32::from_rgb(0x36, 0x38, 0x3E);
    v.widgets.hovered.corner_radius = CornerRadius::same(8);
    v.widgets.active.corner_radius = CornerRadius::same(8);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    s.spacing.item_spacing = egui::vec2(10.0, 8.0);
    s.spacing.button_padding = egui::vec2(14.0, 8.0);
    s.spacing.slider_rail_height = 8.0;
    s.spacing.interact_size.y = 26.0;
    for (ts, size) in [(egui::TextStyle::Body, 15.0), (egui::TextStyle::Button, 15.0), (egui::TextStyle::Small, 12.5)] {
        if let Some(f) = s.text_styles.get_mut(&ts) { f.size = size; }
    }
    ctx.set_style(s);
}

fn card<R>(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new().fill(CARD).stroke(Stroke::new(1.0_f32, LINE)).corner_radius(CornerRadius::same(14)).inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title.to_uppercase()).size(12.0).color(MUTED).strong());
            ui.add_space(6.0);
            add(ui)
        }).inner
}

fn small(ui: &mut egui::Ui, text: impl Into<String>) { ui.add(egui::Label::new(RichText::new(text).size(12.5).color(MUTED)).wrap()); }

fn small_inline(ui: &mut egui::Ui, text: impl Into<String>) { ui.label(RichText::new(text).size(12.5).color(MUTED)); }

fn big_button(ui: &mut egui::Ui, enabled: bool, text: &str, primary: bool) -> bool {
    let rt = RichText::new(text).strong().color(if primary { ON_ACCENT } else { TEXT });
    let mut b = egui::Button::new(rt).min_size(egui::vec2(0.0, 38.0)).corner_radius(CornerRadius::same(10));
    if primary { b = b.fill(ACCENT); }
    ui.add_enabled(enabled, b).clicked()
}

/// Interrupteur façon téléphone.
fn switch(ui: &mut egui::Ui, on: &mut bool, enabled: bool) -> bool {
    let size = egui::vec2(46.0, 26.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    if enabled && resp.clicked() { *on = !*on; resp.mark_changed(); }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let off_col = if enabled { Color32::from_rgb(0x45, 0x47, 0x4E) } else { CARD2 };
    let bg = lerp_color(off_col, if enabled { ACCENT } else { Color32::from_rgb(0x2E, 0x5E, 0x63) }, t);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(13), bg);
    let x = egui::lerp(rect.left() + 13.0..=rect.right() - 13.0, t);
    p.circle_filled(egui::pos2(x, rect.center().y), 10.0, if enabled { Color32::WHITE } else { MUTED });
    resp.changed()
}

/// Pastille de couleur (les polices d'egui n'ont pas « ● »).
fn dot(ui: &mut egui::Ui, col: Color32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 16.0), egui::Sense::hover());
    ui.painter().circle_filled(r.center(), 5.0, col);
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Titre + explication à gauche, interrupteur à droite. Toute la ligne est cliquable.
fn switch_row(ui: &mut egui::Ui, on: &mut bool, enabled: bool, title: &str, desc: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let w = ui.available_width() - 60.0;
        let r = ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(w);
            ui.label(RichText::new(title).strong().color(if enabled { TEXT } else { MUTED }));
            small(ui, desc);
        }).response;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if switch(ui, on, enabled) { changed = true; }
        });
        if enabled && !changed && r.interact(egui::Sense::click()).clicked() { *on = !*on; changed = true; }
    });
    changed
}

// ---------------------------------------------------------------- tests

/// Pour les tests seulement : `APP_SCREENSHOT=/chemin.png` enregistre une
/// capture après `APP_SCREENSHOT_DELAY` s (3 par défaut) puis ferme l'app.
struct TestHook { path: Option<String>, delay: f32, start: Instant, requested: bool, scroll: Option<f32> }

impl Default for TestHook {
    fn default() -> Self {
        TestHook {
            path: std::env::var("APP_SCREENSHOT").ok().filter(|s| !s.is_empty()),
            delay: std::env::var("APP_SCREENSHOT_DELAY").ok().and_then(|s| s.parse().ok()).unwrap_or(3.0),
            start: Instant::now(), requested: false,
            scroll: std::env::var("APP_SCREENSHOT_SCROLL").ok().and_then(|s| s.parse().ok()),
        }
    }
}

impl TestHook {
    fn ui(&mut self, ctx: &egui::Context) {
        let Some(path) = self.path.clone() else { return };
        if !self.requested && self.start.elapsed().as_secs_f32() >= self.delay {
            self.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        ctx.request_repaint_after(Duration::from_millis(200));
        let shot = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
        if let Some(img) = shot {
            let [w, h] = img.size;
            let raw: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, raw) { let _ = buf.save(&path); }
            self.path = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

fn main() -> eframe::Result {
    // Appelé par le service au branchement du casque : remet le retour micro.
    if std::env::args().any(|a| a == "--retour-micro") {
        let s = audio::load();
        if s.sidetone {
            std::thread::sleep(Duration::from_secs(1));
            if let Err(e) = hid::set_sidetone(true) { eprintln!("{}", e.text()); }
        }
        return Ok(());
    }
    let icon = image::load_from_memory(include_bytes!("../resources/icon.png")).ok().map(|i| {
        let i = i.to_rgba8();
        let (w, h) = i.dimensions();
        egui::IconData { rgba: i.into_raw(), width: w, height: h }
    });
    let tall = std::env::var_os("APP_SCREENSHOT").is_some();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Hyper Ouie Cloud III Bazzite").with_app_id("hyperouie").with_inner_size([600.0, if tall { 1300.0 } else { 860.0 }]).with_min_inner_size([520.0, 560.0]);
    if let Some(i) = icon { viewport = viewport.with_icon(i); }
    let options = eframe::NativeOptions { viewport, renderer: eframe::Renderer::Glow, vsync: true, ..Default::default() };
    eframe::run_native("Hyper Ouie Cloud III Bazzite", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
