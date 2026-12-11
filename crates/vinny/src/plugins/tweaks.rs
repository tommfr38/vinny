//! Vencord plugins that map to one of Sunbird's built-in client tweaks.

use crate::core::{Category, Ctx, Plugin};

pub struct Tweak {
    pub name: &'static str,
    pub description: &'static str,
    pub category: Category,
    pub vencord: &'static str,
    pub id: &'static str,
}

impl Plugin for Tweak {
    fn name(&self) -> &'static str { self.name }
    fn description(&self) -> &'static str { self.description }
    fn category(&self) -> Category { self.category }
    fn vencord(&self) -> Option<&'static str> { Some(self.vencord) }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak(self.id) }
}

pub fn all() -> Vec<Tweak> {
    vec![
        Tweak { name: "NoF1", description: "Disables the F1 help shortcut", category: Category::Utility, vencord: "noF1", id: "no-f1" },
        Tweak { name: "AlwaysExpandRoles", description: "Always expands the role list in profile popouts", category: Category::Appearance, vencord: "alwaysExpandRoles", id: "expand-profile-roles" },
        Tweak { name: "GifPaste", description: "Picking a GIF inserts its link into the chat box instead of sending it", category: Category::Chat, vencord: "gifPaste", id: "gif-paste" },
        Tweak { name: "ViewIcons", description: "Save avatars and icons from their menus", category: Category::Utility, vencord: "viewIcons", id: "save-avatars" },
    ]
}
