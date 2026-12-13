//! The colour picker's model: Discord's colours in groups, each group with a
//! main colour and shades worked out from it. Any shade can be set by hand.
//! Saved in `theme.json` as `picker` (the choices) and `colours` (what they
//! come to, read by the theme hook at Discord's start).

use serde_json::{json, Value};
use std::sync::Mutex;

/// Hue, saturation, lightness (0 to 1) and alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsla { pub h: f32, pub s: f32, pub l: f32, pub a: f32 }

impl Hsla {
    pub fn from_rgba(c: u32) -> Hsla {
        let [r, g, b, a] = c.to_be_bytes().map(|v| v as f32 / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let l = (max + min) / 2.0;
        let d = max - min;
        if d < 1e-6 { return Hsla { h: 0.0, s: 0.0, l, a }; }
        let s = d / (1.0 - (2.0 * l - 1.0).abs());
        let h = if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 } / 6.0;
        Hsla { h, s: s.min(1.0), l, a }
    }

    pub fn to_rgba(self) -> u32 {
        let c = (1.0 - (2.0 * self.l - 1.0).abs()) * self.s;
        let h = self.h.rem_euclid(1.0) * 6.0;
        let x = c * (1.0 - (h % 2.0 - 1.0).abs());
        let (r, g, b) = match h as u32 { 0 => (c, x, 0.0), 1 => (x, c, 0.0), 2 => (0.0, c, x), 3 => (0.0, x, c), 4 => (x, 0.0, c), _ => (c, 0.0, x) };
        let m = self.l - c / 2.0;
        let byte = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u32;
        byte(r) << 24 | byte(g) << 16 | byte(b) << 8 | (self.a.clamp(0.0, 1.0) * 255.0).round() as u32
    }

    fn clamped(self) -> Hsla {
        Hsla { h: self.h.rem_euclid(1.0), s: self.s.clamp(0.0, 1.0), l: self.l.clamp(0.0, 1.0), a: self.a.clamp(0.0, 1.0) }
    }

    fn to_json(self) -> Value { json!([self.h, self.s, self.l, self.a]) }

    fn from_json(v: &Value) -> Option<Hsla> {
        let n = |i: usize| v.get(i)?.as_f64().map(|f| f as f32);
        Some(Hsla { h: n(0)?, s: n(1)?, l: n(2)?, a: n(3)? }.clamped())
    }
}

/// One shade: its name on the page, the Discord colours it sets, and how it
/// follows the group's main colour (lightness added, alpha). `None`: it
/// doesn't follow it, only set by hand.
pub struct Shade { pub label: &'static str, pub names: &'static [&'static str], pub follows: Option<(f32, f32)> }

/// `follows`: the group whose main colour this one takes until it has its own.
pub struct Group { pub name: &'static str, pub shades: &'static [Shade], pub follows: Option<&'static str> }

const fn s(label: &'static str, names: &'static [&'static str], lighter: f32, alpha: f32) -> Shade {
    Shade { label, names, follows: Some((lighter, alpha)) }
}
const fn own(label: &'static str, names: &'static [&'static str]) -> Shade { Shade { label, names, follows: None } }

/// The main colour is each group's shade at lightness 0, alpha 1.
pub const GROUPS: &[Group] = &[
    Group { name: "Backgrounds", shades: &[
        s("Darkest", &["background-base-lowest", "app-frame-background"], -0.08, 1.0),
        s("Darker", &["background-base-lower", "channel-background-default"], -0.04, 1.0),
        s("Main", &["background-base-low", "chat-background", "chat-background-default", "chat-banner-bg"], 0.0, 1.0),
        s("Raised", &["background-surface-high", "card-background-default", "bg-surface-raised", "card-secondary-background-default"], 0.03, 1.0),
        s("Higher", &["background-surface-higher", "background-secondary-alt"], 0.06, 1.0),
        s("Highest", &["background-surface-highest", "chat-input-background", "channeltextarea-background"], 0.09, 1.0),
    ], follows: None },
    Group { name: "Font", follows: Some("Backgrounds"), shades: &[
        s("Strong", &["text-strong", "interactive-text-active", "icon-strong", "interactive-icon-active"], 0.08, 1.0),
        s("Main", &["text-default", "interactive-text-hover", "icon-default", "interactive-icon-hover", "channel-icon"], 0.0, 1.0),
        s("Subtle", &["text-subtle", "interactive-text-default", "icon-subtle", "interactive-icon-default"], -0.15, 1.0),
        s("Muted", &["text-muted", "icon-muted", "interactive-muted", "channels-default", "chat-text-muted", "channel-text-area-placeholder"], -0.3, 1.0),
    ]},
    Group { name: "Accent", shades: &[
        s("Main", &["background-brand", "background-accent", "control-brand-foreground", "control-brand-foreground-new", "text-brand", "icon-brand", "interactive-accent-background-default", "border-focus", "badge-primary-background", "badge-primary-border", "chat-input-send-button-active-background", "input-border-active", "progressbar-indicator-background", "reaction-border-reacted-default", "redesign-input-control-selected", "standard-tab-gradient-center", "tabs-indicator-default", "activity-timebar-progress-background", "togglebutton-border-selected", "radio-foreground-active", "switch-thumb-icon-active"], 0.0, 1.0),
        s("Hover", &["interactive-accent-background-hover", "button-outline-brand-background-hover"], -0.06, 1.0),
        s("Pressed", &["interactive-accent-background-active", "interactive-accent-background-selected", "button-outline-brand-border-active"], -0.12, 1.0),
        s("Links", &["text-link", "icon-link"], 0.12, 1.0),
    ], follows: None },
    Group { name: "Buttons", follows: Some("Accent"), shades: &[
        s("Main", &["control-primary-background-default", "control-primary-border-default"], 0.0, 1.0),
        s("Hover", &["control-primary-background-hover", "control-primary-border-hover"], -0.06, 1.0),
        s("Pressed", &["control-primary-background-active", "control-primary-border-active"], -0.12, 1.0),
        own("Text", &["control-primary-text-default", "control-primary-text-hover", "control-primary-text-active", "control-primary-icon-default", "control-primary-icon-hover", "control-primary-icon-active"]),
        own("Secondary", &["control-secondary-background-default", "control-secondary-border-default"]),
        own("Secondary hover", &["control-secondary-background-hover", "control-secondary-border-hover", "control-secondary-background-active", "control-secondary-border-active"]),
        own("Secondary text", &["control-secondary-text-default", "control-secondary-text-hover", "control-secondary-text-active", "control-secondary-icon-default", "control-secondary-icon-hover", "control-secondary-icon-active"]),
    ]},
    Group { name: "Switches", follows: Some("Accent"), shades: &[
        s("On", &["switch-background-selected-default", "switch-border-selected-default", "checkbox-background-selected-default", "checkbox-border-selected-default", "radio-background-selected-default", "radio-border-selected-default", "togglebutton-background-selected", "slider-indicator-background"], 0.0, 1.0),
        s("On hover", &["switch-background-selected-hover", "switch-border-selected-hover", "checkbox-background-selected-hover", "checkbox-border-selected-hover", "radio-background-selected-hover", "radio-border-selected-hover", "togglebutton-background-selected-hover"], -0.06, 1.0),
        own("Off", &["switch-background-default", "switch-border-default", "checkbox-background-default", "checkbox-border-default", "radio-background-default", "radio-border-default", "slider-track-background"]),
        own("Off hover", &["switch-background-hover", "switch-border-hover", "checkbox-background-hover", "checkbox-border-hover", "radio-background-hover", "radio-border-hover"]),
        own("Knob", &["switch-thumb-background-default", "switch-thumb-background-selected-default", "radio-foreground-default"]),
    ]},
    Group { name: "Borders", shades: &[
        s("Strong", &["border-strong"], 0.08, 1.0),
        s("Main", &["border-normal", "card-border-default", "app-frame-border", "chat-border"], 0.0, 1.0),
        s("Subtle", &["border-subtle"], -0.05, 1.0),
        s("Muted", &["border-muted"], -0.08, 1.0),
    ], follows: None },
    Group { name: "Danger", shades: &[
        s("Main", &["status-danger", "control-critical-primary-background-default", "control-critical-primary-border-default", "text-feedback-critical", "icon-feedback-critical", "border-feedback-critical"], 0.0, 1.0),
        s("Hover", &["control-critical-primary-background-hover", "control-critical-primary-border-hover"], -0.06, 1.0),
        s("Pressed", &["control-critical-primary-background-active", "control-critical-primary-border-active"], -0.12, 1.0),
    ], follows: None },
    Group { name: "Mentions", shades: &[
        s("Main", &["mention-foreground"], 0.0, 1.0),
        s("Tag", &["mention-background"], 0.0, 0.24),
        s("Message", &["message-mentioned-background-default"], 0.0, 0.08),
        s("Message hover", &["message-mentioned-background-hover"], 0.0, 0.12),
    ], follows: None },
    Group { name: "Status", shades: &[
        own("Online", &["status-online", "text-status-online", "icon-status-online", "status-positive"]),
        own("Idle", &["text-status-idle", "icon-status-idle", "status-warning"]),
        own("Do Not Disturb", &["text-status-dnd", "icon-status-dnd"]),
        own("Offline", &["text-status-offline", "icon-status-offline"]),
    ], follows: None },
];

impl Group {
    /// The shade the main colour is: lightness 0, alpha 1.
    pub fn main(&self) -> Option<usize> {
        self.shades.iter().position(|s| s.follows == Some((0.0, 1.0)))
    }
}

/// What has been picked: a main colour per group, and shades set by hand.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Picks {
    pub mains: Vec<Option<Hsla>>,
    pub shades: Vec<Vec<Option<Hsla>>>,
}

impl Picks {
    pub fn empty() -> Picks {
        Picks { mains: vec![None; GROUPS.len()], shades: GROUPS.iter().map(|g| vec![None; g.shades.len()]).collect() }
    }

    pub fn from_json(saved: &Value) -> Picks {
        let mut picks = Picks::empty();
        for (g, group) in GROUPS.iter().enumerate() {
            let mine = &saved["picker"][group.name];
            picks.mains[g] = Hsla::from_json(&mine["main"]);
            for (k, shade) in group.shades.iter().enumerate() {
                picks.shades[g][k] = Hsla::from_json(&mine["shades"][shade.label]);
            }
        }
        picks
    }

    pub fn to_json(&self) -> Value {
        let mut out = serde_json::Map::new();
        for (g, group) in GROUPS.iter().enumerate() {
            let shades: serde_json::Map<_, _> = group.shades.iter().zip(&self.shades[g])
                .filter_map(|(s, c)| Some((s.label.to_string(), c.as_ref()?.to_json()))).collect();
            if self.mains[g].is_none() && shades.is_empty() { continue; }
            out.insert(group.name.into(), json!({ "main": self.mains[g].map(Hsla::to_json), "shades": shades }));
        }
        Value::Object(out)
    }

    /// A shade as picked: by hand, else from the main colour. `None`: Discord's.
    pub fn shade(&self, g: usize, k: usize) -> Option<Hsla> {
        if let Some(c) = self.shades[g][k] { return Some(c); }
        let (lighter, alpha) = GROUPS[g].shades[k].follows?;
        let main = self.main(g)?;
        // Dark font fades toward a light background, so its shades go lighter.
        let lighter = if GROUPS[g].name == "Font" && main.l < 0.5 { -lighter } else { lighter };
        Some(Hsla { l: main.l + lighter, a: alpha, ..main }.clamped())
    }

    /// Group `g`'s main colour as picked, or the one of the group it follows.
    pub fn main(&self, g: usize) -> Option<Hsla> {
        self.mains[g].or_else(|| {
            let parent = GROUPS.iter().position(|p| Some(p.name) == GROUPS[g].follows)?;
            let theirs = self.mains[parent]?;
            // The font follows the background by being readable on it: light
            // on dark, dark on light, a touch of its hue.
            if GROUPS[parent].name == "Backgrounds" {
                return Some(Hsla { h: theirs.h, s: theirs.s.min(0.15), l: if theirs.l < 0.5 { 0.88 } else { 0.12 }, a: 1.0 });
            }
            Some(theirs)
        })
    }

    /// Every picked Discord colour, `None` for Discord's own.
    pub fn all_colours(&self) -> Vec<(String, Option<u32>)> {
        (0..GROUPS.len()).flat_map(|g| self.group_colours(g)).collect()
    }

    /// Every Discord colour of group `g`, with what it is now (`None`: Discord's).
    pub fn group_colours(&self, g: usize) -> Vec<(String, Option<u32>)> {
        GROUPS[g].shades.iter().enumerate()
            .flat_map(|(k, shade)| { let c = self.shade(g, k).map(Hsla::to_rgba); shade.names.iter().map(move |n| (n.to_string(), c)) })
            .collect()
    }

    /// Every Discord colour that is picked, as saved for the theme hook.
    pub fn colours(&self) -> serde_json::Map<String, Value> {
        (0..GROUPS.len()).flat_map(|g| self.group_colours(g))
            .filter_map(|(n, c)| Some((n, format!("{:08x}", c?).into())))
            .collect()
    }
}

/// The picker's state on the page: the picks, and which group and shade are
/// being changed (`None`: the main colour).
pub struct Picker { pub picks: Picks, pub group: usize, pub shade: Option<usize> }

pub static PICKER: Mutex<Option<Picker>> = Mutex::new(None);

/// One change to the selected colour.
#[derive(Clone, Copy, Debug)]
pub enum Change { Hue(f32), Area(f32, f32), Grey, Lighter, Darker, MoreColour, LessColour, Reset }

impl Picker {
    pub fn load(saved: &Value) -> Picker {
        Picker { picks: Picks::from_json(saved), group: 0, shade: None }
    }

    /// The colour being changed, as it is now, `discord` giving Discord's
    /// own for a colour name.
    pub fn selected(&self, discord: &dyn Fn(&str) -> Option<u32>) -> Hsla {
        let group = &GROUPS[self.group];
        let k = self.shade.or(group.main()).unwrap_or(0);
        let picked = match self.shade { Some(k) => self.picks.shade(self.group, k), None => self.picks.main(self.group) };
        picked.unwrap_or_else(|| discord(group.shades[k].names[0]).map(Hsla::from_rgba).unwrap_or(Hsla { h: 0.0, s: 0.0, l: 0.5, a: 1.0 }))
    }

    /// Changes the selected colour. Returns the Discord colours to set now.
    pub fn change(&mut self, change: Change, discord: &dyn Fn(&str) -> Option<u32>) -> Vec<(String, Option<u32>)> {
        let now = self.selected(discord);
        let new = match change {
            Change::Reset => None,
            Change::Hue(h) => Some(Hsla { h, s: if now.s < 0.15 { 0.6 } else { now.s }, ..now }),
            Change::Grey => Some(Hsla { s: 0.0, ..now }),
            Change::Area(s, l) => Some(Hsla { s, l, ..now }),
            Change::Lighter => Some(Hsla { l: now.l + 0.04, ..now }),
            Change::Darker => Some(Hsla { l: now.l - 0.04, ..now }),
            Change::MoreColour => Some(Hsla { s: now.s + 0.1, ..now }),
            Change::LessColour => Some(Hsla { s: now.s - 0.1, ..now }),
        }.map(Hsla::clamped);
        let g = self.group;
        // Groups with no main colour (Status) have only shades.
        // Groups with no main colour (Status) have only shades.
        let target = self.shade.or(if GROUPS[g].main().is_none() { Some(0) } else { None });
        match target {
            Some(k) => self.picks.shades[g][k] = new,
            None => {
                self.picks.mains[g] = new;
                // A new main colour: every shade follows it again.
                if change_resets_shades(change) { self.picks.shades[g].iter_mut().for_each(|c| *c = None); }
            }
        }
        // Other groups may follow this one.
        self.picks.all_colours()
    }

    /// Back to Discord's own colours everywhere.
    pub fn reset_all(&mut self) -> Vec<(String, Option<u32>)> {
        self.picks = Picks::empty();
        (0..GROUPS.len()).flat_map(|g| self.picks.group_colours(g)).collect()
    }

    /// What `theme.json` becomes.
    pub fn saved(&self) -> Value {
        json!({ "picker": self.picks.to_json(), "colours": self.picks.colours() })
    }
}

fn change_resets_shades(change: Change) -> bool { matches!(change, Change::Hue(_) | Change::Area(..) | Change::Grey | Change::Reset) }

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> Option<u32> { None }
    fn discord(name: &str) -> Option<u32> { (name == "background-base-low").then_some(0x313338ff) }

    #[test]
    fn colours_go_there_and_back() {
        for c in [0x313338ffu32, 0x5865f2ff, 0xffffffff, 0x000000ff, 0xf23f4380, 0x23a55aff] {
            let back = Hsla::from_rgba(c).to_rgba();
            for shift in [24, 16, 8, 0] {
                assert!(((back >> shift) & 0xff).abs_diff((c >> shift) & 0xff) <= 1, "{c:08x} came back as {back:08x}");
            }
        }
    }

    #[test]
    fn every_group_names_real_colours() {
        let known: Vec<&str> = include_str!("../../vinny/src/discord_colours.txt").lines().collect();
        for g in GROUPS {
            for shade in g.shades {
                for n in shade.names { assert!(known.contains(n), "{} {}: {n}", g.name, shade.label); }
            }
            assert!(g.main().is_some() || g.shades.iter().all(|s| s.follows.is_none()), "{}", g.name);
        }
    }

    #[test]
    fn shades_follow_the_main_colour_until_set_by_hand() {
        let mut p = Picker::load(&json!({}));
        assert_eq!(p.selected(&discord), Hsla::from_rgba(0x313338ff));
        let set = p.change(Change::Hue(0.6), &discord);
        assert_eq!(set.len(), GROUPS.iter().flat_map(|g| g.shades).map(|s| s.names.len()).sum::<usize>());
        let main = p.picks.mains[0].unwrap();
        assert_eq!(p.picks.shade(0, 0).unwrap().l, (main.l - 0.08).max(0.0));
        // A shade by hand stays when the main colour gets lighter...
        p.shade = Some(0);
        p.change(Change::Lighter, &discord);
        let darkest = p.picks.shades[0][0].unwrap();
        p.shade = None;
        p.change(Change::Lighter, &discord);
        assert_eq!(p.picks.shade(0, 0), Some(darkest));
        // ...but a new hue takes every shade with it.
        p.change(Change::Hue(0.1), &discord);
        assert_eq!(p.picks.shades[0][0], None);
    }

    #[test]
    fn choices_are_saved_and_read_back() {
        let mut p = Picker::load(&json!({}));
        p.change(Change::Hue(0.3), &discord);
        p.group = GROUPS.iter().position(|g| g.name == "Status").unwrap();
        p.shade = Some(2);
        p.change(Change::Hue(0.0), &none);
        let saved = p.saved();
        assert_eq!(Picks::from_json(&saved).to_json(), p.picks.to_json());
        assert!(saved["colours"]["text-status-dnd"].is_string() && saved["colours"]["chat-background"].is_string());
        assert!(saved["colours"].get("mention-foreground").is_none());
        assert!(p.reset_all().iter().all(|(_, c)| c.is_none()));
        assert_eq!(p.saved()["colours"], json!({}));
    }

    #[test]
    fn the_font_is_readable_on_the_background_until_picked() {
        let mut p = Picker::load(&json!({}));
        let at = |n: &str| GROUPS.iter().position(|g| g.name == n).unwrap();
        p.group = at("Backgrounds");
        p.change(Change::Area(0.2, 0.9), &none);
        assert!(p.picks.main(at("Font")).unwrap().l < 0.5, "dark font on a light background");
        let muted = GROUPS[at("Font")].shades.iter().position(|s| s.label == "Muted").unwrap();
        assert!(p.picks.shade(at("Font"), muted).unwrap().l > p.picks.main(at("Font")).unwrap().l, "muted dark font is lighter");
        p.change(Change::Area(0.2, 0.1), &none);
        assert!(p.picks.main(at("Font")).unwrap().l > 0.5, "light font on a dark background");
        let saved = p.saved();
        assert!(saved["colours"]["text-default"].is_string());
        p.group = at("Font");
        p.change(Change::Hue(0.3), &none);
        assert!(p.picks.mains[at("Font")].is_some());
    }

    #[test]
    fn buttons_take_the_accent_until_picked() {
        let mut p = Picker::load(&json!({}));
        let at = |n: &str| GROUPS.iter().position(|g| g.name == n).unwrap();
        p.group = at("Accent");
        p.change(Change::Hue(0.9), &none);
        assert_eq!(p.picks.shade(at("Buttons"), 0), p.picks.mains[at("Accent")]);
        p.group = at("Buttons");
        p.change(Change::Hue(0.3), &none);
        assert_ne!(p.picks.shade(at("Buttons"), 0), p.picks.mains[at("Accent")]);
    }

    #[test]
    fn the_status_group_changes_one_shade_at_a_time() {
        let mut p = Picker::load(&json!({}));
        p.group = GROUPS.iter().position(|g| g.name == "Status").unwrap();
        p.change(Change::Hue(0.5), &none);
        assert!(p.picks.shades[p.group][0].is_some() && p.picks.shades[p.group][1].is_none());
    }
}
