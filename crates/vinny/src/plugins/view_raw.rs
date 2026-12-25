//! ViewRaw (port of Vencord's, by KingFish, Ven, rad, ImLvna): what Discord knows of a message,
//! channel, server, user, role or profile, as JSON. The host reads, shows and copies it
//! (`raw_data.rs`, `raw_dialog.rs`), and puts "View Raw" in the menus; the button's clicks are its too.

use crate::core::{Category, Config, Ctx, HoverIcon, MenuSubject, Opt, OptKind, Plugin};

/// The button, by what its left click does: each has its own label.
const VIEWS: u16 = 0;
const COPIES: u16 = 1;

pub struct ViewRaw;

impl Plugin for ViewRaw {
    fn name(&self) -> &'static str { "ViewRaw" }
    fn description(&self) -> &'static str { "Copy and view the raw content/data of any message, channel or guild" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("viewRaw") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "clickMethod", title: "Click Method", description: "Change the button to view the raw content/data of any message.", kind: OptKind::Select { options: &[("Left", "Left Click to view the raw content."), ("Right", "Right click to view the raw content.")], default: "Left" } },
            Opt { key: "messageContextMenu", title: "Message Context Menu", description: "Show in message context menu", kind: OptKind::Bool(false) },
            Opt { key: "sortKeys", title: "Sort Keys", description: "Alphabetically sort the keys of the raw data.", kind: OptKind::Bool(true) },
            Opt { key: "stripSensitiveData", title: "Strip Sensitive Data", description: "Remove sensitive data from the raw data, such as your email and phone number.", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.tweak("view-raw")?;
        ctx.hover_button(VIEWS, "View Raw (Left Click) / Copy Raw (Right Click)", HoverIcon::Raw)?;
        ctx.hover_button(COPIES, "Copy Raw (Left Click) / View Raw (Right Click)", HoverIcon::Raw)
    }
    fn hover_button_visible(&self, tag: u16, _: &MenuSubject, cfg: &Config) -> bool { (tag == COPIES) == (cfg.str("clickMethod") == "Right") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_button_labelled_by_its_setting() {
        let shows = |saved: serde_json::Value| {
            let cfg = Config::new(&ViewRaw.options(), Some(&saved));
            [VIEWS, COPIES].map(|tag| ViewRaw.hover_button_visible(tag, &MenuSubject::default(), &cfg))
        };
        assert_eq!(shows(serde_json::json!({})), [true, false]);
        assert_eq!(shows(serde_json::json!({"clickMethod": "Right"})), [false, true]);
    }
}
