//! CopyUserURLs (port of Vencord's): "Copy User URL" in the user menu.

use crate::core::{Category, Config, Ctx, Effect, MenuTarget, Plugin};

pub fn user_url(id: u64) -> String { format!("https://discord.com/users/{id}") }

pub struct CopyUserUrls;

impl Plugin for CopyUserUrls {
    fn name(&self) -> &'static str { "CopyUserURLs" }
    fn description(&self) -> &'static str { "Adds a 'Copy User URL' option to the user context menu" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("copyUserURLs") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.menu_action(0, MenuTarget::User, "Copy User URL", &[]) }
    fn on_menu(&self, _: u16, _: Option<u32>, target: MenuTarget, id: u64, _: &Config) -> Vec<Effect> {
        if target != MenuTarget::User { return vec![]; }
        vec![Effect::Copy(user_url(id)), Effect::Toast("Copied user URL".into())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_profile_link() {
        let fx = CopyUserUrls.on_menu(0, None, MenuTarget::User, 80351110224678912, &Config::default());
        assert_eq!(fx[0], Effect::Copy("https://discord.com/users/80351110224678912".into()));
        assert!(CopyUserUrls.on_menu(0, None, MenuTarget::Guild, 1, &Config::default()).is_empty());
    }
}
