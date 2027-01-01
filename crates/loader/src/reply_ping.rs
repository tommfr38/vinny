//! Whether a new reply pings, for NoReplyMention (stable 2.0.102170).
//!
//! Every reply in Discord starts in one function, the message action
//! `(&{pane, window, cx}, what, message id, flag)` of `message_actions.rs`: the
//! menu's and the toolbar's Reply, the reply key, and MessageClickActions'
//! double-click, which calls it too. For a reply the flag means "without the
//! ping" (Shift was held), and it is where the reply bar's "@ ON" starts.
//! Vinny changes that flag as the plugin says and nothing else, so the bar shows
//! what will be sent and its switch still works. A reply to yourself never
//! pings, whatever the flag: that is Discord's own rule.
//!
//! Who wrote the message comes from Discord's cache, and their roles in its
//! server; the cache's lock is taken and given back before Discord goes on. What
//! can't be read counts as "not in the lists". Nothing about a message is logged.
//! `vault/Research/Message Plugins - Sending.md` has what each address was read from.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;

use vinny::plugins::no_reply_mention::Rules;
use vinny_hook::inline::safe_read;

use crate::emoji_facts::{id_list, where_to, word, ChannelOf, Location, Lock, Locked, PermissionsIn, Unlock, CHANNEL, LOCK, PERMISSIONS, UNLOCK};
use crate::message_actions::{Action, REPLY};

type Range = (u64, u64, u64);

const NAME: &str = "NoReplyMention";

/// `(cx) -> what the pane's account has`, and `(that) -> &Client`.
const STORE: Range = (0x3d06ea0, 0x3d06f2c, 0xb58bd51cf4b4fd59);
const CLIENT_REF: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
/// `(cache, server, user) -> &member`, 0 if Discord hasn't loaded them.
const MEMBER: Range = (0xca4d360, 0xca4d454, 0x93d8ffd42b3660a7);
/// Not called: your own roles in a server, read from the same member ([`MEMBER_ROLES`]).
const MY_ROLES: Range = (0xc6d4d38, 0xc6d4e54, 0x92bf05429972f4f9);

const CHECKED: [Range; 8] = [STORE, CLIENT_REF, MEMBER, MY_ROLES, LOCK, UNLOCK, CHANNEL, PERMISSIONS];

/// In a member: where their role ids are, then how many.
const MEMBER_ROLES: u64 = 0x38;

static HERE: Location = Location::of(b"vinny/reply_ping.rs\0");

struct Discord {
    store: unsafe extern "C-unwind" fn(u64) -> u64,
    client_ref: unsafe extern "C-unwind" fn(u64) -> u64,
    member: unsafe extern "C-unwind" fn(u64, u64, u64) -> u64,
    lock: Lock,
    unlock: Unlock,
    channel: ChannelOf,
    permissions: PermissionsIn,
}

static DISCORD: OnceLock<Discord> = OnceLock::new();
static ORIGINAL: AtomicU64 = AtomicU64::new(0);

static RUNS: AtomicBool = AtomicBool::new(false);

thread_local! { static AS_ASKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

/// Runs `f` with its replies started as they ask (QuickReply's own Enabled / Disabled).
pub(crate) fn as_asked(f: impl FnOnce()) {
    struct Back;
    impl Drop for Back { fn drop(&mut self) { AS_ASKED.set(false); } }
    // Also when `f` panics, which its caller catches.
    let _back = Back;
    AS_ASKED.set(true);
    f();
}

/// The plugin starts or stops.
pub fn set(runs: bool) { RUNS.store(runs, Ordering::Relaxed); }

/// The plugin's settings now; `None` while it is off.
fn rules() -> Option<Rules> {
    if !RUNS.load(Ordering::Relaxed) { return None; }
    Some(Rules {
        users: crate::native::text_setting(NAME, "userList"),
        roles: crate::native::text_setting(NAME, "roleList"),
        ping_listed: crate::native::text_setting(NAME, "shouldPingListed") != "false",
        inverse_shift: crate::native::named_setting(NAME, "inverseShiftReply") == Some(true),
    })
}

fn author(json: &str) -> Option<u64> {
    serde_json::from_str::<serde_json::Value>(json).ok()?.get("author")?.get("id")?.as_str()?.parse().ok()
}

/// Who wrote `message`, and their roles in its server.
///
/// # Safety
/// `cx` is the pane's Context, on Discord's UI thread, which doesn't hold the cache's lock.
unsafe fn writer(d: &Discord, pane: u64, message: u64, cx: u64) -> Option<(u64, Vec<u64>)> {
    let channel = crate::question::pane_channel(pane)?;
    let client = unsafe { (d.client_ref)((d.store)(cx)) };
    let (channel, json) = crate::cached_messages::message(client, channel, false, message)?;
    let id = author(&json)?;
    Some((id, unsafe { roles_of(d, client, channel, id) }?))
}

/// The roles `id` has in the server of `channel`, none in a private chat.
///
/// # Safety
/// As [`writer`], with its client.
unsafe fn roles_of(d: &Discord, client: u64, channel: u64, id: u64) -> Option<Vec<u64>> {
    let cache = crate::cached_messages::cache_of(client)?;
    let locked = unsafe { Locked::new(d.lock, d.unlock, cache, &HERE) };
    let cache = locked.cache();
    let roles = unsafe { where_to(d.channel, d.permissions, cache, channel) }.ok().and_then(|w| w.server).and_then(|server| {
        let member = unsafe { (d.member)(cache, server, id) };
        if member == 0 { return None; }
        let b = safe_read(member + MEMBER_ROLES, 0x10)?;
        id_list(word(&b, 0)?, word(&b, 8)?).ok()
    });
    Some(roles.unwrap_or_default())
}

/// Whether a reply Vinny starts itself to a message of `author`'s in `channel` pings: `None` while
/// the plugin doesn't run.
///
/// # Safety
/// As [`writer`], with a client of Discord's.
pub(crate) unsafe fn pings(client: u64, channel: u64, author: u64) -> Option<bool> {
    let (rules, d) = (rules()?, DISCORD.get()?);
    let roles = unsafe { roles_of(d, client, channel, author) };
    Some(flag_for(&rules, roles.map(|r| (author, r)), 0) & 1 == 0)
}

/// The flag a reply starts with, given the one Discord came with (Shift's).
fn flag_for(rules: &Rules, writer: Option<(u64, Vec<u64>)>, flag: u32) -> u32 {
    let (author, roles) = writer.map_or((None, vec![]), |(id, roles)| (Some(id), roles));
    u32::from(!rules.should_mention(author, &roles, flag & 1 != 0))
}

unsafe extern "C-unwind" fn action(place: *const [u64; 3], what: u8, message: u64, flag: u32) {
    let ours = (what == REPLY && !AS_ASKED.get()).then(|| catch_unwind(AssertUnwindSafe(|| {
        let (rules, d) = (rules()?, DISCORD.get()?);
        // SAFETY: Discord's own arguments, borrowed for this call; it reads them the same way.
        let [pane, _, cx] = unsafe { *place };
        Some(flag_for(&rules, unsafe { writer(d, pane, message, cx) }, flag))
    })).ok().flatten()).flatten();
    // SAFETY: what `install` put there: the function this one stands in for.
    let original: Action = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(place, what, message, ours.unwrap_or(flag)) }
}

/// Hooks the message action if this is the build Vinny knows. After `message_actions`, which
/// checks the action itself, its steps and its tables, and `cached_messages`.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    let at = crate::message_actions::action().ok_or("Discord's message actions aren't what Vinny knows")?;
    if !crate::cached_messages::found() { return Err("Vinny can't read messages here".into()); }
    if let Some(r) = CHECKED.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    vinny_hook::points::hookable(m, at as u64 - slide)?;
    let f = |r: Range| (m.text_base + slide + r.0) as usize;
    // SAFETY: each is the function its type says, by the hashes above.
    let discord = unsafe {
        Discord {
            store: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64) -> u64>(f(STORE)),
            client_ref: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64) -> u64>(f(CLIENT_REF)),
            member: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64, u64) -> u64>(f(MEMBER)),
            lock: std::mem::transmute::<usize, Lock>(f(LOCK)),
            unlock: std::mem::transmute::<usize, Unlock>(f(UNLOCK)),
            channel: std::mem::transmute::<usize, ChannelOf>(f(CHANNEL)),
            permissions: std::mem::transmute::<usize, PermissionsIn>(f(PERMISSIONS)),
        }
    };
    DISCORD.set(discord).map_err(|_| "already installed".to_string())?;
    let hook = unsafe { vinny_hook::inline::install(at, action as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_is_without_the_ping() {
        let rules = Rules { users: "42".into(), roles: "7".into(), ping_listed: true, inverse_shift: false };
        assert_eq!(flag_for(&rules, Some((42, vec![])), 0), 0, "a listed user is pinged");
        assert_eq!(flag_for(&rules, Some((42, vec![])), 1), 1, "not with Shift");
        assert_eq!(flag_for(&rules, Some((1, vec![7])), 0), 0, "a listed role");
        assert_eq!(flag_for(&rules, Some((1, vec![])), 0), 1);
        assert_eq!(flag_for(&rules, None, 0), 1, "unknown: not listed");
    }

    #[test]
    fn a_reply_that_panics_doesnt_switch_the_plugin_off() {
        assert!(catch_unwind(|| as_asked(|| panic!("a test"))).is_err());
        assert!(!AS_ASKED.get());
    }

    #[test]
    fn a_messages_author() {
        assert_eq!(author(r#"{"id":"1","author":{"id":"42","username":"a"}}"#), Some(42));
        for odd in ["", "{}", r#"{"author":{}}"#, r#"{"author":{"id":"x"}}"#] { assert_eq!(author(odd), None); }
    }

    /// `cargo test -p vinny-loader reply_ping -- --ignored --skip live`
    #[test]
    #[ignore]
    fn this_is_the_discord_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in CHECKED.into_iter().chain([crate::message_actions::ACTION]) {
            assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0);
        }
        vinny_hook::points::hookable(&m, m.text_base + crate::message_actions::ACTION.0).unwrap();
    }
}
