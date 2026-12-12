//! A standalone native settings window. Only the launcher links the GUI.
use super::settings;
use eframe::egui::{self, Color32, RichText, ScrollArea, TextEdit};
use std::{collections::HashMap, path::PathBuf};
use vinny::core::{OptKind, Runtime};
use vinny_loader::native::{NativeHost, load_store};

const ACCENT: Color32 = Color32::from_rgb(151, 175, 255);
const GREEN: Color32 = Color32::from_rgb(104, 221, 175);
const BG: Color32 = Color32::from_rgb(25, 27, 35);
const PANEL: Color32 = Color32::from_rgb(34, 37, 47);

pub fn open(dir: PathBuf) -> Result<(), String> {
    let icon =
        eframe::icon_data::from_png_bytes(include_bytes!("../../../icons/out/vinny-logo-128.png"))
            .map_err(|e| e.to_string())?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([930., 660.])
            .with_min_inner_size([760., 480.])
            .with_icon(icon.clone()),
        ..Default::default()
    };
    eframe::run_native(
        "Vinny Settings",
        options,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            ctx.set_visuals(egui::Visuals::dark());
            ctx.style_mut(|s| {
                s.spacing.item_spacing = egui::vec2(9., 9.);
                s.spacing.button_padding = egui::vec2(10., 6.);
                s.visuals.selection.bg_fill = Color32::from_rgb(58, 74, 128);
                s.visuals.hyperlink_color = ACCENT;
                s.visuals.override_text_color = Some(Color32::from_rgb(228, 231, 242));
                for font in s.text_styles.values_mut() {
                    font.size += 2.;
                }
            });
            let logo = ctx.load_texture(
                "Vinny",
                egui::ColorImage::from_rgba_unmultiplied(
                    [icon.width as usize, icon.height as usize],
                    &icon.rgba,
                ),
                Default::default(),
            );
            Ok(Box::new(Window::new(dir, logo)?))
        }),
    )
    .map_err(|e| e.to_string())
}

#[derive(PartialEq, Copy, Clone)]
enum Filter {
    All,
    Available,
    Enabled,
}

struct Window {
    dir: PathBuf,
    logo: egui::TextureHandle,
    runtime: Runtime,
    available: Vec<&'static str>,
    filter: Filter,
    query: String,
    selected: &'static str,
    drafts: HashMap<(&'static str, &'static str), String>,
    notice: Result<String, String>,
}

impl Window {
    fn new(dir: PathBuf, logo: egui::TextureHandle) -> Result<Self, String> {
        let mut probe = Runtime::new(vinny::plugins::all());
        let mut host = NativeHost::probe();
        let names: Vec<_> = probe.plugins().map(|p| p.name).collect();
        for name in names {
            probe.set_enabled(&mut host, name, true);
        }
        let available: Vec<_> = probe
            .plugins()
            .filter(|p| p.running)
            .map(|p| p.name)
            .collect();
        let mut runtime = Runtime::new(vinny::plugins::all());
        runtime.load(&load_store(&dir.join("storage.json"))?.1);
        Ok(Self {
            dir,
            logo,
            runtime,
            available,
            filter: Filter::All,
            query: String::new(),
            selected: "RelationshipNotifier",
            drafts: HashMap::new(),
            notice: Ok(String::new()),
        })
    }

    fn matches(&self) -> Vec<&'static str> {
        let q = self.query.trim().to_lowercase();
        let mut list: Vec<_> = self
            .runtime
            .plugins()
            .filter(|p| {
                let visible = match self.filter {
                    Filter::All => true,
                    Filter::Available => self.available.contains(&p.name),
                    Filter::Enabled => p.enabled,
                };
                visible
                    && (q.is_empty()
                        || format!("{} {} {}", p.name, p.description, p.category.label())
                            .to_lowercase()
                            .contains(&q))
            })
            .map(|p| p.name)
            .collect();
        list.sort_by_key(|name| (!self.available.contains(name), *name));
        list
    }

    fn reload(&mut self) -> Result<(), String> {
        let mut runtime = Runtime::new(vinny::plugins::all());
        runtime.load(&load_store(&self.dir.join("storage.json"))?.1);
        self.runtime = runtime;
        Ok(())
    }

    fn apply(&mut self, args: &[&str]) -> Result<String, String> {
        settings::command(&self.dir, args)?;
        self.reload()?;
        if let Some(key) = args.get(2) {
            self.drafts
                .retain(|(plugin, option), _| *plugin != self.selected || option != key);
        }
        Ok(format!("Saved changes to {}", self.selected))
    }

    fn draw(&mut self, ctx: &egui::Context) {
        let mut action = None;
        egui::SidePanel::left("plugins")
            .exact_width(272.)
            .resizable(false)
            .frame(egui::Frame::new().fill(BG).inner_margin(16))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.image((self.logo.id(), egui::vec2(37., 37.)));
                    ui.label(RichText::new("Vinny").strong().size(24.));
                    ui.weak(vinny::VERSION);
                });
                ui.add_space(8.);
                ui.add(
                    TextEdit::singleline(&mut self.query)
                        .hint_text("Search plugins or categories")
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal(|ui| {
                    for (value, label) in [
                        (Filter::All, "All"),
                        (Filter::Available, "Available"),
                        (Filter::Enabled, "Enabled"),
                    ] {
                        ui.selectable_value(&mut self.filter, value, label);
                    }
                });
                let list = self.matches();
                ui.weak(format!("{} plugins", list.len()));
                if !list.contains(&self.selected)
                    && let Some(name) = list.first()
                {
                    self.selected = name;
                }
                ScrollArea::vertical().id_salt("list").show(ui, |ui| {
                    for name in list {
                        let color = if self.available.contains(&name) {
                            GREEN
                        } else {
                            Color32::from_rgb(128, 133, 151)
                        };
                        ui.horizontal(|ui| {
                            ui.colored_label(color, "●");
                            if ui
                                .add_sized(
                                    [ui.available_width(), 28.],
                                    egui::SelectableLabel::new(self.selected == name, name),
                                )
                                .clicked()
                            {
                                self.selected = name;
                            }
                        });
                    }
                });
            });
        egui::TopBottomPanel::bottom("status")
            .frame(egui::Frame::new().fill(BG).inner_margin(12))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .button("Reload")
                        .on_hover_text("Read settings from disk and keep unsaved drafts")
                        .clicked()
                    {
                        self.notice = self.reload().map(|_| "Reloaded settings".into());
                    }
                    match &self.notice {
                        Ok(s) if s.is_empty() => {
                            ui.weak(format!(
                                "{} plugins available on this build",
                                self.available.len()
                            ));
                        }
                        Ok(s) => {
                            ui.colored_label(GREEN, s);
                        }
                        Err(e) => {
                            ui.colored_label(Color32::LIGHT_RED, e);
                        }
                    }
                });
            });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(PANEL).inner_margin(24)).show(ctx,|ui|{
            if self.matches().is_empty(){ui.heading("No matching plugins");ui.label("Try a different search or filter.");return;}
            let name=self.selected;
            let Some(p)=self.runtime.plugins().find(|p|p.name==name) else{return};
            let ready=self.available.contains(&name);
            ui.colored_label(ACCENT,p.category.label());
            ui.label(RichText::new(name).size(25.).strong());
            ui.label(p.description);
            ui.add_space(6.);
            ui.horizontal(|ui|{
                let mut on=p.enabled;
                if ui.checkbox(&mut on,"Enabled").changed(){action=Some(vec![if on{"enable"}else{"disable"}.to_owned(),name.into()]);}
                ui.colored_label(if ready{GREEN}else{Color32::from_rgb(255,201,125)},settings::status(name,ready));
            });
            if !ready{ui.weak("Preferences are saved for later. This plugin cannot run on the current build.");}
            ui.add_space(8.);
            ui.separator();
            ScrollArea::vertical().id_salt(name).show(ui,|ui|{
                if p.options.is_empty(){ui.weak("No additional settings.");}
                for opt in &p.options{
                    let key=opt.key;
                    let current=p.config.get(key).unwrap();
                    let mut change=None;
                    ui.push_id((name,key),|ui|{
                        ui.horizontal_wrapped(|ui|{
                            ui.strong(opt.title);
                            if ui.add_enabled(*current!=opt.default_value() || self.drafts.contains_key(&(name,key)),egui::Button::new("Reset").small()).clicked(){
                                action=Some(vec!["reset".into(),name.into(),key.into()]);
                            }
                        });
                        if !opt.description.is_empty(){ui.weak(opt.description);}
                        match &opt.kind{
                            OptKind::Bool(_) => {
                                let mut value=current.as_bool().unwrap_or_default();
                                if ui.checkbox(&mut value,if current==true{"On"}else{"Off"}).changed(){change=Some(value.to_string());}
                            }
                            OptKind::Select{options,..}=>{
                                let mut value=current.as_str().unwrap_or_default();
                                egui::ComboBox::from_id_salt(key).selected_text(options.iter().find(|o|o.0==value).map_or(value,|o|o.1)).show_ui(ui,|ui|{
                                    for &(id,label) in *options{
                                        if ui.selectable_value(&mut value,id,label).changed(){change=Some(id.into());}
                                    }
                                });
                            }
                            kind=>{
                                let saved=current.as_str().map(str::to_owned).unwrap_or_else(||current.to_string());
                                let mut value=self.drafts.get(&(name,key)).unwrap_or(&saved).clone();
                                let edit=if matches!(kind,OptKind::Multiline(_)){TextEdit::multiline(&mut value).desired_rows(4)}else{TextEdit::singleline(&mut value)};
                                ui.add(edit.desired_width(f32::INFINITY));
                                if value!=saved{
                                    self.drafts.insert((name,key),value.clone());
                                    if ui.button("Save changes").clicked(){change=Some(value);}
                                }else{self.drafts.remove(&(name,key));}
                            }
                        }
                        ui.separator();
                    });
                    if let Some(value)=change{action=Some(vec!["set".into(),name.into(),key.into(),value]);}
                }
            });
        });
        if let Some(args) = action {
            self.notice = self.apply(&args.iter().map(String::as_str).collect::<Vec<_>>());
        }
    }
}

impl eframe::App for Window {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.draw(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn render_every_panel_and_filter() {
        let ctx = egui::Context::default();
        let logo = ctx.load_texture(
            "test",
            egui::ColorImage::new([2, 2], ACCENT),
            Default::default(),
        );
        let dir = std::env::temp_dir().join(format!("vinny-window-{}", std::process::id()));
        let mut window = Window::new(dir.clone(), logo).unwrap();
        let names = window.matches();
        assert_eq!(names.len(), 57);
        for name in names {
            window.selected = name;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(760., 480.),
                )),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| window.draw(ctx));
            assert!(!output.shapes.is_empty());
            assert_eq!(window.selected, name);
        }
        window.filter = Filter::Available;
        assert_eq!(window.matches(), ["BetterSessions", "RelationshipNotifier"]);
        window.query = "RELATIONSHIP".into();
        assert_eq!(window.matches(), ["RelationshipNotifier"]);
        window.selected = "RelationshipNotifier";
        window.apply(&["enable", "RelationshipNotifier"]).unwrap();
        window
            .apply(&["set", "RelationshipNotifier", "friends", "off"])
            .unwrap();
        window.filter = Filter::Enabled;
        assert_eq!(window.matches(), ["RelationshipNotifier"]);
        assert!(
            !window
                .runtime
                .plugins()
                .find(|p| p.name == window.selected)
                .unwrap()
                .config
                .bool("friends")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
