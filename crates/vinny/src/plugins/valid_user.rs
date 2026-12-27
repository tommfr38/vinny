//! ValidUser (port of Vencord's): fixes "@unknown-user" mentions by having
//! Discord fetch the user when you hover the message.
//!
//! The plugin only switches the loader's part on (`valid_user.rs` there).

use crate::core::{Category, Ctx, Plugin};

/// User ids mentioned as `<@id>` / `<@!id>` in `text`, in order, without repeats.
pub fn mentioned(text: &str) -> Vec<u64> {
    let mut out = Vec::new();
    for part in text.split("<@").skip(1) {
        let part = part.strip_prefix('!').unwrap_or(part);
        let Some(end) = part.find('>') else { continue };
        let id = &part[..end];
        if !(15..=21).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_digit()) { continue; }
        if let Ok(id) = id.parse() && !out.contains(&id) { out.push(id); }
    }
    out
}

pub struct ValidUser;

impl Plugin for ValidUser {
    fn name(&self) -> &'static str { "ValidUser" }
    fn description(&self) -> &'static str { "Fixes mentions of unknown users showing up as \"@unknown-user\" (hover the message to fix it)" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("validUser") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("fetch-mentioned-users") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_mentions() {
        assert_eq!(mentioned("hi <@123456789012345678> and <@!223456789012345678> <@123456789012345678> <@&323456789012345678> <@x>"),
            vec![123456789012345678, 223456789012345678]);
    }
}
