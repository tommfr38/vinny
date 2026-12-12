//! Vinny Settings: a standalone window laid out like Vencord's settings, so
//! people coming from Vencord find everything where they expect it. It moves
//! inside Discord's own settings once Vinny has UI hooks in Phoenix.
//!
//! Sections (Vencord's, minus Donate): Vinny, Plugins, Themes, Updater,
//! Backup & Restore. Colors are Discord's dark theme.

use super::settings;
use eframe::egui::{self, Color32, CornerRadius, RichText, ScrollArea, Stroke, TextEdit};
use serde_json::Value;
use std::{collections::HashMap, path::PathBuf};
use vinny::core::{OptKind, Runtime};
use vinny::themes::Themes;
use vinny_loader::native::{NativeHost, load_store, save_store};

// Discord dark theme.
const BG: Color32 = Color32::from_rgb(0x31, 0x33, 0x38); // content
const SIDEBAR: Color32 = Color32::from_rgb(0x2b, 0x2d, 0x31);
const CARD: Color32 = Color32::from_rgb(0x2b, 0x2d, 0x31);
const BORDER: Color32 = Color32::from_rgb(0x1e, 0x1f, 0x22);
const BRAND: Color32 = Color32::from_rgb(0x58, 0x65, 0xf2);
const GREEN: Color32 = Color32::from_rgb(0x23, 0xa5, 0x5a);
const TEXT: Color32 = Color32::from_rgb(0xdb, 0xde, 0xe1);
const MUTED: Color32 = Color32::from_rgb(0x94, 0x9b, 0xa4);
const HEADER: Color32 = Color32::from_rgb(0xb5, 0xba, 0xc1);
const WARN: Color32 = Color32::from_rgb(0xf0, 0xb2, 0x32);

const STORE_THEMES: &str = "vinny.themes";
const NOT_YET: &str = "Can't run yet: it needs a part of Discord Vinny hasn't hooked yet. Your choice is saved for when it can.";

pub fn open(dir: PathBuf) -> Result<(), String> {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../../icons/out/vinny-logo-128.png")).map_err(|e| e.to_string())?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1060., 720.]).with_min_inner_size([820., 520.]).with_icon(icon.clone()),
        ..Default::default()
    };
    eframe::run_native("Vinny Settings", options, Box::new(move |cc| {
        style(&cc.egui_ctx);
        let logo = cc.egui_ctx.load_texture("Vinny", egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba), Default::default());
        Ok(Box::new(Window::new(dir, logo)?))
    })).map_err(|e| e.to_string())
}

fn style(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::dark());
    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8., 8.);
        s.spacing.button_padding = egui::vec2(14., 7.);
        s.visuals.override_text_color = Some(TEXT);
        s.visuals.panel_fill = BG;
        s.visuals.window_fill = BG;
        s.visuals.extreme_bg_color = BORDER; // text inputs
        s.visuals.selection.bg_fill = BRAND;
        s.visuals.hyperlink_color = Color32::from_rgb(0x00, 0xa8, 0xfc);
        s.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(0x4e, 0x50, 0x58);
        s.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x6d, 0x6f, 0x78);
        for w in [&mut s.visuals.widgets.inactive, &mut s.visuals.widgets.hovered, &mut s.visuals.widgets.active] { w.corner_radius = CornerRadius::same(4); }
        for font in s.text_styles.values_mut() { font.size += 1.5; }
    });
}

#[derive(PartialEq, Eq, Copy, Clone, Debug)]
pub enum Tab { Vinny, Plugins, Themes, Updater, Backup }

impl Tab {
    const ALL: [Tab; 5] = [Tab::Vinny, Tab::Plugins, Tab::Themes, Tab::Updater, Tab::Backup];
    fn label(self) -> &'static str {
        match self { Tab::Vinny => "Vinny", Tab::Plugins => "Plugins", Tab::Themes => "Themes", Tab::Updater => "Updater", Tab::Backup => "Backup & Restore" }
    }
}

/// Vencord's "Filter by Type".
#[derive(PartialEq, Eq, Copy, Clone, Debug)]
pub enum Filter { All, Enabled, Disabled }

impl Filter {
    fn label(self) -> &'static str { match self { Filter::All => "Show All", Filter::Enabled => "Show Enabled", Filter::Disabled => "Show Disabled" } }
}

#[derive(PartialEq, Eq, Copy, Clone, Debug)]
enum ThemeTab { Local, Online }

/// The plugin settings modal: unsaved edits until "Save & Close".
struct Modal { plugin: &'static str, edits: HashMap<&'static str, String> }

pub struct Window {
    dir: PathBuf,
    logo: egui::TextureHandle,
    runtime: Runtime,
    available: Vec<&'static str>,
    pub tab: Tab,
    pub filter: Filter,
    pub query: String,
    modal: Option<Modal>,
    themes: Themes,
    theme_tab: ThemeTab,
    online_draft: String,
    css_draft: String,
    notice: Option<Result<String, String>>,
}

impl Window {
    pub fn new(dir: PathBuf, logo: egui::TextureHandle) -> Result<Self, String> {
        // Which plugins can run on Vinny's own hooks: start each against the native host.
        let mut probe = Runtime::new(vinny::plugins::all());
        let mut host = NativeHost::probe();
        let names: Vec<_> = probe.plugins().map(|p| p.name).collect();
        for name in names { probe.set_enabled(&mut host, name, true); }
        let available = probe.plugins().filter(|p| p.running).map(|p| p.name).collect();
        let (store, saved) = load_store(&dir.join("storage.json"))?;
        let mut runtime = Runtime::new(vinny::plugins::all());
        runtime.load(&saved);
        let themes = Themes::load(&store.get(STORE_THEMES).and_then(|t| serde_json::from_str(t).ok()).unwrap_or(Value::Null));
        let online_draft = themes.online.join("\n");
        let css_draft = themes.quick_css.clone();
        Ok(Self { dir, logo, runtime, available, tab: Tab::Plugins, filter: Filter::All, query: String::new(), modal: None, themes, theme_tab: ThemeTab::Local, online_draft, css_draft, notice: None })
    }

    /// Plugins shown in the grid, in Vencord's order (by name).
    pub fn matches(&self) -> Vec<&'static str> {
        let q = self.query.trim().to_lowercase();
        let mut list: Vec<_> = self.runtime.plugins().filter(|p| {
            let by_type = match self.filter { Filter::All => true, Filter::Enabled => p.enabled, Filter::Disabled => !p.enabled };
            by_type && (q.is_empty() || p.name.to_lowercase().contains(&q) || p.description.to_lowercase().contains(&q))
        }).map(|p| p.name).collect();
        list.sort_unstable_by_key(|n| n.to_lowercase());
        list
    }

    fn reload(&mut self) -> Result<(), String> {
        let mut runtime = Runtime::new(vinny::plugins::all());
        runtime.load(&load_store(&self.dir.join("storage.json"))?.1);
        self.runtime = runtime;
        Ok(())
    }

    /// One settings change, through the same validated path as the `vinny` command.
    pub fn apply(&mut self, args: &[&str]) -> Result<(), String> {
        settings::command(&self.dir, args)?;
        self.reload()
    }

    fn save_themes(&mut self) -> Result<(), String> {
        let path = self.dir.join("storage.json");
        let (mut store, _) = load_store(&path)?;
        store.insert(STORE_THEMES.into(), self.themes.save().to_string());
        save_store(&path, &store).map_err(|e| e.to_string())
    }

    pub fn draw(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("sections").exact_width(232.).resizable(false)
            .frame(egui::Frame::new().fill(SIDEBAR).inner_margin(egui::Margin { left: 20, right: 10, top: 24, bottom: 12 }))
            .show(ctx, |ui| self.sidebar(ui));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin { left: 40, right: 40, top: 28, bottom: 20 }))
            .show(ctx, |ui| {
                ui.label(RichText::new(self.tab.label()).size(22.).strong().color(Color32::WHITE));
                ui.add_space(12.);
                ScrollArea::vertical().id_salt(self.tab.label()).auto_shrink([false; 2]).show(ui, |ui| match self.tab {
                    Tab::Vinny => self.vinny_tab(ui),
                    Tab::Plugins => self.plugins_tab(ui),
                    Tab::Themes => self.themes_tab(ui),
                    Tab::Updater => self.updater_tab(ui),
                    Tab::Backup => self.backup_tab(ui),
                });
            });
        self.plugin_modal(ctx);
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.image((self.logo.id(), egui::vec2(28., 28.)));
            ui.label(RichText::new("VINNY SETTINGS").size(12.).strong().color(HEADER));
        });
        ui.add_space(6.);
        for tab in Tab::ALL {
            // Discord's sidebar rows: left-aligned text, rounded highlight.
            let selected = self.tab == tab;
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.), egui::Sense::click());
            let fill = if selected { Color32::from_rgb(0x40, 0x42, 0x49) } else if resp.hovered() { Color32::from_rgb(0x35, 0x37, 0x3c) } else { Color32::TRANSPARENT };
            ui.painter().rect_filled(rect, 4., fill);
            let color = if selected || resp.hovered() { Color32::WHITE } else { MUTED };
            ui.painter().text(rect.left_center() + egui::vec2(10., 0.), egui::Align2::LEFT_CENTER, tab.label(), egui::FontId::proportional(16.), color);
            if resp.clicked() { self.tab = tab; }
            ui.add_space(2.);
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.label(RichText::new(format!("Vinny {}", vinny::VERSION)).size(12.).color(MUTED));
        });
    }

    fn heading(ui: &mut egui::Ui, text: &str) {
        ui.add_space(10.);
        ui.label(RichText::new(text.to_uppercase()).size(12.).strong().color(HEADER));
        ui.add_space(2.);
    }

    fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
        egui::Frame::new().fill(CARD).stroke(Stroke::new(1.0_f32, BORDER)).corner_radius(8).inner_margin(16).show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    }

    fn notice(&self, ui: &mut egui::Ui) {
        match &self.notice {
            Some(Ok(t)) => { ui.colored_label(GREEN, t); }
            Some(Err(e)) => { ui.colored_label(Color32::from_rgb(0xf2, 0x3f, 0x43), e); }
            None => {}
        }
    }

    // ---------------------------------------------------------------- Vinny

    fn vinny_tab(&mut self, ui: &mut egui::Ui) {
        Self::heading(ui, "Quick Actions");
        ui.horizontal_wrapped(|ui| {
            if ui.button("Edit QuickCSS").clicked() { self.tab = Tab::Themes; self.theme_tab = ThemeTab::Local; }
            if ui.button("Open Settings Folder").clicked() { let _ = std::process::Command::new("/usr/bin/open").arg(&self.dir).spawn(); }
            if ui.button("Open Log").clicked() { let _ = std::process::Command::new("/usr/bin/open").arg(self.dir.join("loader.log")).spawn(); }
        });
        Self::heading(ui, "Settings");
        let mut on = self.themes.quick_css_on;
        if ui.checkbox(&mut on, "Enable Custom CSS").changed() {
            self.themes.quick_css_on = on;
            self.notice = Some(self.save_themes().map(|_| "Saved".into()));
        }
        ui.add_space(12.);
        Self::card(ui, |ui| {
            ui.label(RichText::new("How Vinny runs").strong());
            ui.label(RichText::new("Start Discord with Vinny from ~/Library/Application Support/Vinny/vinny. Changes here reach a running Discord within a couple of seconds.").color(MUTED));
        });
        self.notice(ui);
    }

    // ---------------------------------------------------------------- Plugins

    fn plugins_tab(&mut self, ui: &mut egui::Ui) {
        Self::card(ui, |ui| {
            ui.label(RichText::new("Plugin Management").strong().color(Color32::WHITE));
            ui.label("Press the cog wheel or info icon to get more info on a plugin");
            ui.label("Plugins with a cog wheel have settings you can modify!");
        });
        Self::heading(ui, "Filters");
        ui.add(TextEdit::singleline(&mut self.query).hint_text("Search for a plugin...").desired_width(f32::INFINITY));
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("filter").selected_text(self.filter.label()).width(200.).show_ui(ui, |ui| {
                for f in [Filter::All, Filter::Enabled, Filter::Disabled] { ui.selectable_value(&mut self.filter, f, f.label()); }
            });
        });
        Self::heading(ui, "Plugins");
        let list = self.matches();
        if list.is_empty() {
            ui.label(RichText::new("No plugins meet the search criteria.").color(MUTED));
            return;
        }
        let mut action: Option<(bool, &'static str)> = None;
        let mut open_modal = None;
        // Vencord's grid: equal-width cards, as many columns as fit (min 300 px).
        let gap = 12.;
        let avail = ui.available_width();
        let columns = (((avail + gap) / (300. + gap)).floor() as usize).clamp(1, 3);
        let card_w = (avail - gap * (columns as f32 - 1.)) / columns as f32;
        for row in list.chunks(columns) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for name in row {
                    let Some(p) = self.runtime.plugins().find(|p| p.name == *name) else { continue };
                    let ready = self.available.contains(name);
                    let (enabled, description, has_settings) = (p.enabled, p.description, !p.options.is_empty());
                    let card = ui.allocate_ui_with_layout(egui::vec2(card_w, 92.), egui::Layout::top_down(egui::Align::Min), |ui| {
                        egui::Frame::new().fill(CARD).stroke(Stroke::new(1.0_f32, BORDER)).corner_radius(8).inner_margin(14).show(ui, |ui| {
                            ui.set_width(card_w - 30.);
                            ui.set_height(62.);
                            ui.horizontal(|ui| {
                                let controls = 40. + 22. + 2. * ui.spacing().item_spacing.x;
                                let name_w = (ui.available_width() - controls).max(40.);
                                ui.allocate_ui_with_layout(egui::vec2(name_w, 24.), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                    ui.add(egui::Label::new(RichText::new(*name).strong().size(16.).color(if ready { Color32::WHITE } else { MUTED })).truncate().selectable(false));
                                });
                                let icon = if has_settings { "⚙" } else { "ℹ" };
                                if ui.add(egui::Button::new(RichText::new(icon).size(17.).color(HEADER)).frame(false)).on_hover_text(if has_settings { "Settings" } else { "Info" }).clicked() {
                                    open_modal = Some(*name);
                                }
                                let mut on = enabled;
                                if toggle(ui, &mut on).changed() { action = Some((on, name)); }
                            });
                            ui.add(egui::Label::new(RichText::new(description).color(MUTED).size(13.5)).wrap().selectable(false));
                        });
                    }).response;
                    if !ready { card.on_hover_text(NOT_YET); }
                }
            });
            ui.add_space(gap);
        }
        if let Some((on, name)) = action {
            self.notice = Some(self.apply(&[if on { "enable" } else { "disable" }, name]).map(|_| format!("{name} {}", if on { "enabled" } else { "disabled" })));
        }
        if let Some(name) = open_modal { self.modal = Some(Modal { plugin: name, edits: HashMap::new() }); }
        ui.add_space(8.);
        self.notice(ui);
    }

    fn plugin_modal(&mut self, ctx: &egui::Context) {
        let Some(modal) = self.modal.as_mut() else { return };
        let name = modal.plugin;
        let Some(p) = self.runtime.plugins().find(|p| p.name == name) else { self.modal = None; return };
        let ready = self.available.contains(&name);
        let (mut close, mut save) = (false, false);
        // Dim the page behind, like Discord's modals.
        egui::Area::new(egui::Id::new("dim")).order(egui::Order::Middle).fixed_pos(egui::Pos2::ZERO).show(ctx, |ui| {
            let r = ctx.screen_rect();
            ui.painter().rect_filled(r, 0., Color32::from_black_alpha(170));
            if ui.allocate_rect(r, egui::Sense::click()).clicked() { close = true; }
        });
        egui::Window::new(name).id(egui::Id::new("plugin-modal")).order(egui::Order::Foreground).collapsible(false).resizable(false).title_bar(false)
            .anchor(egui::Align2::CENTER_CENTER, [0., 0.]).fixed_size([520., 0.])
            .frame(egui::Frame::new().fill(BG).corner_radius(8).inner_margin(20).stroke(Stroke::new(1.0_f32, BORDER)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(name).size(20.).strong().color(Color32::WHITE));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new("✕").size(16.)).frame(false)).clicked() { close = true; }
                    });
                });
                ui.add_space(6.);
                ui.label(RichText::new("ABOUT").size(12.).strong().color(HEADER));
                ui.label(p.description);
                if let Some(v) = p.vencord { ui.label(RichText::new(format!("Vinny's version of Vencord's {v}")).color(MUTED).size(13.)); }
                if !ready { ui.add_space(4.); ui.colored_label(WARN, NOT_YET); }
                ui.add_space(10.);
                ui.label(RichText::new("SETTINGS").size(12.).strong().color(HEADER));
                if p.options.is_empty() {
                    ui.label(RichText::new("There are no settings for this plugin.").color(MUTED));
                }
                ScrollArea::vertical().max_height(380.).show(ui, |ui| {
                    for opt in &p.options {
                        let current = p.config.get(opt.key).cloned().unwrap_or(Value::Null);
                        let saved_text = current.as_str().map(str::to_owned).unwrap_or_else(|| current.to_string());
                        let value = modal.edits.entry(opt.key).or_insert(saved_text);
                        ui.add_space(4.);
                        match &opt.kind {
                            OptKind::Bool(_) => {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(opt.title).strong());
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let mut on = value == "true";
                                        if toggle(ui, &mut on).changed() { *value = on.to_string(); }
                                    });
                                });
                            }
                            OptKind::Select { options, .. } => {
                                ui.label(RichText::new(opt.title).strong());
                                let shown = options.iter().find(|o| o.0 == value.as_str()).map_or(value.clone(), |o| o.1.to_string());
                                egui::ComboBox::from_id_salt(opt.key).selected_text(shown).width(ui.available_width()).show_ui(ui, |ui| {
                                    for &(id, label) in *options { if ui.selectable_label(value == id, label).clicked() { *value = id.into(); } }
                                });
                            }
                            kind => {
                                ui.label(RichText::new(opt.title).strong());
                                let edit = if matches!(kind, OptKind::Multiline(_)) { TextEdit::multiline(value).desired_rows(4) } else { TextEdit::singleline(value) };
                                ui.add(edit.desired_width(f32::INFINITY));
                            }
                        }
                        if !opt.description.is_empty() { ui.label(RichText::new(opt.description).color(MUTED).size(13.)); }
                        ui.separator();
                    }
                });
                ui.add_space(8.);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new("Save & Close").color(Color32::WHITE)).fill(BRAND)).clicked() { save = true; }
                    if ui.add(egui::Button::new("Cancel").frame(false)).clicked() { close = true; }
                });
            });
        if save {
            let edits: Vec<(&'static str, String)> = self.modal.take().map(|m| m.edits.into_iter().collect()).unwrap_or_default();
            let mut result = Ok(format!("Saved {name}"));
            for (key, value) in edits {
                let unchanged = self.runtime.plugins().find(|p| p.name == name).and_then(|p| p.config.get(key).cloned())
                    .is_some_and(|v| v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string()) == value);
                if unchanged { continue; }
                let value = if value == "true" { "on".to_string() } else if value == "false" { "off".to_string() } else { value };
                if let Err(e) = self.apply(&["set", name, key, &value]) { result = Err(format!("{key}: {e}")); break; }
            }
            self.notice = Some(result);
        } else if close {
            self.modal = None;
        }
    }

    // ---------------------------------------------------------------- Themes

    fn themes_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (t, label) in [(ThemeTab::Local, "Local Themes"), (ThemeTab::Online, "Online Themes")] {
                let sel = self.theme_tab == t;
                let text = RichText::new(label).color(if sel { Color32::WHITE } else { MUTED });
                if ui.add(egui::Button::new(text).fill(if sel { Color32::from_rgb(0x40, 0x42, 0x49) } else { Color32::TRANSPARENT })).clicked() { self.theme_tab = t; }
            }
        });
        ui.add_space(8.);
        match self.theme_tab {
            ThemeTab::Local => {
                Self::card(ui, |ui| {
                    ui.label(RichText::new("Find Themes:").strong());
                    ui.label(RichText::new("Put .css theme files in the themes folder. They apply once Vinny can draw inside Discord.").color(MUTED));
                });
                ui.add_space(6.);
                let themes_dir = self.dir.join("themes");
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Open Themes Folder").clicked() {
                        let _ = std::fs::create_dir_all(&themes_dir);
                        let _ = std::process::Command::new("/usr/bin/open").arg(&themes_dir).spawn();
                    }
                });
                Self::heading(ui, "QuickCSS");
                let mut on = self.themes.quick_css_on;
                if ui.checkbox(&mut on, "Enable Custom CSS").changed() { self.themes.quick_css_on = on; self.notice = Some(self.save_themes().map(|_| "Saved".into())); }
                ui.add(TextEdit::multiline(&mut self.css_draft).code_editor().desired_rows(12).desired_width(f32::INFINITY).hint_text("/* your CSS */"));
                if self.css_draft != self.themes.quick_css && ui.button("Save QuickCSS").clicked() {
                    self.themes.quick_css = self.css_draft.clone();
                    self.notice = Some(self.save_themes().map(|_| "Saved QuickCSS".into()));
                }
            }
            ThemeTab::Online => {
                Self::card(ui, |ui| {
                    ui.label(RichText::new("Paste links to css files here").strong());
                    ui.label(RichText::new("One link per line. Only https links. GitHub file links are turned into raw links.").color(MUTED));
                });
                ui.add_space(6.);
                ui.add(TextEdit::multiline(&mut self.online_draft).desired_rows(8).desired_width(f32::INFINITY).hint_text("https://..."));
                if ui.button("Save").clicked() {
                    let mut next = self.themes.clone();
                    next.online.clear();
                    let mut bad = vec![];
                    for line in self.online_draft.lines().map(str::trim).filter(|l| !l.is_empty()) {
                        if next.add_online(line).is_err() { bad.push(line.to_string()); }
                    }
                    if bad.is_empty() {
                        self.themes = next;
                        self.online_draft = self.themes.online.join("\n");
                        self.notice = Some(self.save_themes().map(|_| "Saved online themes".into()));
                    } else {
                        self.notice = Some(Err(format!("Not a valid https link: {}", bad.join(", "))));
                    }
                }
            }
        }
        self.notice(ui);
    }

    // ---------------------------------------------------------------- Updater, Backup

    fn updater_tab(&mut self, ui: &mut egui::Ui) {
        Self::card(ui, |ui| {
            ui.label(RichText::new(format!("Vinny {}", vinny::VERSION)).strong().color(Color32::WHITE));
            ui.label(RichText::new("Vinny is built from source. To update: pull the repository, then run cargo xtask install.").color(MUTED));
        });
        Self::heading(ui, "Discord");
        ui.label(RichText::new("After Discord updates, Vinny rebuilds its copy of Discord on the next start by itself.").color(MUTED));
    }

    fn backup_tab(&mut self, ui: &mut egui::Ui) {
        Self::card(ui, |ui| {
            ui.label(RichText::new("Backup & Restore").strong().color(Color32::WHITE));
            ui.label(RichText::new("Export saves your plugin settings and themes to your Downloads folder. Import reads them back from there.").color(MUTED));
        });
        ui.add_space(8.);
        let backup = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Downloads/vinny-settings-backup.json");
        ui.horizontal(|ui| {
            if ui.button("Export Settings").clicked() {
                self.notice = Some(std::fs::copy(self.dir.join("storage.json"), &backup).map(|_| format!("Exported to {}", backup.display())).map_err(|e| e.to_string()));
            }
            if ui.button("Import Settings").clicked() {
                // Validate before replacing anything.
                self.notice = Some(load_store(&backup).and_then(|(store, _)| save_store(&self.dir.join("storage.json"), &store).map_err(|e| e.to_string()))
                    .and_then(|_| self.reload()).map(|_| "Imported settings".to_string()));
                if let Ok((store, _)) = load_store(&self.dir.join("storage.json")) {
                    self.themes = Themes::load(&store.get(STORE_THEMES).and_then(|t| serde_json::from_str(t).ok()).unwrap_or(Value::Null));
                    self.online_draft = self.themes.online.join("\n");
                    self.css_draft = self.themes.quick_css.clone();
                }
            }
        });
        self.notice(ui);
    }
}

/// Discord's switch: a green pill when on.
fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let size = egui::vec2(40., 24.);
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    if response.clicked() { *on = !*on; response.mark_changed(); }
    let t = ui.ctx().animate_bool_responsive(response.id, *on);
    let bg = if *on { GREEN } else { Color32::from_rgb(0x80, 0x84, 0x8e) };
    ui.painter().rect_filled(rect, 12., bg);
    let x = egui::lerp((rect.left() + 12.)..=(rect.right() - 12.), t);
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 9., Color32::WHITE);
    response
}

impl eframe::App for Window {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) { self.draw(ctx); }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &egui::Context, w: &mut Window) {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1060., 720.))), ..Default::default() };
        let out = ctx.run(input, |ctx| w.draw(ctx));
        assert!(!out.shapes.is_empty());
    }

    #[test]
    fn every_section_renders_and_plugins_filter_like_vencord() {
        let ctx = egui::Context::default();
        style(&ctx);
        let logo = ctx.load_texture("test", egui::ColorImage::new([2, 2], BRAND), Default::default());
        let dir = std::env::temp_dir().join(format!("vinny-window-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut w = Window::new(dir.clone(), logo).unwrap();
        for tab in Tab::ALL { w.tab = tab; frame(&ctx, &mut w); }
        w.tab = Tab::Plugins;
        assert_eq!(w.matches().len(), 57);
        assert_eq!(w.matches()[0], "AccountAge", "sorted by name, like Vencord");
        w.query = "relationship".into();
        assert_eq!(w.matches(), ["RelationshipNotifier"]);
        w.apply(&["enable", "RelationshipNotifier"]).unwrap();
        w.query.clear();
        w.filter = Filter::Enabled;
        assert!(w.matches().contains(&"RelationshipNotifier"));
        w.filter = Filter::Disabled;
        assert!(!w.matches().contains(&"RelationshipNotifier"));
        // Every plugin's settings modal renders.
        w.filter = Filter::All;
        for name in w.matches() { w.modal = Some(Modal { plugin: name, edits: HashMap::new() }); frame(&ctx, &mut w); }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
