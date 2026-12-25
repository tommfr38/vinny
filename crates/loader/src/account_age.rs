//! AccountAge's texts: how old an account is, after a name. In the member list and the DM list
//! (`member_rows.rs`) and after a message's author (`name_extras.rs`). An id says when its account
//! was made, so nothing is asked and nothing is kept.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use vinny::plugins::account_age::age;

use crate::name_extras::{ChatName, Colour, Extra, Look};

static LIST: AtomicBool = AtomicBool::new(false);
static MESSAGES: AtomicBool = AtomicBool::new(false);
/// Younger accounts, in days, are yellow.
static NEW_DAYS: AtomicU64 = AtomicU64::new(0);

const MUTED: Colour = Colour::Rgb(0x8e9297);
const WARN: Colour = Colour::Rgb(0xf0b232);
/// As small as Discord's own additions to a name.
const SIZE: f32 = 12.0;

pub fn set_list(on: bool) { if LIST.swap(on, Ordering::Relaxed) != on { crate::platform_status::redraw(); } }
pub fn set_messages(on: bool) { if MESSAGES.swap(on, Ordering::Relaxed) != on { crate::platform_status::redraw(); } }
pub fn set_new_days(days: u64) { if NEW_DAYS.swap(days, Ordering::Relaxed) != days { crate::platform_status::redraw(); } }

pub fn wants_list() -> bool { LIST.load(Ordering::Relaxed) }
pub fn in_list(user: u64) -> Vec<Extra> { if wants_list() { made(user) } else { vec![] } }
pub fn in_chat(name: &ChatName) -> Vec<Extra> { if MESSAGES.load(Ordering::Relaxed) { made(name.author) } else { vec![] } }

fn made(user: u64) -> Vec<Extra> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    text(user, now, NEW_DAYS.load(Ordering::Relaxed)).into_iter().collect()
}

fn text(user: u64, now: u64, new_days: u64) -> Option<Extra> {
    let (text, new) = age(user, now, new_days)?;
    Some(Extra { look: Look::Text { text, colour: if new { WARN } else { MUTED }, size: SIZE }, tooltip: None, gap_before: 0.0, gap_after: 0.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_account_is_yellow() {
        // Discord's documented example, made 2016-04-30.
        let (id, made) = (175_928_847_299_117_063, 1_462_015_105_796);
        let look = |days: u64| match text(id, made + days * 86_400_000, 30).unwrap().look { Look::Text { text, colour, .. } => (text, colour), _ => panic!() };
        assert_eq!((look(2), look(400)), (("2d".into(), WARN), ("1y".into(), MUTED)));
        assert_eq!(text(12, made, 30), None, "not an id");
    }
}
