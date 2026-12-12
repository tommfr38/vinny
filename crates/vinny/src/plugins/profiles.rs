//! Profile data Discord's client has already loaded, picked up from its
//! `/users/{id}/profile` responses (so Vinny never fetches profiles itself and
//! can't trip rate limits). Used by UserMessagesPronouns and ShowConnections.

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::Value;

use crate::core::Effect;

#[derive(Default)]
pub struct Seen<T> { data: RefCell<HashMap<u64, T>>, redraw: RefCell<Vec<u64>> }

impl<T: Clone> Seen<T> {
    pub fn get(&self, user: u64) -> Option<T> { self.data.borrow().get(&user).cloned() }
    /// Stores what a profile response says (`None` forgets), queuing a redraw on change.
    pub fn learn(&self, profile: &Value, read: impl Fn(&Value) -> Option<T>) where T: PartialEq {
        let Some(user) = profile.get("user").and_then(|u| u.get("id")).and_then(|i| i.as_str()?.parse().ok()) else { return };
        let new = read(profile);
        let mut data = self.data.borrow_mut();
        if data.get(&user) == new.as_ref() { return; }
        match new { Some(v) => { data.insert(user, v); } None => { data.remove(&user); } }
        if data.len() > 10_000 { data.clear(); }
        self.redraw.borrow_mut().push(user);
    }
    pub fn take_redraws(&self) -> Vec<Effect> { self.redraw.borrow_mut().drain(..).map(|u| Effect::Redraw(Some(u))).collect() }
    pub fn clear(&self) { self.data.borrow_mut().clear(); self.redraw.borrow_mut().clear(); }
}
