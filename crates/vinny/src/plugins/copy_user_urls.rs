//! CopyUserURLs (port of Vencord's, by castdrian): "Copy User URL" in the user menu. The host
//! draws it (`menu_plugins.rs`).

use crate::core::{Category, Ctx, Plugin};

/// What it copies. In angle brackets, so Discord shows no preview of it.
pub fn user_url(id: u64) -> String { format!("<https://discord.com/users/{id}>") }

pub struct CopyUserUrls;

impl Plugin for CopyUserUrls {
    fn name(&self) -> &'static str { "CopyUserURLs" }
    fn description(&self) -> &'static str { "Adds a 'Copy User URL' option to the user context menu." }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("copyUserURLs") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("copy-user-urls") }
}

#[cfg(test)]
mod tests {
    #[test]
    fn as_vencord_writes_it() { assert_eq!(super::user_url(80351110224678912), "<https://discord.com/users/80351110224678912>"); }
}
