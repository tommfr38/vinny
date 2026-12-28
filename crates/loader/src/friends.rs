//! How many friends are online, for each signed-in account: what
//! ServerListIndicators shows. Counted as Vencord counts it: your friends (not
//! blocked people, not requests) whose status isn't offline.
//!
//! Discord has no function that answers this outside its Friends page, so it comes
//! from the events Discord itself goes by, which Vinny's thread gets anyway. They
//! are followed with the plugin off too, or a friend who came or went meanwhile
//! would be counted wrongly when it is switched on. Kept in memory, ids only. So are
//! the people you've blocked, for WhoReacted's Hide Blocked People, and with those
//! you ignore for NoBlockedMessages.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use serde_json::Value;

#[derive(Default)]
struct Account {
    friends: HashSet<u64>,
    blocked: HashSet<u64>,
    /// Ignoring somebody is a mark on the relationship; its type says whatever else they are to you.
    ignored: HashSet<u64>,
    /// Who isn't offline, friends or not: a new friend's status can come before the friendship.
    online: HashSet<u64>,
    /// When each relationship began (Unix seconds): for a request, when it was made.
    since: HashMap<u64, i64>,
    /// READY_SUPPLEMENTAL has said who is online; before that a count would be wrong.
    known: bool,
}

fn id(v: &Value) -> Option<u64> { v.as_str()?.parse().ok() }

impl Account {
    fn count(&self) -> Option<usize> { self.known.then(|| self.friends.intersection(&self.online).count()) }

    fn presence(&mut self, p: &Value) {
        let Some(who) = id(&p["user_id"]).or_else(|| id(&p["user"]["id"])) else { return };
        match p["status"].as_str() {
            Some("offline" | "invisible") => { self.online.remove(&who); }
            Some(_) => { self.online.insert(who); }
            None => {}
        }
    }

    fn ignores(&mut self, r: &Value) {
        let Some(who) = id(&r["id"]).or_else(|| id(&r["user_id"])) else { return };
        match r["user_ignored"].as_bool() {
            Some(true) => { self.ignored.insert(who); }
            Some(false) => { self.ignored.remove(&who); }
            None => {}
        }
    }

    fn began(&mut self, r: &Value) {
        let Some(who) = id(&r["id"]).or_else(|| id(&r["user_id"])) else { return };
        if let Some(when) = r["since"].as_str().and_then(vinny::util::iso_to_unix) { self.since.insert(who, when); }
    }

    fn event(&mut self, event: &str, d: &Value) {
        match event {
            "READY" => {
                *self = Account::default();
                let of = |kind: u64| d["relationships"].as_array().into_iter().flatten().filter(|r| r["type"] == kind)
                    .filter_map(|r| id(&r["id"]).or_else(|| id(&r["user_id"]))).collect();
                (self.friends, self.blocked) = (of(1), of(2));
                for r in d["relationships"].as_array().into_iter().flatten() { self.ignores(r); self.began(r); }
            }
            "READY_SUPPLEMENTAL" => {
                for p in d["merged_presences"]["friends"].as_array().into_iter().flatten() { self.presence(p); }
                self.known = true;
            }
            // With a server's id it is about that server's member list.
            "PRESENCE_UPDATE" if d["guild_id"].is_null() => self.presence(d),
            "RELATIONSHIP_ADD" => if let Some(who) = id(&d["id"]) {
                // Someone you block stops being a friend this way too.
                if d["type"] == 1 { self.friends.insert(who); } else { self.friends.remove(&who); }
                if d["type"] == 2 { self.blocked.insert(who); } else { self.blocked.remove(&who); }
                self.ignored.remove(&who);
                self.ignores(d);
                self.began(d);
            },
            // Only what changed: without the mark it stays as it was.
            "RELATIONSHIP_UPDATE" => self.ignores(d),
            "RELATIONSHIP_REMOVE" => if let Some(who) = id(&d["id"]) { self.friends.remove(&who); self.blocked.remove(&who); self.ignored.remove(&who); self.since.remove(&who); },
            _ => {}
        }
    }
}

static ACCOUNTS: Mutex<Option<HashMap<u64, Account>>> = Mutex::new(None);

/// An event for account `me` arrived. Returns whether its count changed.
pub fn seen(event: &str, json: &str, me: Option<u64>) -> bool {
    if !matches!(event, "READY" | "READY_SUPPLEMENTAL" | "PRESENCE_UPDATE" | "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" | "RELATIONSHIP_REMOVE") { return false; }
    let Ok(data) = serde_json::from_str::<Value>(json) else { return false };
    // Whole ({"t","s","op","d"}) or just "d".
    let d = if data.get("op").is_some() && data.get("d").is_some() { &data["d"] } else { &data };
    let me = if event == "READY" { id(&d["user"]["id"]).or(me) } else { me };
    let Some(me) = me else { return false };
    let mut all = ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner());
    let account = all.get_or_insert_with(HashMap::new).entry(me).or_default();
    let before = account.count();
    account.event(event, d);
    before != account.count()
}

/// How many friends of `account` are online, once Discord has said.
pub fn online(account: u64) -> Option<usize> {
    ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&account)?.count()
}

/// The people `account` has blocked.
pub fn blocked(account: u64) -> HashSet<u64> {
    ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|a| a.get(&account)).map(|a| a.blocked.clone()).unwrap_or_default()
}

/// The friends of `account`, the people it has blocked and those it ignores.
pub fn people(account: u64) -> [HashSet<u64>; 3] {
    ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|a| a.get(&account)).map(|a| [a.friends.clone(), a.blocked.clone(), a.ignored.clone()]).unwrap_or_default()
}

/// When each of `account`'s relationships began, as far as Discord has said.
pub fn since(account: u64) -> HashMap<u64, i64> {
    ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|a| a.get(&account)).map(|a| a.since.clone()).unwrap_or_default()
}

/// Whether `account` has blocked `who`, and whether it ignores them.
pub fn shut_out(account: u64, who: u64) -> (bool, bool) {
    ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|a| a.get(&account)).map_or((false, false), |a| (a.blocked.contains(&who), a.ignored.contains(&who)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignored_people_are_known_whatever_else_they_are() {
        let a = 9_100_007;
        seen("READY", &format!(r#"{{"user":{{"id":"{a}"}},"relationships":[{{"id":"1","type":1,"user_ignored":true}},{{"id":"2","type":2,"user_ignored":false}}]}}"#), None);
        assert_eq!((shut_out(a, 1), shut_out(a, 2), shut_out(a, 3)), ((false, true), (true, false), (false, false)));
        seen("RELATIONSHIP_UPDATE", r#"{"id":"1","type":1,"nickname":"x"}"#, Some(a));
        assert_eq!(shut_out(a, 1), (false, true), "a nickname changed");
        seen("RELATIONSHIP_UPDATE", r#"{"id":"1","type":1,"user_ignored":false}"#, Some(a));
        seen("RELATIONSHIP_ADD", r#"{"id":"3","type":0,"user_ignored":true}"#, Some(a));
        assert_eq!((shut_out(a, 1), shut_out(a, 3)), ((false, false), (false, true)));
        seen("RELATIONSHIP_REMOVE", r#"{"id":"3","type":0}"#, Some(a));
        assert_eq!(shut_out(a, 3), (false, false));
    }

    #[test]
    fn blocked_people_are_known_for_each_account() {
        let (a, b) = (9_100_003, 9_100_004);
        seen("READY", &format!(r#"{{"user":{{"id":"{a}"}},"relationships":[{{"id":"1","type":1}},{{"id":"2","type":2}}]}}"#), None);
        assert_eq!(blocked(a), HashSet::from([2]));
        assert!(blocked(b).is_empty());
        seen("RELATIONSHIP_ADD", r#"{"id":"1","type":2}"#, Some(a));
        seen("RELATIONSHIP_REMOVE", r#"{"id":"2","type":2}"#, Some(a));
        assert_eq!(blocked(a), HashSet::from([1]));
        seen("RELATIONSHIP_ADD", r#"{"id":"1","type":1}"#, Some(a));
        assert!(blocked(a).is_empty(), "a friend again");
    }

    #[test]
    fn friends_who_are_not_offline_are_counted_for_each_account() {
        let (a, b) = (9_100_001, 9_100_002);
        assert!(!seen("READY", &format!(r#"{{"user":{{"id":"{a}"}},"relationships":[{{"id":"1","type":1}},{{"id":"2","type":1}},{{"id":"3","type":2}},{{"user_id":"4","type":1}},{{"id":"5","type":3}}]}}"#), None));
        assert_eq!(online(a), None, "not known before Discord says who is online");
        assert!(seen("READY_SUPPLEMENTAL", r#"{"merged_presences":{"friends":[{"user_id":"1","status":"dnd"},{"user_id":"3","status":"online"},{"user_id":"5","status":"online"}]}}"#, Some(a)));
        assert_eq!(online(a), Some(1), "not the blocked one, not the request");
        let presence = |who: u64, status: &str, more: &str| format!(r#"{{"user":{{"id":"{who}"}},"status":"{status}"{more}}}"#);
        assert!(seen("PRESENCE_UPDATE", &presence(4, "idle", ""), Some(a)));
        assert!(!seen("PRESENCE_UPDATE", &presence(4, "online", ""), Some(a)), "still one of them");
        assert!(!seen("PRESENCE_UPDATE", &presence(2, "online", r#","guild_id":"7""#), Some(a)), "a server's member list");
        assert_eq!((online(a), online(b)), (Some(2), None), "the other account has its own");
        assert!(seen("PRESENCE_UPDATE", &format!(r#"{{"op":0,"t":"PRESENCE_UPDATE","s":1,"d":{}}}"#, presence(1, "offline", "")), Some(a)));
        assert!(!seen("PRESENCE_UPDATE", &presence(8, "online", ""), Some(a)), "not a friend yet");
        assert!(seen("RELATIONSHIP_ADD", r#"{"id":"8","type":1}"#, Some(a)));
        assert_eq!(online(a), Some(2));
        assert!(seen("RELATIONSHIP_ADD", r#"{"id":"8","type":2}"#, Some(a)), "blocked");
        assert!(seen("RELATIONSHIP_REMOVE", r#"{"id":"4","type":1}"#, Some(a)));
        assert_eq!(online(a), Some(0));
        assert!(!seen("PRESENCE_UPDATE", "not json", Some(a)) && !seen("PRESENCE_UPDATE", &presence(1, "online", ""), None));
        assert!(seen("READY", &format!(r#"{{"user":{{"id":"{a}"}},"relationships":[]}}"#), None), "a new connection starts over");
        assert_eq!(online(a), None);
    }

    #[test]
    fn when_a_relationship_began_is_kept() {
        let a = 7_700_001;
        seen("READY", &format!(r#"{{"user":{{"id":"{a}"}},"relationships":[{{"id":"1","type":3,"since":"1970-01-01T00:01:00+00:00"}},{{"id":"2","type":4}}]}}"#), None);
        seen("RELATIONSHIP_ADD", r#"{"id":"3","type":3,"since":"1970-01-01T00:02:00+00:00"}"#, Some(a));
        assert_eq!(since(a), HashMap::from([(1, 60), (3, 120)]));
        seen("RELATIONSHIP_REMOVE", r#"{"id":"1","type":3}"#, Some(a));
        assert_eq!(since(a), HashMap::from([(3, 120)]));
    }
}
