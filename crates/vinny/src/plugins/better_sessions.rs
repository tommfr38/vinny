//! BetterSessions (port of Vencord's check for new logins): notifies you when a
//! new login appears on your account. Vencord also lets you rename sessions in
//! its settings page; Phoenix doesn't let plugins add to that page yet.
//!
//! Vencord asks Discord's login list (`/auth/sessions`: one entry per login,
//! by `id_hash`) when it starts and, with "Check for new sessions in the
//! background" on, every few minutes; a login it hasn't saved is new, and the
//! list is saved (Vencord's DataStore) for next time.
//!
//! Vinny reads the same list whenever Discord fetches it (opening User
//! Settings does), through the loader's `VINNY_AUTH_SESSIONS`, and keeps the
//! logins seen, per account, on this computer. It can't ask for the list on
//! its own, so the check happens when Discord fetches it, not at start or on
//! a timer. Differences from Vencord:
//! - An account's first list is where it starts: Vencord notifies every login
//!   it hasn't saved, all of them the first time.
//! - "Check for new sessions in the background" watches the gateway's live
//!   connections (`SESSIONS_REPLACE`) between those reads: an entry there is a
//!   connection, so a device that reconnects can show as new. Off by default,
//!   as in Vencord. There is no interval to set: the gateway says when.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde_json::{json, Map, Value};

use crate::core::{Category, Config, Ctx, Effect, Opt, OptKind, Plugin};

const LOGINS: &str = "VINNY_AUTH_SESSIONS";
const LIVE: &str = "SESSIONS_REPLACE";
const EVENTS: [&str; 3] = [LOGINS, LIVE, "READY"];
const TITLE: &str = "BetterSessions";

/// (id, os, client) for each session in a SESSIONS_REPLACE payload; a part
/// Discord left empty or "unknown" is None.
pub fn sessions(data: &Value) -> Vec<(String, Option<String>, Option<String>)> {
    let list = data.as_array().or_else(|| data.get("sessions").and_then(Value::as_array));
    list.map(|l| {
        l.iter()
            .filter_map(|s| {
                let id = s.get("session_id")?.as_str()?.to_string();
                if id == "all" { return None; } // Discord's aggregate entry
                let info = s.get("client_info");
                let get = |k: &str| info.and_then(|i| i.get(k)).and_then(Value::as_str).filter(|v| !v.is_empty() && *v != "unknown").map(str::to_string);
                Some((id, get("os"), get("client")))
            })
            .collect()
    })
    .unwrap_or_default()
}

/// Vencord's text: "New session:\n{os} · {platform} · {location}", leaving
/// out a part Discord didn't give.
fn body(parts: &[Option<&str>]) -> String {
    let parts: Vec<&str> = parts.iter().flatten().copied().filter(|p| !p.is_empty() && *p != "unknown").collect();
    let what = if parts.is_empty() { "unknown device".to_string() } else { parts.join(" · ") };
    format!("New session:\n{what}")
}

#[derive(Default)]
struct State {
    /// Each signed-in account's name (its READY), to say which one a login is on.
    names: HashMap<Option<u64>, String>,
    /// The logins seen, by account id (saved on this computer).
    logins: BTreeMap<String, BTreeSet<String>>,
    /// What each account's live connection list held last (the background check).
    live: HashMap<Option<u64>, HashSet<String>>,
}

#[derive(Default)]
pub struct BetterSessions { state: RefCell<State> }

impl BetterSessions {
    fn notify(st: &State, me: Option<u64>, cfg: &Config, text: String) -> Effect {
        Effect::Notify {
            title: TITLE.into(),
            body: Some(text),
            timeout: (!cfg.bool("sticky")).then_some(std::time::Duration::from_secs(10)),
            about: me.zip(st.names.get(&me).cloned()),
        }
    }
    fn save(st: &State) -> Effect {
        let accounts: Map<String, Value> = st.logins.iter().map(|(id, l)| (id.clone(), json!(l))).collect();
        Effect::Remember { plugin: "BetterSessions", value: json!({ "version": 1, "accounts": accounts }) }
    }
}

impl Plugin for BetterSessions {
    fn name(&self) -> &'static str { "BetterSessions" }
    fn description(&self) -> &'static str { "Get a notification when a new login appears on your account" }
    fn category(&self) -> Category { Category::Privacy }
    fn vencord(&self) -> Option<&'static str> { Some("betterSessions") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "backgroundCheck", title: "Check for new sessions in the background", description: "Check for new sessions in the background, and display notifications when they are detected. Your login list is checked whenever Discord fetches it (opening User Settings does); in between, this watches live connections, so a device that reconnects may show as new", kind: OptKind::Bool(false) },
            Opt { key: "sticky", title: "Keep the notification until dismissed", description: "Leave it on screen until you close it", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let saved = ctx.remembered();
        let st = self.state.get_mut();
        *st = State::default();
        for (id, list) in saved.as_ref().and_then(|v| v.get("accounts")).and_then(Value::as_object).into_iter().flatten() {
            let list = list.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
            st.logins.insert(id.clone(), list);
        }
        for (i, e) in EVENTS.iter().enumerate() { ctx.subscribe(i as u16, e)?; }
        Ok(())
    }
    fn stop(&mut self) { *self.state.get_mut() = State::default(); }
    fn on_gateway(&self, _: u16, event: &str, data: &Value, me: Option<u64>, cfg: &Config) -> Vec<Effect> {
        let mut st = self.state.borrow_mut();
        let st = &mut *st;
        match event {
            "READY" => {
                if let Some(name) = data.get("user").and_then(|u| u.get("username")).and_then(Value::as_str) { st.names.insert(me, name.into()); }
                vec![]
            }
            LOGINS => {
                let Some(list) = data.get("user_sessions").and_then(Value::as_array) else { return vec![] };
                // The account on screen when Discord read it; not known: nothing to compare with.
                let Some(account) = me.map(|id| id.to_string()) else { return vec![] };
                let now: BTreeSet<String> = list.iter().filter_map(|s| s.get("id_hash")?.as_str().map(str::to_string)).collect();
                let mut fx = vec![];
                if let Some(seen) = st.logins.get(&account) {
                    for s in list {
                        let Some(id) = s.get("id_hash").and_then(Value::as_str) else { continue };
                        if seen.contains(id) { continue; }
                        let info = |k: &str| s.get("client_info").and_then(|i| i.get(k)).and_then(Value::as_str);
                        fx.push(Self::notify(st, me, cfg, body(&[info("os"), info("platform"), info("location")])));
                    }
                }
                // Logins gone since are forgotten, as Vencord's are when Settings closes.
                if st.logins.get(&account) != Some(&now) {
                    st.logins.insert(account, now);
                    fx.push(Self::save(st));
                }
                fx
            }
            LIVE => {
                if !cfg.bool("backgroundCheck") {
                    // Off: nothing is watched, and turning it on starts afresh.
                    st.live.clear();
                    return vec![];
                }
                let now = sessions(data);
                let Some(seen) = st.live.get_mut(&me) else {
                    st.live.insert(me, now.into_iter().map(|(id, _, _)| id).collect());
                    return vec![];
                };
                let new: Vec<(Option<String>, Option<String>)> = now.into_iter().filter(|(id, _, _)| seen.insert(id.clone())).map(|(_, os, client)| (os, client)).collect();
                // The live list has no location; its "client" (desktop, mobile, web) stands in for the platform.
                new.into_iter().map(|(os, client)| Self::notify(st, me, cfg, body(&[os.as_deref(), client.as_deref()]))).collect()
            }
            _ => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{encode_tag, tests::FakeHost, Runtime};

    fn s(id: &str, client: &str, os: &str) -> Value { json!({ "session_id": id, "client_info": { "client": client, "os": os } }) }
    fn on() -> Config { let mut c = Config::default(); c.set("backgroundCheck", json!(true)); c }
    fn login(id: &str, os: &str) -> Value { json!({ "id_hash": id, "client_info": { "os": os, "platform": "Discord Android", "location": "Budapest, Hungary" } }) }
    fn logins(list: &[Value]) -> Value { json!({ "user_sessions": list }) }
    fn said(fx: &[Effect]) -> Vec<String> { fx.iter().filter_map(|f| match f { Effect::Notify { body: Some(b), .. } => Some(b.clone()), _ => None }).collect() }
    fn saved(fx: &[Effect]) -> Option<Value> { fx.iter().find_map(|f| match f { Effect::Remember { value, .. } => Some(value.clone()), _ => None }) }

    #[test]
    fn a_new_login_in_discords_list_is_told_with_vencords_text() {
        let p = BetterSessions::default();
        let cfg = Config::default();
        let first = p.on_gateway(0, LOGINS, &logins(&[login("a", "Mac OS X"), login("b", "iOS")]), Some(1), &cfg);
        assert!(said(&first).is_empty(), "the first list is where it starts");
        assert_eq!(saved(&first).unwrap(), json!({"version": 1, "accounts": {"1": ["a", "b"]}}), "only the logins' id_hash is kept");
        assert!(p.on_gateway(0, LOGINS, &logins(&[login("a", "Mac OS X"), login("b", "iOS")]), Some(1), &cfg).is_empty(), "nothing new, nothing saved");
        let fx = p.on_gateway(0, LOGINS, &logins(&[login("a", "Mac OS X"), login("c", "Android")]), Some(1), &cfg);
        assert_eq!(said(&fx), ["New session:\nAndroid · Discord Android · Budapest, Hungary"], "whatever backgroundCheck says: it is Vencord's check itself");
        assert_eq!(saved(&fx).unwrap()["accounts"]["1"], json!(["a", "c"]), "a login gone is forgotten");
        assert!(said(&p.on_gateway(0, LOGINS, &logins(&[login("b", "iOS")]), Some(1), &cfg)).len() == 1, "one that came back is new again, as in Vencord");
    }

    #[test]
    fn each_account_has_its_own_logins_and_says_which() {
        let p = BetterSessions::default();
        let cfg = Config::default();
        p.on_gateway(0, "READY", &json!({"user": {"id": "2", "username": "alt"}}), Some(2), &cfg);
        p.on_gateway(0, LOGINS, &logins(&[login("a", "Mac OS X")]), Some(1), &cfg);
        assert!(said(&p.on_gateway(0, LOGINS, &logins(&[login("x", "Windows")]), Some(2), &cfg)).is_empty(), "another account's first list isn't new logins");
        let fx = p.on_gateway(0, LOGINS, &logins(&[login("x", "Windows"), login("y", "Linux")]), Some(2), &cfg);
        assert!(matches!(fx.first(), Some(Effect::Notify { about: Some((2, n)), .. }) if n == "alt"), "{fx:?}");
        assert!(p.on_gateway(0, LOGINS, &logins(&[login("a", "Mac OS X")]), None, &cfg).is_empty(), "an account not known: nothing compared or saved");
    }

    /// The logins seen are kept across starts (Vencord's DataStore).
    #[test]
    fn what_was_seen_is_kept_for_next_time() {
        let mut host = FakeHost::default();
        let mut rt = Runtime::new(vec![Box::new(BetterSessions::default())]);
        rt.set_enabled(&mut host, "BetterSessions", true);
        let gw = |rt: &Runtime, d: Value| rt.on_gateway(encode_tag(0, 0), LOGINS, &d, Some(1));
        host.remembered = saved(&gw(&rt, logins(&[login("a", "Mac OS X")])));
        rt.set_enabled(&mut host, "BetterSessions", false);
        rt.set_enabled(&mut host, "BetterSessions", true);
        assert_eq!(said(&gw(&rt, logins(&[login("a", "Mac OS X"), login("n", "Android")]))), ["New session:\nAndroid · Discord Android · Budapest, Hungary"], "not a first list any more");
    }

    #[test]
    fn the_background_check_is_off_by_default_as_in_vencord() {
        let p = BetterSessions::default();
        let opt = p.options().into_iter().find(|o| o.key == "backgroundCheck").unwrap();
        assert!(matches!(opt.kind, OptKind::Bool(false)));
        let cfg = Config::default();
        assert!(p.on_gateway(0, LIVE, &json!([s("a", "desktop", "windows")]), Some(1), &cfg).is_empty());
        assert!(p.on_gateway(0, LIVE, &json!([s("a", "desktop", "windows"), s("b", "mobile", "ios")]), Some(1), &cfg).is_empty(), "off: no notifications");
    }

    #[test]
    fn background_first_update_is_the_baseline_then_new_ones_notify() {
        let p = BetterSessions::default();
        let cfg = on();
        assert!(p.on_gateway(0, LIVE, &json!([s("a", "desktop", "windows"), s("all", "", "")]), Some(1), &cfg).is_empty());
        assert!(p.on_gateway(0, LIVE, &json!([s("a", "desktop", "windows")]), Some(1), &cfg).is_empty());
        let fx = p.on_gateway(0, LIVE, &json!([s("a", "desktop", "windows"), s("b", "mobile", "android")]), Some(1), &cfg);
        assert_eq!(said(&fx), ["New session:\nandroid · mobile"]);
        assert!(p.on_gateway(0, LIVE, &json!([s("b", "mobile", "android")]), Some(1), &cfg).is_empty(), "no repeat");
        assert!(matches!(&fx[0], Effect::Notify { title, timeout: Some(_), .. } if title == "BetterSessions"), "follows the sticky setting (unset = false here)");
    }

    #[test]
    fn background_each_account_has_its_own_list() {
        for order in [[5, 6], [6, 5]] {
            let p = BetterSessions::default();
            let cfg = on();
            let lists = |acc: u64| if acc == 5 { json!([s("a", "desktop", "osx"), s("b", "mobile", "ios")]) } else { json!([s("x", "desktop", "linux"), s("y", "web", "windows")]) };
            for acc in order { assert!(p.on_gateway(0, LIVE, &lists(acc), Some(acc), &cfg).is_empty(), "another account's sessions aren't new logins"); }
            for acc in order { assert!(p.on_gateway(0, LIVE, &lists(acc), Some(acc), &cfg).is_empty()); }
            let fx = p.on_gateway(0, LIVE, &json!([s("a", "desktop", "osx"), s("b", "mobile", "ios"), s("c", "web", "linux")]), Some(5), &cfg);
            assert_eq!(fx.len(), 1, "a new one on account 5");
            assert!(p.on_gateway(0, LIVE, &lists(6), Some(6), &cfg).is_empty(), "6 is unchanged");
        }
    }

    #[test]
    fn turning_the_background_check_off_and_on_starts_afresh() {
        let p = BetterSessions::default();
        p.on_gateway(0, LIVE, &json!([s("a", "desktop", "osx")]), Some(1), &on());
        p.on_gateway(0, LIVE, &json!([s("a", "desktop", "osx"), s("b", "mobile", "ios")]), Some(1), &Config::default());
        assert!(p.on_gateway(0, LIVE, &json!([s("a", "desktop", "osx"), s("b", "mobile", "ios")]), Some(1), &on()).is_empty(), "the first list after turning it on is the starting point");
    }

    #[test]
    fn sticky_logins_have_no_deadline() {
        let p = BetterSessions::default();
        let mut cfg = on();
        cfg.set("sticky", json!(true));
        p.on_gateway(0, LIVE, &json!([]), None, &cfg);
        let fx = p.on_gateway(0, LIVE, &json!([s("a", "mobile", "ios")]), None, &cfg);
        assert!(matches!(fx.as_slice(), [Effect::Notify { timeout: None, .. }]));
    }

    #[test]
    fn describes_devices() {
        let v = json!([{ "session_id": "x", "client_info": { "client": "web", "os": "unknown" } }, { "session_id": "y" }]);
        assert_eq!(sessions(&v), [("x".into(), None, Some("web".into())), ("y".into(), None, None)]);
        assert_eq!(body(&[None, Some("web")]), "New session:\nweb");
        assert_eq!(body(&[None, None]), "New session:\nunknown device");
        assert_eq!(body(&[Some("Android"), Some(""), Some("Budapest, Hungary")]), "New session:\nAndroid · Budapest, Hungary");
        assert!(sessions(&json!({"nope": 1})).is_empty());
    }
}
