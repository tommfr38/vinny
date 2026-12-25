//! UnsuppressEmbeds (port of Vencord's, by rad and HypedDomi): "Suppress Embeds" and "Unsuppress
//! Embeds" in the message menu. The host draws it and has Discord send it (`suppress_embeds.rs`).

use serde_json::Value;

use crate::core::{Category, Ctx, Plugin};

/// Discord's SUPPRESS_EMBEDS message flag.
pub const SUPPRESS_EMBEDS: u64 = 1 << 2;

pub fn label(suppressed: bool) -> &'static str { if suppressed { "Unsuppress Embeds" } else { "Suppress Embeds" } }

/// Whether the item shows for this message (Discord's JSON), and if so whether its embeds are
/// suppressed now. `may_embed`: a private channel, or you have Embed Links there.
pub fn offer(message: &str, me: u64, may_embed: bool) -> Option<bool> {
    let m: Value = serde_json::from_str(message).ok()?;
    let any = |m: &Value| m["embeds"].as_array().is_some_and(|e| !e.is_empty());
    // Discord leaves no flags out. Anything else isn't known, so nothing is offered.
    let flags = match &m["flags"] { Value::Null => 0, f => f.as_u64()? };
    let suppressed = flags & SUPPRESS_EMBEDS != 0;
    if !suppressed && !any(&m) && !m["message_snapshots"].as_array().is_some_and(|s| s.iter().any(|s| any(&s["message"]))) { return None; }
    let author = &m["author"]["id"];
    let author = author.as_u64().or_else(|| author.as_str()?.parse().ok())?;
    (author != me || may_embed).then_some(suppressed)
}

pub struct UnsuppressEmbeds;

impl Plugin for UnsuppressEmbeds {
    fn name(&self) -> &'static str { "UnsuppressEmbeds" }
    fn description(&self) -> &'static str { "Allows you to unsuppress embeds in messages" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("unsuppressEmbeds") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("unsuppress-embeds") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offered_as_vencord_does() {
        let of = |rest: &str, may| offer(&format!(r#"{{"author":{{"id":"9"}},{rest}}}"#), 9, may);
        assert_eq!(of(r#""embeds":[{}],"flags":0"#, true), Some(false));
        assert_eq!(of(r#""embeds":[{}]"#, true), Some(false), "no flags at all");
        assert_eq!(of(r#""embeds":[],"flags":68"#, true), Some(true));
        assert_eq!(of(r#""embeds":[],"flags":64"#, true), None, "nothing to hide or bring back");
        assert_eq!(of(r#""embeds":[],"message_snapshots":[{"message":{"embeds":[]}},{"message":{"embeds":[{}]}}]"#, true), Some(false), "a forward's");
        assert_eq!(of(r#""embeds":[{}],"flags":"x""#, true), None);
        // Your own message needs Embed Links; someone else's doesn't.
        assert_eq!(of(r#""embeds":[{}],"flags":4"#, false), None);
        assert_eq!(offer(r#"{"author":{"id":"8"},"embeds":[{}],"flags":4}"#, 9, false), Some(true));
        assert_eq!(offer("nonsense", 9, true), None);
        assert_eq!((label(true), label(false)), ("Unsuppress Embeds", "Suppress Embeds"));
    }
}
