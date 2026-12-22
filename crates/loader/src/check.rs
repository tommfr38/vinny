//! Runs Vinny's native core outside Discord with recorded-style gateway events:
//! checks booting, settings storage, and event delivery to plugins.
//!   cargo run -p vinny-loader --bin vinny-loader-check

use vinny::core::{Effect, Outgoing, Place, Verdict};
use vinny_loader::native::{load_store, Vinny, STORE_PLUGINS};

fn main() -> std::process::ExitCode {
    let dir = std::env::temp_dir().join(format!("vinny-loader-check-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let store = dir.join("storage.json");
    let _ = std::fs::write(&store, r#"{"vinny.plugins":"{\"version\":1,\"enabled\":{\"RelationshipNotifier\":true,\"ClearURLs\":true},\"options\":{}}"}"#);
    let mut ok = true;
    let mut check = |good: bool, what: &str| { println!("{}  {what}", if good { "ok  " } else { "FAIL" }); ok &= good; };

    let mut v = Vinny::boot(store.clone());
    let running: Vec<&str> = v.rt.plugins().filter(|p| p.running).map(|p| p.name).collect();
    check(running.contains(&"RelationshipNotifier"), "RelationshipNotifier runs on Vinny's own gateway hook");
    check(running.contains(&"ClearURLs"), "ClearURLs runs on Vinny's own send hook");
    let link = "see https://example.com/?utm_source=a&id=1";
    check(v.outgoing(Outgoing::Send, link, Place::default(), None, None, &vinny_loader::native::Again::default()) == Verdict::Replace("see https://example.com/?id=1".into()), "a link you send loses its trackers");
    check(v.outgoing(Outgoing::Send, "hello", Place::default(), None, None, &vinny_loader::native::Again::default()) == Verdict::Keep, "other text goes out as written");

    // READY (whole payload, as gateway.apply carries it), then a friend removing you.
    let ready = r#"{"t":"READY","s":1,"op":0,"d":{"user":{"id":"1"},"relationships":[{"id":"42","type":1,"user":{"id":"42","username":"amy","global_name":"Amy"}}],"guilds":[]}}"#;
    let fx = v.gateway("READY", ready, None);
    v.apply(fx);
    let fx = v.gateway("RELATIONSHIP_REMOVE", r#"{"t":"RELATIONSHIP_REMOVE","s":2,"op":0,"d":{"id":"42","type":1}}"#, None);
    check(fx.iter().any(|e| matches!(e, Effect::Notify { body: Some(b), .. } if b.contains("Amy"))), "RELATIONSHIP_REMOVE → a notification naming Amy");
    check(v.gateway("UNSUBSCRIBED_EVENT", "{}", None).is_empty(), "events nobody subscribed to are ignored");

    let saved = load_store(&store).unwrap().0.get(STORE_PLUGINS).cloned().unwrap_or_default();
    check(saved.contains("RelationshipNotifier"), "settings saved to Vinny's own storage");
    let _ = std::fs::remove_dir_all(&dir);
    std::process::ExitCode::from(if ok { 0 } else { 1 })
}
