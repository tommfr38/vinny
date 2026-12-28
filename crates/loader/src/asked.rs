//! What draws want to know but may not wait for: a draw asks, a thread of Vinny's own finds the
//! answer, and the windows are drawn again. (Discord's cache may not be locked in a draw.)

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Condvar, Mutex, MutexGuard, Once};

struct State<K, V> {
    account: u64,
    /// The answer, and in which `age` it was found.
    known: HashMap<K, (V, u64)>,
    /// Goes up when answers may have changed: older ones are asked for again.
    age: u64,
    asked: Vec<K>,
}

pub struct Asked<K: 'static, V: 'static> {
    state: Mutex<Option<State<K, V>>>,
    wake: Condvar,
    started: Once,
    /// (account, what): on the thread.
    find: fn(u64, K) -> V,
}

/// Answers kept, and questions waiting, at most.
const MOST: usize = 5000;
const WAITING: usize = 500;
/// No `age` of an answer.
const OLD: u64 = u64::MAX;

impl<K: Copy + Eq + Hash, V: Clone + PartialEq> State<K, V> {
    fn new(account: u64) -> Self { State { account, known: HashMap::new(), age: 0, asked: vec![] } }

    /// What is known, though it may be old. What isn't, or is old, is asked for.
    fn get(&mut self, account: u64, key: K) -> Option<V> {
        if self.account != account { *self = State::new(account); }
        let known = self.known.get(&key);
        if known.is_none_or(|k| k.1 != self.age) && !self.asked.contains(&key) && self.asked.len() < WAITING { self.asked.push(key); }
        known.map(|k| k.0.clone())
    }

    /// Whether there are any.
    fn missing(&mut self, none: fn(&V) -> bool) -> bool {
        let mut any = false;
        for (value, age) in self.known.values_mut() {
            if none(value) { (*age, any) = (OLD, true); }
        }
        any
    }

    /// Whether that is news.
    fn found(&mut self, key: K, value: V, age: u64) -> bool {
        self.asked.retain(|k| *k != key);
        if self.known.len() >= MOST { self.known.clear(); }
        let new = self.known.get(&key).is_none_or(|old| old.0 != value);
        self.known.insert(key, (value, age));
        new
    }
}

impl<K: Copy + Eq + Hash + Send, V: Clone + PartialEq + Send> Asked<K, V> {
    pub const fn new(find: fn(u64, K) -> V) -> Self { Asked { state: Mutex::new(None), wake: Condvar::new(), started: Once::new(), find } }

    fn state(&self) -> MutexGuard<'_, Option<State<K, V>>> { self.state.lock().unwrap_or_else(|e| e.into_inner()) }

    /// For draws. `None`: not known yet; it is drawn again once it is.
    pub fn get(&'static self, key: K) -> Option<V> {
        let account = crate::gateway::screen_account()?;
        self.started.call_once(|| if let Err(e) = std::thread::Builder::new().name("vinny-asked".into()).spawn(|| self.work()) { crate::log(&format!("no thread: {e}")); });
        let mut s = self.state();
        let s = s.get_or_insert_with(|| State::new(account));
        let known = s.get(account, key);
        if !s.asked.is_empty() { self.wake.notify_one(); }
        known
    }

    /// Answers may have changed. They are used until the new ones are here.
    pub fn old(&self) { if let Some(s) = self.state().as_mut() { s.age += 1; } }
    /// Something came that could give those an answer that had none: they are looked for again.
    pub fn missing(&self, none: fn(&V) -> bool) {
        if self.state().as_mut().is_some_and(|s| s.missing(none)) { crate::platform_status::redraw(); }
    }
    pub fn forget(&self) { *self.state() = None; }

    fn work(&self) {
        loop {
            let (account, age, asked) = {
                let mut s = self.state();
                while s.as_ref().is_none_or(|s| s.asked.is_empty()) { s = self.wake.wait(s).unwrap_or_else(|e| e.into_inner()); }
                let Some(s) = s.as_ref() else { continue };
                (s.account, s.age, s.asked.clone())
            };
            let mut news = false;
            for key in asked {
                let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (self.find)(account, key)));
                if let Some(s) = self.state().as_mut().filter(|s| s.account == account) {
                    match found { Ok(value) => news |= s.found(key, value, age), Err(_) => s.asked.retain(|k| *k != key) }
                }
            }
            if news { crate::platform_status::redraw(); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_thing_is_asked_for_once_and_kept_while_it_is_read_again() {
        let mut s = State::<u64, &str>::new(1);
        assert_eq!(s.get(1, 10), None);
        s.get(1, 10);
        assert_eq!(s.asked, [10]);
        assert!(s.found(10, "a", 0));
        assert_eq!((s.get(1, 10), s.asked.len()), (Some("a"), 0));
        s.age += 1;
        assert_eq!((s.get(1, 10), s.asked.len()), (Some("a"), 1), "the old one stays meanwhile");
        assert!(!s.found(10, "a", 1), "nothing new to draw");
        s.found(11, "", 1);
        assert!(s.missing(|v| v.is_empty()));
        s.get(1, 10);
        s.get(1, 11);
        assert_eq!(s.asked, [11], "only the one without an answer");
        assert_eq!(s.get(2, 10), None, "another account");
    }
}
