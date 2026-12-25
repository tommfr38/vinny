//! What Discord itself knows about the custom emoji in a text you are sending or
//! saving: whose they are, whether you may use emoji from elsewhere in this
//! channel, whether you have Nitro. For FakeNitro, which decides with it as
//! Vencord's does ([`EmojiFacts`]).
//!
//! Stable 2.0.102170 (`vault/Research/Message Send.md`, "FakeNitro's facts"; addresses and
//! their proof: `vault/Research/Port 989 Emoji.md`).
//! Discord answers such questions from its cache: one big struct behind a
//! read/write lock. It may be taken at both hook points: before a message is
//! sent, `send_hook.rs` already asks for the channel's server there, which takes
//! it; before an edit is saved, the hooked function takes it itself. Vinny takes
//! it the way Discord does, asks Discord's own functions, copies what it needs
//! and gives the lock back before any plugin runs. Nothing is kept and nothing belongs to Vinny:
//! every answer is a number or is borrowed from the cache.
//!
//! Only asked when a running plugin wants it and the text has a custom emoji.
//! Anything that isn't as expected means no facts, and no facts means the plugin
//! leaves the text alone. Nothing is logged but counts (D15).

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::OnceLock;

use vinny::core::{EmojiFact, EmojiFacts};
use vinny_hook::inline::safe_read;

type Range = (u64, u64, u64);

/// `(lock, &place in the source) -> guard`: takes the cache's lock for reading.
pub(crate) const LOCK: Range = (0xc4a46a4, 0xc4a479c, 0x7c745359ae8f3037);
/// `(&guard)`: gives it back.
pub(crate) const UNLOCK: Range = (0xb924ae0, 0xb924c24, 0x487d690b2b5eb915);
/// `(channels, &channel id) -> &record`, or 0.
pub(crate) const CHANNEL: Range = (0xe0e91d4, 0xe0e9318, 0x0f1376040cdfaea6);
/// `(cache, channel id) -> bits`: your permissions there, 0 if Discord can't say.
pub(crate) const PERMISSIONS: Range = (0xe162d40, 0xe163594, 0x1fe2b644e2fad9a8);
/// `(cache, channel id, what for) -> Asking`.
const ASKING: Range = (0xc6bec68, 0xc6bed74, 0x739ee376d5cf549f);
/// `(&Asking, server id) -> (ptr, length)`: your roles there.
const MY_ROLES: Range = (0xc6d4d38, 0xc6d4e54, 0x92bf05429972f4f9);
// "may use" `(&Asking, emoji's server, your roles there, their number, &emoji) -> answer`
// belongs to `emoji_unlock.rs`, which checks it and hooks it; Vinny asks its original.

const CALLED: [Range; 6] = [LOCK, UNLOCK, CHANNEL, PERMISSIONS, ASKING, MY_ROLES];

/// Not called. Each one reads the cache the way Vinny does below, so it shows
/// that the layout is still this one: the emoji of a server by id; an emoji's
/// name; your permissions in a server; a thread's channel; your Nitro; the emoji
/// you may use from every server (which also takes the lock as Vinny does).
const READ_ALIKE: [Range; 6] = [
    (0x62da1a8, 0x62da32c, 0xb29951aefbc73964),
    (0xc6b306c, 0xc6b3180, 0x066494676a2dbc7a),
    (0xe16a7d0, 0xe16aaac, 0x0e240eb168b5d109),
    (0xde56eb8, 0xde570fc, 0x60253fe44e99fd9d),
    (0xe131980, 0xe131af4, 0x9ca9e864adcad1e8),
    (0xb842888, 0xb842d08, 0x8b4d294285d1da60),
];

/// The lock in the cache's allocation (the client's `+0x7d8`), and the cache
/// itself after the lock's own word.
pub(crate) const CACHE_LOCK: u64 = 0x10;
pub(crate) const LOCKED: u64 = 0x10;

/// In the cache. Whether there is a signed-in user (2: no).
const ME: u64 = 0x3870;
const NOBODY: u64 = 2;
/// That user's `premium_type`: a byte that says it is there, and the byte.
const PREMIUM_TYPE: u64 = 0x3a84;
pub(crate) const CHANNELS: u64 = 0x3af0;
/// The servers, by id: a hash table (control bytes, mask, room left, count). The
/// entries lie before the control bytes, the first one last.
pub(crate) const SERVERS: u64 = 0xbde8;
pub(crate) const SERVER_SIZE: u64 = 0x3c8;
/// A server's emoji (pointer, length), counted back from its entry's end.
const SERVER_EMOJI: u64 = 0xf0;

/// In a channel's record: whether it has a server, the server, the channel's type.
const CHANNEL_SERVER: u64 = 0x0;
const CHANNEL_TYPE: u64 = 0xbc;
/// The types Discord's own permission check counts as private: DM, group, and
/// 18. Its bits for them are fixed, and say nothing about emoji or links.
const PRIVATE: [u16; 3] = [1, 3, 18];

/// An emoji's record: there (1) or not, id, roles, name, three yes/no bytes.
const EMOJI_SIZE: usize = 0x50;
const EMOJI_ROLES: usize = 0x28;
const EMOJI_NAME: usize = 0x38;
const EMOJI_ANIMATED: usize = 0x48;
const EMOJI_MANAGED: usize = 0x49;
const EMOJI_AVAILABLE: usize = 0x4a;
/// A shared string's text comes after its two counters.
const SHARED_TEXT: u64 = 0x10;

const VIEW_CHANNEL: u64 = 1 << 10;
pub(crate) const EMBED_LINKS: u64 = 1 << 14;
const USE_EXTERNAL_EMOJIS: u64 = 1 << 18;

/// "What for": an emoji in a message.
const CHAT: u8 = 3;
/// "may use"'s two answers for a role-subscription emoji you don't have.
const NO_SUBSCRIPTION: [u8; 2] = [4, 5];

/// More than Discord has of each; a bigger number isn't one.
const MOST_SERVERS: u64 = 1 << 16;
const MOST_EMOJI: u64 = 1 << 14;
const MOST_ROLES: u64 = 1 << 12;
const LONGEST_NAME: u64 = 1 << 8;

/// What Discord's `LOCK` hands out: the lock, and its note of who holds it.
#[repr(C)]
pub(crate) struct Guard { pub(crate) lock: u64, pub(crate) note: [u64; 3] }

/// A `core::panic::Location` as Discord's Rust lays it out: where a lock was
/// taken, for its messages about locks.
#[repr(C)]
pub(crate) struct Location { pub(crate) file: *const u8, pub(crate) len: usize, pub(crate) line: u32, pub(crate) column: u32 }
// It only points at a constant.
unsafe impl Sync for Location {}

impl Location {
    /// `file` ends in a NUL, which isn't counted.
    pub(crate) const fn of(file: &'static [u8]) -> Location { Location { file: file.as_ptr(), len: file.len() - 1, line: 1, column: 1 } }
}

pub(crate) type Lock = unsafe extern "C-unwind" fn(u64, *const Location) -> Guard;
pub(crate) type Unlock = unsafe extern "C-unwind" fn(*mut Guard);
pub(crate) type ChannelOf = unsafe extern "C-unwind" fn(u64, *const u64) -> u64;
pub(crate) type PermissionsIn = unsafe extern "C-unwind" fn(u64, u64) -> u64;

static HERE: Location = Location::of(b"vinny/emoji_facts.rs\0");

/// Who asks about an emoji, and where: what "may use" decides with.
#[repr(C)]
#[derive(Clone, Copy)]
struct Asking {
    in_server: u64,
    server: u64,
    cache: u64,
    /// The channel has permissions at all (not a DM).
    permissions: u8,
    external: u8,
    nitro_everywhere: u8,
    nitro_animated: u8,
    what_for: u8,
}

#[repr(C)]
struct Roles { ptr: u64, len: u64 }

/// Discord's functions, where they are in this process.
#[derive(Clone, Copy)]
struct Discord {
    lock: Lock,
    unlock: Unlock,
    channel: ChannelOf,
    permissions: PermissionsIn,
    asking: unsafe extern "C-unwind" fn(u64, u64, u8) -> Asking,
    my_roles: unsafe extern "C-unwind" fn(*const Asking, u64) -> Roles,
    may_use: unsafe extern "C-unwind" fn(*const Asking, u64, u64, u64, u64) -> u32,
}

static DISCORD: OnceLock<Discord> = OnceLock::new();

/// Research only: `VINNY_PREMIUM=0` makes the facts say you have no Nitro, to
/// see what FakeNitro does without it on an account that has it.
pub(crate) fn pretend_no_nitro() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(|| std::env::var("VINNY_PREMIUM").as_deref() == Ok("0"))
}

/// The cache, locked for reading until this is dropped (a panic of Discord's
/// own on the way gives the lock back too).
pub(crate) struct Locked { guard: Guard, unlock: Unlock }

impl Locked {
    /// # Safety
    /// `cache` must be the client's cache, and this thread may take its lock;
    /// `lock` and `unlock` are Discord's.
    pub(crate) unsafe fn new(lock: Lock, unlock: Unlock, cache: u64, here: &'static Location) -> Locked {
        Locked { guard: unsafe { lock(cache + CACHE_LOCK, here) }, unlock }
    }
    pub(crate) fn cache(&self) -> u64 { self.guard.lock + LOCKED }
}

impl Drop for Locked {
    fn drop(&mut self) { unsafe { (self.unlock)(&mut self.guard) } }
}

pub(crate) fn word(bytes: &[u8], at: usize) -> Option<u64> { Some(u64::from_le_bytes(bytes.get(at..at.checked_add(8)?)?.try_into().ok()?)) }
pub(crate) fn byte(bytes: &[u8], at: usize) -> Option<u8> { bytes.get(at).copied() }

/// An emoji found in the cache: its server, where its record is, the record.
struct Found { id: u64, server: u64, at: u64, record: Vec<u8> }

/// A server's entry in the cache: its id, and the address just past the entry.
pub(crate) struct Server { pub id: u64, pub end: u64 }

/// The servers you are in. `Err` if the cache doesn't look as it should.
///
/// Reads memory safely (unmapped memory is an `Err`). `cache` is the locked
/// cache, and this thread must keep others from writing to it meanwhile.
pub(crate) fn servers(cache: u64) -> Result<Vec<Server>, &'static str> {
    let odd = "the list of servers isn't where Vinny expects it";
    let table = safe_read(cache + SERVERS, 0x20).ok_or(odd)?;
    let [Some(control), Some(mask), Some(left), Some(count)] = [0x0, 0x8, 0x10, 0x18].map(|at| word(&table, at)) else { return Err(odd) };
    if count == 0 { return Ok(vec![]); }
    let slots = mask.checked_add(1).filter(|n| n.is_power_of_two() && *n <= MOST_SERVERS).ok_or(odd)?;
    if count.checked_add(left).is_none_or(|n| n > slots) || control <= slots * SERVER_SIZE { return Err(odd); }
    let bytes = safe_read(control, slots as usize).ok_or(odd)?;
    // The top bit of a control byte is set where there is no entry.
    let full: Vec<u64> = (0u64..).zip(&bytes).filter(|(_, b)| **b & 0x80 == 0).map(|(i, _)| i).collect();
    if full.len() as u64 != count { return Err(odd); }
    full.into_iter().map(|slot| {
        let end = control - slot * SERVER_SIZE;
        let id = safe_read(end - SERVER_SIZE, 8).and_then(|b| word(&b, 0)).filter(|id| *id != 0).ok_or(odd)?;
        Ok(Server { id, end })
    }).collect()
}

/// The text of a shared string, from its pointer and length as the cache has
/// them. `None` if it isn't one of 1 to `longest` bytes.
pub(crate) fn shared_text(ptr: u64, len: u64, longest: u64) -> Option<String> {
    if ptr < 0x1000 || len == 0 || len > longest { return None; }
    String::from_utf8(safe_read(ptr + SHARED_TEXT, len as usize)?).ok()
}

/// The records of the emoji in `ids`, from the servers you are in. An id nobody
/// has is simply missing. `Err` if the cache doesn't look as it should.
///
/// Reads memory safely, under the cache's lock.
fn find(cache: u64, ids: &[u64]) -> Result<Vec<Found>, &'static str> {
    let odd = "a server's emoji aren't where Vinny expects them";
    let mut found = Vec::with_capacity(ids.len());
    for Server { id: server, end } in servers(cache)? {
        if found.len() == ids.len() { break; }
        let list = safe_read(end - SERVER_EMOJI, 0x10).ok_or(odd)?;
        let (Some(at), Some(len)) = (word(&list, 0), word(&list, 8)) else { return Err(odd) };
        if len == 0 { continue; }
        if len > MOST_EMOJI || !at.is_multiple_of(8) { return Err(odd); }
        let records = safe_read(at, len as usize * EMOJI_SIZE).ok_or(odd)?;
        for (i, record) in (0u64..).zip(records.chunks_exact(EMOJI_SIZE)) {
            if word(record, 0) != Some(1) { continue; }
            let Some(id) = word(record, 8).filter(|id| ids.contains(id)) else { continue };
            if found.iter().any(|f: &Found| f.id == id) { continue; }
            found.push(Found { id, server, at: at + i * EMOJI_SIZE as u64, record: record.to_vec() });
        }
    }
    Ok(found)
}

/// A list of ids in the cache.
pub(crate) fn id_list(ptr: u64, len: u64) -> Result<Vec<u64>, &'static str> {
    let odd = "a list of roles isn't where Vinny expects it";
    if len == 0 { return Ok(vec![]); }
    if len > MOST_ROLES || !ptr.is_multiple_of(8) { return Err(odd); }
    let bytes = safe_read(ptr, len as usize * 8).ok_or(odd)?;
    Ok(bytes.chunks_exact(8).filter_map(|b| word(b, 0)).collect())
}

/// The emoji's record as a fact, given your roles in its server and whether it
/// belongs to a role subscription you don't have.
fn fact(f: &Found, mine: &[u64], no_subscription: bool) -> Result<EmojiFact, &'static str> {
    let odd = "an emoji's record isn't what Vinny expects";
    let r = &f.record;
    let flag = |at| match byte(r, at) { Some(0) => Ok(false), Some(1) => Ok(true), _ => Err(odd) };
    let (Some(roles), Some(roles_len)) = (word(r, EMOJI_ROLES), word(r, EMOJI_ROLES + 8)) else { return Err(odd) };
    let (Some(name), Some(name_len)) = (word(r, EMOJI_NAME), word(r, EMOJI_NAME + 8)) else { return Err(odd) };
    let name = shared_text(name, name_len, LONGEST_NAME).ok_or(odd)?;
    Ok(EmojiFact {
        id: f.id,
        server: f.server,
        name,
        animated: flag(EMOJI_ANIMATED)?,
        managed: flag(EMOJI_MANAGED)?,
        available: flag(EMOJI_AVAILABLE)?,
        my_role: id_list(roles, roles_len)?.iter().any(|r| mine.contains(r)),
        no_subscription,
    })
}

/// Vinny's own part of the work: a panic in it is an `Err`.
pub(crate) fn careful<T>(f: impl FnOnce() -> Result<T, &'static str>) -> Result<T, &'static str> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(Err("Vinny failed while reading them"))
}

/// The facts about the emoji in `ids` and about you in `channel`.
///
/// # Safety
/// `cache` must be the client's cache, on a thread that may take its lock now.
unsafe fn collect(discord: &Discord, cache: u64, channel: u64, ids: &[u64], no_nitro: bool) -> Result<EmojiFacts, &'static str> {
    let locked = unsafe { Locked::new(discord.lock, discord.unlock, cache, &HERE) };
    let cache = locked.cache();

    let found = careful(|| find(cache, ids))?;
    let premium = premium_type(cache)?;
    let place = unsafe { where_to(discord.channel, discord.permissions, cache, channel) }?;
    let (server, external, embed, bits) = (place.server, place.may(USE_EXTERNAL_EMOJIS), place.may(EMBED_LINKS), place.bits);

    let mut asking = unsafe { (discord.asking)(cache, channel, CHAT) };
    if asking.cache != cache || asking.what_for != CHAT || (asking.external == 1) != (bits & USE_EXTERNAL_EMOJIS != 0) {
        return Err("Discord's check of an emoji isn't what Vinny expects");
    }
    // Everything allowed: what is left of the answer is about the emoji's roles.
    (asking.permissions, asking.external, asking.nitro_everywhere, asking.nitro_animated) = (0, 1, 1, 1);
    let mut emojis = Vec::with_capacity(found.len());
    for f in &found {
        let roles = unsafe { (discord.my_roles)(&asking, f.server) };
        let answer = unsafe { (discord.may_use)(&asking, f.server, roles.ptr, roles.len, f.at) };
        emojis.push(careful(|| fact(f, &id_list(roles.ptr, roles.len)?, NO_SUBSCRIPTION.contains(&(answer as u8))))?);
    }
    Ok(EmojiFacts { nitro: premium > 0 && !no_nitro, server, external, embed, emojis })
}

/// Your `premium_type` (0 none, 1 Nitro Classic, 2 Nitro, 3 Nitro Basic), from the locked `cache`.
pub(crate) fn premium_type(cache: u64) -> Result<u8, &'static str> {
    careful(|| {
        let odd = "your account isn't where Vinny expects it";
        let me = safe_read(cache + ME, 8).and_then(|b| word(&b, 0)).ok_or(odd)?;
        if me == NOBODY { return Err("Discord doesn't know your account yet"); }
        let b = safe_read(cache + PREMIUM_TYPE, 2).ok_or(odd)?;
        match (byte(&b, 0), byte(&b, 1)) { (Some(0), _) => Ok(0), (Some(1), Some(kind)) => Ok(kind), _ => Err(odd) }
    })
}

/// Where a message goes: its server (`None` for a DM or group, and only
/// then) and your permission bits there, as Discord answers. A DM's or group's
/// bits are Discord's fixed set, which says nothing about emoji, stickers or
/// links: everything counts as allowed there, as in Vencord.
pub(crate) struct Where { pub(crate) server: Option<u64>, pub(crate) bits: u64, /** A thread or a forum post. */ pub(crate) thread: bool }

impl Where {
    /// Whether you may do `what` (a permission bit) there.
    pub(crate) fn may(&self, what: u64) -> bool {
        if research_denied() & what != 0 { return false; }
        self.server.is_none() || self.bits & what != 0
    }
}

/// Research only: `VINNY_RESEARCH_DENY=embed,attach` answers "no" for Embed Links and Attach
/// Files everywhere (DMs too), to see FakeNitro's "Hold on!" questions where you have both.
/// Unset in a plain launch: nothing is denied.
fn research_denied() -> u64 {
    static DENIED: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *DENIED.get_or_init(|| {
        let list = std::env::var("VINNY_RESEARCH_DENY").unwrap_or_default();
        let bit = |name: &str, bit: u64| if list.split(',').any(|w| w.trim() == name) { bit } else { 0 };
        let denied = bit("embed", EMBED_LINKS) | bit("attach", crate::sticker_facts::ATTACH_FILES);
        if denied != 0 { crate::log(&format!("research: VINNY_RESEARCH_DENY={list}: Discord's answer is \"no\" for these everywhere")); }
        denied
    })
}

/// [`Where`] `channel` is, from Discord's own functions.
///
/// # Safety
/// `cache` is the locked cache, on the thread that holds the lock; `channel_of`
/// and `permissions` are Discord's.
pub(crate) unsafe fn where_to(channel_of: ChannelOf, permissions: PermissionsIn, cache: u64, channel: u64) -> Result<Where, &'static str> {
    let record = unsafe { channel_of(cache + CHANNELS, &channel) };
    if record == 0 { return Err("Discord doesn't know this channel"); }
    let (server, kind) = careful(|| {
        let odd = "the channel isn't what Vinny expects";
        let b = safe_read(record + CHANNEL_SERVER, 0x10).ok_or(odd)?;
        let t = safe_read(record + CHANNEL_TYPE, 2).ok_or(odd)?;
        let kind = u16::from_le_bytes([byte(&t, 0).ok_or(odd)?, byte(&t, 1).ok_or(odd)?]);
        match (word(&b, 0), word(&b, 8)) {
            (Some(1), Some(server)) if server != 0 => Ok((Some(server), kind)),
            (Some(0), _) => Ok((None, kind)),
            _ => Err(odd),
        }
    })?;
    let bits = unsafe { permissions(cache, channel) };
    match server {
        _ if PRIVATE.contains(&kind) => Ok(Where { server: None, bits, thread: false }),
        // No bits at all is Discord's "don't know"; where you can write, you can read.
        Some(_) if bits & VIEW_CHANNEL == 0 => Err("Discord can't say what you may do in this channel"),
        Some(server) => Ok(Where { server: Some(server), bits, thread: matches!(kind, 10..=12) }),
        None => Err("this channel is neither in a server nor private"),
    }
}

/// What Discord knows about the custom emoji in `text`, about to be sent to or
/// saved in `channel`. `None` if no running plugin asks, the text has none, or
/// Discord can't say.
///
/// # Safety
/// `cache` must be the client's cache (its `+0x7d8`) or 0, at one of the two
/// hook points, on the thread Discord runs them on.
pub unsafe fn of(cache: u64, channel: u64, text: &str) -> Option<EmojiFacts> {
    if !crate::native::emoji_facts_wanted() || cache == 0 || channel == 0 { return None; }
    let ids = catch_unwind(|| vinny::plugins::fake_nitro::emoji_ids(text)).unwrap_or_default();
    if ids.is_empty() { return None; }
    let discord = DISCORD.get()?;
    let facts = unsafe { collect(discord, cache, channel, &ids, pretend_no_nitro()) };
    let _ = catch_unwind(|| crate::log(&match &facts {
        Ok(f) => format!("emoji: asked Discord about {} custom emoji in the text; it knows {}", ids.len(), f.emojis.len()),
        Err(why) => format!("emoji: {why}; FakeNitro leaves this text alone"),
    }));
    facts.ok()
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    match CALLED.into_iter().chain(READ_ALIKE).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(range) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => Ok(()),
    }
}

/// Finds Discord's functions if this is the build Vinny knows. Patches nothing.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    // Its one owner checks it (and hooks it): `emoji_unlock::install` goes first.
    let may_use = crate::emoji_unlock::original().ok_or("Discord's \"may you use this emoji\" isn't what Vinny knows")?;
    let at = |range: Range| (m.text_base + slide + range.0) as usize;
    let discord = unsafe {
        Discord {
            lock: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, *const Location) -> Guard>(at(LOCK)),
            unlock: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*mut Guard)>(at(UNLOCK)),
            channel: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, *const u64) -> u64>(at(CHANNEL)),
            permissions: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64) -> u64>(at(PERMISSIONS)),
            asking: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64, u8) -> Asking>(at(ASKING)),
            my_roles: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*const Asking, u64) -> Roles>(at(MY_ROLES)),
            // Discord's own answer even where FakeNitro's picker hook sits on it.
            may_use: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*const Asking, u64, u64, u64, u64) -> u32>(may_use),
        }
    };
    DISCORD.set(discord).map_err(|_| "already found".to_string())?;
    if pretend_no_nitro() { crate::log("research: VINNY_PREMIUM=0, so FakeNitro is told you have no Nitro"); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const CHANNEL_ID: u64 = 0xc4a;
    const HERE_ID: u64 = 0x5e7;
    const THERE_ID: u64 = 0x5e8;

    thread_local! {
        /// Locks held, and how often one was taken.
        static HELD: Cell<(i32, u32)> = const { Cell::new((0, 0)) };
        static BITS: Cell<u64> = const { Cell::new(0) };
        static RECORD: Cell<u64> = const { Cell::new(0) };
        static MINE: RefCell<Vec<u64>> = const { RefCell::new(vec![]) };
        static ANSWER: Cell<u32> = const { Cell::new(0xffff_ffff) };
        static ASKED: RefCell<Vec<(u64, u64, u8)>> = const { RefCell::new(vec![]) };
        static PANICS: Cell<bool> = const { Cell::new(false) };
    }

    unsafe extern "C-unwind" fn lock(lock: u64, at: *const Location) -> Guard {
        let at = unsafe { &*at };
        assert_eq!(unsafe { std::slice::from_raw_parts(at.file, at.len + 1) }, b"vinny/emoji_facts.rs\0");
        HELD.with(|h| h.set((h.get().0 + 1, h.get().1 + 1)));
        Guard { lock, note: [1, 2, 3] }
    }
    unsafe extern "C-unwind" fn unlock(guard: *mut Guard) {
        assert_eq!(unsafe { (*guard).note }, [1, 2, 3], "the guard comes back as it was");
        HELD.with(|h| h.set((h.get().0 - 1, h.get().1)));
    }
    fn locked() { assert_eq!(HELD.get().0, 1, "only under the lock"); }
    unsafe extern "C-unwind" fn channel(_: u64, id: *const u64) -> u64 { locked(); assert_eq!(unsafe { *id }, CHANNEL_ID); RECORD.get() }
    unsafe extern "C-unwind" fn permissions(_: u64, _: u64) -> u64 {
        locked();
        if PANICS.get() { panic!("Discord's own panic"); }
        BITS.get()
    }
    unsafe extern "C-unwind" fn asking(cache: u64, _: u64, what_for: u8) -> Asking {
        locked();
        Asking { in_server: 1, server: HERE_ID, cache, permissions: 1, external: (BITS.get() >> 18 & 1) as u8, nitro_everywhere: 0, nitro_animated: 0, what_for }
    }
    unsafe extern "C-unwind" fn my_roles(_: *const Asking, _: u64) -> Roles { locked(); MINE.with_borrow(|m| Roles { ptr: m.as_ptr() as u64, len: m.len() as u64 }) }
    unsafe extern "C-unwind" fn may_use(a: *const Asking, server: u64, _: u64, _: u64, emoji: u64) -> u32 {
        locked();
        let a = unsafe { &*a };
        assert_eq!((a.permissions, a.external, a.nitro_everywhere, a.nitro_animated, a.what_for), (0, 1, 1, 1, CHAT));
        let id = unsafe { *((emoji + 8) as *const u64) };
        ASKED.with_borrow_mut(|s| s.push((server, id, a.what_for)));
        ANSWER.get()
    }
    const FAKE: Discord = Discord { lock, unlock, channel, permissions, asking, my_roles, may_use };

    /// A cache as Discord lays it out, with two servers, in this test's memory.
    struct Cache { whole: Vec<u64>, table: Vec<u64>, record: Vec<u64>, _keep: Vec<Vec<u64>> }

    /// An emoji's record: id, name, roles, animated/managed/available.
    fn emoji(id: u64, name: &str, roles: &[u64], flags: [u8; 3], keep: &mut Vec<Vec<u64>>) -> Vec<u64> {
        let mut text = vec![0u8; 16];
        text.extend(name.as_bytes());
        text.resize(text.len().next_multiple_of(8), 0);
        keep.push(text.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect());
        let name_at = keep.last().unwrap().as_ptr() as u64;
        keep.push(if roles.is_empty() { vec![0] } else { roles.to_vec() });
        let roles_at = keep.last().unwrap().as_ptr() as u64;
        vec![1, id, 0, 0, roles.len() as u64, roles_at, roles.len() as u64, name_at, name.len() as u64, u64::from_le_bytes([flags[0], flags[1], flags[2], 0, 0, 0, 0, 0])]
    }

    impl Cache {
        fn new() -> Cache {
            let mut keep = vec![];
            let here = [emoji(100, "here", &[], [0, 0, 1], &mut keep), emoji(101, "dance", &[], [1, 0, 1], &mut keep)].concat();
            let there = [emoji(200, "there", &[], [0, 0, 1], &mut keep), emoji(201, "sub", &[70, 71], [0, 1, 1], &mut keep), emoji(202, "gone", &[], [0, 0, 0], &mut keep)].concat();
            // Eight slots, two of them full, then the control bytes (and the first group again).
            let (slots, words) = (8, SERVER_SIZE as usize / 8);
            let mut table = vec![0u64; slots * words + 2];
            let mut control = [0xffu8; 16];
            for (slot, id, list) in [(1, HERE_ID, here), (6, THERE_ID, there)] {
                control[slot] = 0x15;
                let end = (slots - slot) * words;
                table[end - words] = id;
                table[end - SERVER_EMOJI as usize / 8] = list.as_ptr() as u64;
                table[end - SERVER_EMOJI as usize / 8 + 1] = (list.len() / 10) as u64;
                keep.push(list);
            }
            for (i, c) in control.chunks_exact(8).enumerate() { table[slots * words + i] = u64::from_le_bytes(c.try_into().unwrap()); }
            let mut cache = Cache { whole: vec![0; 0xc000 / 8], table, record: vec![0; 0xc0 / 8], _keep: keep };
            let control_at = cache.table.as_ptr() as u64 + (slots * words * 8) as u64;
            for (i, v) in [control_at, 7, 5, 2].into_iter().enumerate() { cache.set(SERVERS + i as u64 * 8, v); }
            cache.set(ME, 1);
            cache.nitro(Some(2));
            cache.place(Some(HERE_ID), 0, VIEW_CHANNEL | EMBED_LINKS | USE_EXTERNAL_EMOJIS);
            RECORD.set(cache.record.as_ptr() as u64);
            cache
        }
        /// `at` counts from the locked cache, as in the module.
        fn set(&mut self, at: u64, v: u64) { self.whole[(CACHE_LOCK + LOCKED + at) as usize / 8] = v; }
        fn nitro(&mut self, kind: Option<u8>) { self.set(PREMIUM_TYPE & !7, u64::from_le_bytes([9, 9, 9, 9, kind.is_some() as u8, kind.unwrap_or(7), 9, 9])); }
        fn place(&mut self, server: Option<u64>, kind: u16, bits: u64) {
            (self.record[0], self.record[1]) = (server.is_some() as u64, server.unwrap_or(7));
            self.record[0xb8 / 8] = (kind as u64) << 32;
            BITS.set(bits);
        }
        fn ask(&self, ids: &[u64]) -> Result<EmojiFacts, &'static str> { self.ask_as(ids, false) }
        fn ask_as(&self, ids: &[u64], no_nitro: bool) -> Result<EmojiFacts, &'static str> {
            let before = HELD.get().1;
            let out = unsafe { collect(&FAKE, self.whole.as_ptr() as u64, CHANNEL_ID, ids, no_nitro) };
            assert_eq!(HELD.get(), (0, before + 1), "taken once, given back");
            out
        }
    }

    #[test]
    fn the_layouts_are_discords() {
        assert_eq!((size_of::<Guard>(), size_of::<Asking>(), size_of::<Location>()), (0x20, 0x20, 0x18));
        assert_eq!(std::mem::offset_of!(Asking, permissions), 0x18);
        assert_eq!(std::mem::offset_of!(Asking, what_for), 0x1c);
    }

    #[test]
    fn every_emoji_discord_has_comes_with_its_record() {
        let c = Cache::new();
        MINE.set(vec![5, 71]);
        ANSWER.set(0xff);
        let f = c.ask(&[200, 101, 999, 201, 202]).unwrap();
        assert_eq!((f.nitro, f.server, f.external, f.embed), (true, Some(HERE_ID), true, true));
        let mut got: Vec<_> = f.emojis.iter().map(|e| (e.id, e.server, e.name.as_str(), [e.animated, e.managed, e.available, e.my_role, e.no_subscription])).collect();
        got.sort_unstable();
        assert_eq!(got, [
            (101, HERE_ID, "dance", [true, false, true, false, false]),
            (200, THERE_ID, "there", [false, false, true, false, false]),
            (201, THERE_ID, "sub", [false, true, true, true, false]),
            (202, THERE_ID, "gone", [false, false, false, false, false]),
        ], "999 is nobody's: no fact, not a guess");
        ASKED.with_borrow(|a| assert!(a.contains(&(THERE_ID, 201, CHAT)) && a.contains(&(HERE_ID, 101, CHAT)), "asked about each with its own server and record"));
        ANSWER.set(4);
        assert!(c.ask(&[201]).unwrap().emojis[0].no_subscription);
        ANSWER.set(0x105);
        assert!(c.ask(&[201]).unwrap().emojis[0].no_subscription, "Discord's answer is its low byte");
        ANSWER.set(0);
        assert!(!c.ask(&[201]).unwrap().emojis[0].no_subscription, "only the subscription answers count");
    }

    #[test]
    fn your_nitro_and_the_research_switch() {
        let mut c = Cache::new();
        for (kind, nitro) in [(None, false), (Some(0), false), (Some(1), true), (Some(2), true), (Some(3), true)] {
            c.nitro(kind);
            assert_eq!(c.ask(&[200]).unwrap().nitro, nitro, "{kind:?}");
            assert!(!c.ask_as(&[200], true).unwrap().nitro);
        }
        c.nitro(Some(2));
        let (with, without) = (c.ask(&[200]).unwrap(), c.ask_as(&[200], true).unwrap());
        assert_eq!(EmojiFacts { nitro: true, ..without }, with, "it changes nothing else");
    }

    #[test]
    fn where_it_is_sent() {
        let mut c = Cache::new();
        c.place(Some(HERE_ID), 0, VIEW_CHANNEL);
        let f = c.ask(&[200]).unwrap();
        assert_eq!((f.server, f.external, f.embed), (Some(HERE_ID), false, false));
        c.place(Some(HERE_ID), 11, VIEW_CHANNEL | EMBED_LINKS);
        let f = c.ask(&[200]).unwrap();
        assert_eq!((f.server, f.external, f.embed), (Some(HERE_ID), false, true), "a thread");
        for kind in PRIVATE {
            c.place(None, kind, 0x318e40);
            let f = c.ask(&[200]).unwrap();
            assert_eq!((f.server, f.external, f.embed), (None, true, true), "private: everything goes");
        }
    }

    #[test]
    fn what_isnt_known_is_an_error_and_never_a_guess() {
        let mut c = Cache::new();
        c.place(Some(HERE_ID), 0, 0);
        assert!(c.ask(&[200]).is_err(), "no permissions known");
        c.place(None, 0, u64::MAX);
        assert!(c.ask(&[200]).is_err(), "a server's channel without a server isn't a DM");
        c.place(Some(HERE_ID), 0, u64::MAX);
        assert!(c.ask(&[200]).is_ok());
        RECORD.set(0);
        assert!(c.ask(&[200]).is_err(), "no such channel");
        RECORD.set(c.record.as_ptr() as u64);
        c.set(ME, NOBODY);
        assert!(c.ask(&[200]).is_err(), "nobody signed in");
        c.set(ME, 0);
        assert!(c.ask(&[200]).is_ok());
        c.set(PREMIUM_TYPE & !7, 0x0707_0707_0707_0707);
        assert!(c.ask(&[200]).is_err(), "not a yes or a no");
    }

    #[test]
    fn a_cache_that_looks_different_is_refused() {
        let bad = |what: &str, change: &dyn Fn(&mut Cache)| {
            let mut c = Cache::new();
            change(&mut c);
            assert!(c.ask(&[200]).is_err(), "{what}");
        };
        bad("not a hash table's size", &|c| c.set(SERVERS + 8, 6));
        bad("far too big", &|c| c.set(SERVERS + 8, u64::MAX));
        bad("another count than entries", &|c| c.set(SERVERS + 0x18, 3));
        bad("nowhere", &|c| c.set(SERVERS, 0x10));
        bad("unmapped", &|c| c.set(SERVERS, 0x7fff_ffff_0000));
        let end = |slot: usize| (8 - slot) * SERVER_SIZE as usize / 8;
        bad("more emoji than there are", &|c| c.table[end(6) - SERVER_EMOJI as usize / 8 + 1] = 1 << 40);
        bad("emoji nowhere", &|c| c.table[end(6) - SERVER_EMOJI as usize / 8] = 0x18);
        let mut c = Cache::new();
        c.set(SERVERS + 0x18, 0);
        assert_eq!(c.ask(&[200]).unwrap().emojis, vec![], "no servers: no emoji known");
    }

    #[test]
    fn a_panic_in_discord_gives_the_lock_back() {
        let c = Cache::new();
        PANICS.set(true);
        let out = catch_unwind(AssertUnwindSafe(|| c.ask(&[200])));
        PANICS.set(false);
        assert!(out.is_err(), "it passes through");
        assert_eq!(HELD.get().0, 0);
    }

    #[test]
    fn nothing_is_asked_without_a_plugin_that_wants_it() {
        // No plugin asked in this process's host, so the cache (here: nonsense) isn't touched.
        assert_eq!(unsafe { of(0x10, 1, "<:a:1>") }, None);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen
    /// copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn these_are_the_functions_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert_eq!(check(&m), Ok(()));
        let mut other = file.clone();
        let text = m.section("__TEXT", "__text").unwrap();
        other[(text.offset + m.text_base + ASKING.0 + 8 - text.addr) as usize] ^= 1;
        assert!(check(&vinny_hook::macho::MachO::parse(&other).unwrap()).is_err(), "one changed bit is refused");
    }
}
