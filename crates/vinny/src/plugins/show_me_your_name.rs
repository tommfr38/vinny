//! ShowMeYourName (Vencord's `showMeYourName`): usernames next to nicknames on chat messages.
//! The loader draws them (`show_name.rs`); its tweak holds the options.

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin};

pub struct ShowMeYourName;

/// `show-name:<mode>:<friendNicknames>:<displayNames>:<inReplies>`
fn tweak(cfg: &Config) -> String {
    format!("show-name:{}:{}:{}:{}", cfg.str("mode"), cfg.str("friendNicknames"), cfg.bool("displayNames"), cfg.bool("inReplies"))
}

impl Plugin for ShowMeYourName {
    fn name(&self) -> &'static str { "ShowMeYourName" }
    fn description(&self) -> &'static str { "Display usernames next to nicks, or no nicks at all" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("showMeYourName") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "mode", title: "Mode", description: "How to display usernames and nicks", kind: OptKind::Select {
                options: &[("user-nick", "Username then nickname"), ("nick-user", "Nickname then username"), ("user", "Username only"), ("nick", "Nickname only")], default: "user-nick" } },
            Opt { key: "friendNicknames", title: "Friend Nicknames", description: "How to prioritise friend nicknames over server nicknames", kind: OptKind::Select {
                options: &[("dms", "Show friend nicknames only in direct messages"), ("always", "Prefer friend nicknames over server nicknames"), ("fallback", "Prefer server nicknames over friend nicknames")], default: "dms" } },
            Opt { key: "displayNames", title: "Display Names", description: "Use display names in place of usernames", kind: OptKind::Bool(false) },
            Opt { key: "inReplies", title: "In Replies", description: "Also apply functionality to reply previews", kind: OptKind::Bool(false) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let id = tweak(ctx.config);
        ctx.tweak(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_tweak_has_every_option() {
        let mut c = Config::new(&ShowMeYourName.options(), None);
        assert_eq!(tweak(&c), "show-name:user-nick:dms:false:false", "Vencord's defaults");
        for (key, value) in [("mode", json!("nick")), ("friendNicknames", json!("always")), ("displayNames", json!(true)), ("inReplies", json!(true))] { c.set(key, value); }
        assert_eq!(tweak(&c), "show-name:nick:always:true:true");
    }
}
