//! FakeNitro (port of Vencord's emoji part): emojis you can't use without Nitro
//! (animated ones, or ones from other servers) are sent as image links instead,
//! which Discord shows as the emoji's picture.
//! Vencord also fakes stickers and streaming quality; Phoenix doesn't expose those yet.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::core::{Category, Clock, Config, Ctx, Opt, OptKind, Plugin, Verdict};

#[derive(Default)]
struct Known {
    /// Nitro tier (0 = none) once READY arrives.
    premium: Option<u64>,
    /// guild id → its emoji ids
    guild_emojis: HashMap<u64, HashSet<u64>>,
}

/// A custom emoji in message text: `<:name:id>` or `<a:name:id>`.
#[derive(Debug, PartialEq, Eq)]
pub struct Emoji<'a> { pub animated: bool, pub name: &'a str, pub id: u64, pub start: usize, pub end: usize }

pub fn emojis(text: &str) -> Vec<Emoji<'_>> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find('<').map(|i| i + from) {
        from = i + 1;
        let rest = &text[i + 1..];
        let (animated, body) = match rest.strip_prefix("a:") { Some(b) => (true, b), None => match rest.strip_prefix(':') { Some(b) => (false, b), None => continue } };
        let Some(end) = body.find('>') else { continue };
        let Some((name, id)) = body[..end].split_once(':') else { continue };
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') { continue }
        let Ok(id) = id.parse() else { continue };
        let total = i + 1 + (rest.len() - body.len()) + end + 1;
        out.push(Emoji { animated, name, id, start: i, end: total });
        from = total;
    }
    out
}

pub fn link(e: &Emoji, size: u64) -> String {
    let ext = if e.animated { "gif" } else { "webp" };
    format!("https://cdn.discordapp.com/emojis/{}.{ext}?size={size}&quality=lossless&name={}", e.id, e.name)
}

#[derive(Default)]
pub struct FakeNitro { known: RefCell<Known> }

impl FakeNitro {
    fn usable(&self, e: &Emoji, guild: Option<u64>) -> bool {
        let k = self.known.borrow();
        // Nitro (or not knowing yet): leave everything alone.
        if k.premium.is_none_or(|p| p > 0) { return true; }
        !e.animated && guild.is_some_and(|g| k.guild_emojis.get(&g).is_some_and(|ids| ids.contains(&e.id)))
    }

    fn learn_guild(&self, g: &Value) {
        let Some(id) = g.get("id").and_then(|i| i.as_str()?.parse().ok()) else { return };
        let ids = g.get("emojis").and_then(Value::as_array).into_iter().flatten().filter_map(|e| e.get("id")?.as_str()?.parse().ok()).collect();
        self.known.borrow_mut().guild_emojis.insert(id, ids);
    }

    pub fn rewrite(&self, text: &str, guild: Option<u64>, size: u64) -> Option<String> {
        let found = emojis(text);
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        let mut changed = false;
        for e in found.iter().filter(|e| !self.usable(e, guild)) {
            out.push_str(&text[last..e.start]);
            // Links need whitespace around them to embed.
            if !out.is_empty() && !out.ends_with(char::is_whitespace) { out.push(' '); }
            out.push_str(&link(e, size));
            last = e.end;
            changed = true;
            if text[last..].starts_with(|c: char| !c.is_whitespace()) { out.push(' '); }
        }
        out.push_str(&text[last..]);
        changed.then_some(out)
    }
}

impl Plugin for FakeNitro {
    fn name(&self) -> &'static str { "FakeNitro" }
    fn description(&self) -> &'static str { "Sends emojis you can't use without Nitro as image links" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("fakeNitro") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "emojiSize", title: "Emoji size", description: "Size of the emoji image in pixels (48 matches normal emojis)", kind: OptKind::Number(48.0) }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.subscribe(0, "READY")?;
        ctx.subscribe(1, "GUILD_CREATE")?;
        ctx.subscribe(2, "GUILD_EMOJIS_UPDATE")?;
        ctx.subscribe(3, "USER_UPDATE")?;
        ctx.hook_send(4)
    }
    fn stop(&mut self) { *self.known.borrow_mut() = Known::default(); }
    fn on_gateway(&self, _: u16, event: &str, d: &Value, _: &Config) -> Vec<crate::core::Effect> {
        match event {
            "READY" => {
                self.known.borrow_mut().premium = Some(d.get("user").and_then(|u| u.get("premium_type")).and_then(Value::as_u64).unwrap_or(0));
                for g in d.get("guilds").and_then(Value::as_array).into_iter().flatten() { self.learn_guild(g); }
            }
            "USER_UPDATE" => if let Some(p) = d.get("premium_type").and_then(Value::as_u64) { self.known.borrow_mut().premium = Some(p) },
            "GUILD_CREATE" => self.learn_guild(d),
            "GUILD_EMOJIS_UPDATE" => {
                let mut g = d.clone();
                g["id"] = d.get("guild_id").cloned().unwrap_or(Value::Null);
                self.learn_guild(&g);
            }
            _ => {}
        }
        vec![]
    }
    fn on_send_at(&self, _: u16, text: &str, clock: &Clock, cfg: &Config) -> Verdict {
        let size = match cfg.num("emojiSize") { n if n.is_finite() && n >= 16.0 => (n as u64).min(4096), _ => 48 };
        self.rewrite(text, clock.place.guild, size).map_or(Verdict::Keep, Verdict::Replace)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_emojis() {
        let t = "hi <:wave:123> and <a:dance:456>! <:bad name:1> <@5>";
        let e = emojis(t);
        assert_eq!(e.len(), 2);
        assert_eq!((e[0].name, e[0].id, e[0].animated, &t[e[0].start..e[0].end]), ("wave", 123, false, "<:wave:123>"));
        assert_eq!((e[1].name, e[1].animated, &t[e[1].start..e[1].end]), ("dance", true, "<a:dance:456>"));
    }

    #[test]
    fn links_only_what_you_cant_use() {
        let owned = FakeNitro::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::new(&p.options(), None);
        p.on_gateway(0, "READY", &json!({"user": {"premium_type": 0}, "guilds": [{"id": "1", "emojis": [{"id": "123"}]}]}), &cfg);
        let here = |g| Clock { place: crate::core::Place { channel: None, guild: g }, ..Clock::fixed(0, &|_| None) };
        assert_eq!(p.on_send_at(0, "yo <:wave:123>", &here(Some(1)), &cfg), Verdict::Keep, "this server's emoji");
        assert_eq!(p.on_send_at(0, "yo <:wave:123>!", &here(Some(2)), &cfg),
            Verdict::Replace("yo https://cdn.discordapp.com/emojis/123.webp?size=48&quality=lossless&name=wave !".into()));
        assert_eq!(p.on_send_at(0, "<a:dance:456>", &here(Some(1)), &cfg),
            Verdict::Replace("https://cdn.discordapp.com/emojis/456.gif?size=48&quality=lossless&name=dance".into()), "animated needs Nitro");
        p.on_gateway(0, "USER_UPDATE", &json!({"premium_type": 2}), &cfg);
        assert_eq!(p.on_send_at(0, "<a:dance:456>", &here(Some(1)), &cfg), Verdict::Keep, "has Nitro now");
    }

    #[test]
    fn does_nothing_before_ready() {
        assert_eq!(FakeNitro::default().rewrite("<a:x:1>", None, 48), None);
    }
}
