//! MemberCount (port of Vencord's): online and total member counts in the server
//! tooltip. Counts come from Discord's API at most once every 5 minutes per server.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Decoration, Effect, HttpMethod, Plugin, RenderCtx, Slot, ThenFx};

const FRESH_MS: u64 = 5 * 60 * 1000;

/// 12345 → "12,345"
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 { out.push(','); }
        out.push(c);
    }
    out
}

#[derive(Clone, Copy)]
struct Counts { at_ms: u64, online: Option<u64>, total: Option<u64> }

#[derive(Default)]
pub struct MemberCount {
    counts: Rc<RefCell<HashMap<u64, Counts>>>,
    loading: Rc<RefCell<HashSet<u64>>>,
    queue: RefCell<Vec<(u64, u64)>>,
}

impl Plugin for MemberCount {
    fn name(&self) -> &'static str { "MemberCount" }
    fn description(&self) -> &'static str { "Shows a server's online and total member counts in its tooltip" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("memberCount") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.decorate(0, Slot::ServerTooltip, 0) }
    fn stop(&mut self) { self.counts.borrow_mut().clear(); self.loading.borrow_mut().clear(); self.queue.borrow_mut().clear(); }
    fn render_at(&self, _: u16, guild: u64, ctx: &RenderCtx, _: &Config) -> Option<Decoration> {
        let known = self.counts.borrow().get(&guild).copied();
        if known.is_none_or(|c| ctx.now_ms.saturating_sub(c.at_ms) > FRESH_MS) && self.loading.borrow_mut().insert(guild) {
            self.queue.borrow_mut().push((guild, ctx.now_ms));
        }
        let c = known?;
        let mut parts = vec![];
        if let Some(o) = c.online { parts.push(format!("🟢 {} online", thousands(o))); }
        if let Some(t) = c.total { parts.push(format!("👥 {} members", thousands(t))); }
        (!parts.is_empty()).then(|| Decoration { text: parts.join("  "), color: None })
    }
    fn take_later(&self) -> Vec<Effect> {
        self.queue.borrow_mut().drain(..).map(|(guild, now)| {
            let (counts, loading) = (self.counts.clone(), self.loading.clone());
            Effect::Request {
                method: HttpMethod::Get,
                path: format!("/guilds/{guild}?with_counts=true"),
                body: None,
                then: ThenFx::new(move |status, body| {
                    loading.borrow_mut().remove(&guild);
                    let v: Value = if status == 200 { serde_json::from_str(body).unwrap_or_default() } else { Value::Null };
                    let online = v.get("approximate_presence_count").and_then(Value::as_u64);
                    let total = v.get("approximate_member_count").and_then(Value::as_u64);
                    // Remember failures too, so a broken server isn't asked on every hover.
                    counts.borrow_mut().insert(guild, Counts { at_ms: now, online, total });
                    vec![Effect::Redraw(Some(guild))]
                }),
            }
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Names, Place};

    #[test]
    fn formats() { assert_eq!((thousands(0), thousands(999), thousands(1234), thousands(1_234_567)), ("0".into(), "999".into(), "1,234".into(), "1,234,567".into())); }

    #[test]
    fn fetches_once_then_shows() {
        let owned = MemberCount::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::default();
        let names = Names::default();
        let at = |now| RenderCtx { now_ms: now, names: &names, place: Place::default(), me: None };
        assert!(p.render_at(0, 9, &at(1), &cfg).is_none());
        assert!(p.render_at(0, 9, &at(2), &cfg).is_none());
        let fx = p.take_later();
        assert_eq!(fx.len(), 1, "one request while loading");
        let Effect::Request { path, then, .. } = &fx[0] else { panic!() };
        assert_eq!(path, "/guilds/9?with_counts=true");
        assert_eq!((then.0)(200, r#"{"approximate_presence_count":1234,"approximate_member_count":5678}"#), vec![Effect::Redraw(Some(9))]);
        assert_eq!(p.render_at(0, 9, &at(3), &cfg).unwrap().text, "🟢 1,234 online  👥 5,678 members");
        assert!(p.take_later().is_empty(), "fresh");
        p.render_at(0, 9, &at(3 + FRESH_MS + 1), &cfg);
        assert_eq!(p.take_later().len(), 1, "stale: refresh");
    }
}
