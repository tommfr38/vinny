//! What Discord itself knows about the sticker waiting above the chat box when a
//! message is sent with it, and about you in the channel: whose sticker it is,
//! its kind, whether you have Nitro and may use other servers' stickers, embed
//! links and attach files there. For FakeNitro's sticker bypass, which decides
//! with it as Vencord's does ([`StickerFacts`]).
//!
//! Stable 2.0.101989 (`vault/Research/FakeNitro Stickers Send.md`, Q5). Read
//! under Discord's cache lock, as `emoji_facts.rs` reads emoji, with Discord's
//! own sticker lookup. Nothing is kept. Anything that isn't as expected means no
//! facts, and no facts means FakeNitro leaves the sticker alone. Nothing is
//! logged but counts and lengths (D15).

use std::sync::OnceLock;

use vinny::core::{StickerFact, StickerFacts};
use vinny_hook::inline::safe_read;

use crate::emoji_facts::{
    byte, careful, premium_type, where_to, word, ChannelOf, Location, Lock, Locked, PermissionsIn, Unlock, CHANNEL, EMBED_LINKS, LOCK,
    PERMISSIONS, UNLOCK,
};

type Range = (u64, u64, u64);

/// `(stickers, id) -> &record`, or 0: Discord's own lookup (packs, servers,
/// the rest). Reads only; the caller holds the cache's lock.
const STICKER: Range = (0xe42f8cc, 0xe42faf0, 0x71ee9a3a9992c606);

/// Not called. Each one reads a sticker's record the way Vinny does below: the
/// check before a sticker is sent (its lookup, name and format); Discord's
/// "can you send this sticker" (its pack, server, available and kind bytes);
/// a helper that looks a sticker up from the locked cache as Vinny does.
const READ_ALIKE: [Range; 3] = [
    (0xb7da34c, 0xb7da6ac, 0x43a379106554469a),
    (0xde7a018, 0xde7a2ac, 0x57fd7a862b757bad),
    (0xe079ae4, 0xe079b08, 0x23df0f970711e608),
];

/// The stickers, in the locked cache ([`Locked::cache`]; the check above adds
/// `0xaed8` to the lock's own word, which is 0x10 before it).
const STICKERS: u64 = 0xaec8;
/// What the lookup reads of the stickers before anything else: the two tables'
/// control bytes (the servers' only if there are any), and the list's first
/// entry, read even when the list is empty.
const SERVERS_CONTROL: usize = 0xe0;
const SERVERS_LEN: usize = 0xf8;
const PACKS_CONTROL: usize = 0x108;
const LIST_FIRST: usize = 0x160;
const LIST_NEXT: u64 = 0x130;
const MAP: usize = 0x168;

/// A sticker's record: pack `Option` (bit 0 of the first word), server
/// `Option` (word, then the id), name `String` (capacity, pointer, length), id,
/// available, kind (1 Discord's pack, 2 a server's), `format_type`.
const RECORD: usize = 0x120;
const PACK: usize = 0x0;
const SERVER: usize = 0x10;
const NAME: usize = 0xc0;
const ID: usize = 0x110;
const AVAILABLE: usize = 0x118;
const KIND: usize = 0x119;
const FORMAT: usize = 0x11a;
const STANDARD: u8 = 1;
const OF_A_SERVER: u8 = 2;
/// `format_type`s: PNG, APNG.
const PNG: u8 = 1;
pub const APNG: u8 = 2;

pub(crate) const ATTACH_FILES: u64 = 1 << 15;
const USE_EXTERNAL_STICKERS: u64 = 1 << 37;

/// Longer than any sticker name (Discord allows 30 characters).
const LONGEST_NAME: u64 = 1 << 8;

static HERE: Location = Location::of(b"vinny/sticker_facts.rs\0");

#[derive(Clone, Copy)]
struct Discord {
    lock: Lock,
    unlock: Unlock,
    channel: ChannelOf,
    permissions: PermissionsIn,
    sticker: unsafe extern "C-unwind" fn(u64, u64) -> u64,
}

static DISCORD: OnceLock<Discord> = OnceLock::new();

/// Whether the stickers at `map` look as Discord's lookup reads them: every
/// pointer it follows first can be read. A wrong address is a crash in Discord's
/// own code, so this is asked before every lookup.
fn map_looks_right(map: u64) -> bool {
    let Some(m) = safe_read(map, MAP) else { return false };
    let readable = |at: Option<u64>| at.is_some_and(|p| p >= 0x1000 && safe_read(p, 8).is_some());
    let first = word(&m, LIST_FIRST);
    readable(word(&m, PACKS_CONTROL))
        && (word(&m, SERVERS_LEN) == Some(0) || readable(word(&m, SERVERS_CONTROL)))
        && readable(first.and_then(|f| f.checked_add(LIST_NEXT)))
}

/// The sticker's record as a fact. `Err` if it isn't what Vinny expects.
fn fact(r: &[u8], id: u64) -> Result<StickerFact, &'static str> {
    let odd = "a sticker's record isn't what Vinny expects";
    if word(r, ID) != Some(id) { return Err(odd); }
    let flag = |at| match byte(r, at) { Some(0) => Ok(false), Some(1) => Ok(true), _ => Err(odd) };
    let standard = match (word(r, PACK).map(|w| w & 1), byte(r, KIND)) {
        (Some(1), Some(STANDARD)) => true,
        (Some(0), Some(OF_A_SERVER)) => false,
        _ => return Err(odd),
    };
    let server = match (word(r, SERVER), word(r, SERVER + 8)) {
        (Some(0), _) => None,
        (Some(_), Some(s)) if s != 0 => Some(s),
        _ => return Err(odd),
    };
    let (Some(cap), Some(ptr), Some(len)) = (word(r, NAME), word(r, NAME + 8), word(r, NAME + 16)) else { return Err(odd) };
    if len == 0 || len > LONGEST_NAME || len > cap || ptr < 0x1000 { return Err(odd); }
    let name = String::from_utf8(safe_read(ptr, len as usize).ok_or(odd)?).map_err(|_| odd)?;
    let format = researched(byte(r, FORMAT).ok_or(odd)?, standard);
    Ok(StickerFact { id, name, format, available: flag(AVAILABLE)?, standard, server })
}

/// The sticker's format, or APNG for a server PNG sticker under the research
/// switch ([`crate::sticker_file::research_apng`]).
fn researched(format: u8, standard: bool) -> u8 {
    if format == PNG && !standard && crate::sticker_file::research_apng().is_some() { APNG } else { format }
}

/// The facts about sticker `id` and about you in `channel`. `Ok(None)` if
/// Discord doesn't have the sticker (Vencord leaves such a one alone).
///
/// # Safety
/// `cache` must be the client's cache, on a thread that may take its lock now.
unsafe fn collect(discord: &Discord, cache: u64, channel: u64, id: u64, no_nitro: bool) -> Result<Option<StickerFacts>, &'static str> {
    let locked = unsafe { Locked::new(discord.lock, discord.unlock, cache, &HERE) };
    let cache = locked.cache();
    let premium = premium_type(cache)?;
    let place = unsafe { where_to(discord.channel, discord.permissions, cache, channel) }?;
    if !careful(|| Ok(map_looks_right(cache + STICKERS)))? { return Err("the stickers aren't where Vinny expects them"); }
    let record = unsafe { (discord.sticker)(cache + STICKERS, id) };
    if record == 0 { return Ok(None); }
    let sticker = careful(|| fact(&safe_read(record, RECORD).ok_or("a sticker's record isn't readable")?, id))?;
    Ok(Some(StickerFacts {
        premium: if no_nitro { 0 } else { premium },
        server: place.server,
        external: place.may(USE_EXTERNAL_STICKERS),
        embed: place.may(EMBED_LINKS),
        attach: place.may(ATTACH_FILES),
        sticker,
    }))
}

/// What Discord knows about sticker `id`, about to be sent to `channel` from
/// the chat box. `None` if no running plugin asks, or Discord can't say.
///
/// # Safety
/// `cache` must be the client's cache (its `+0x7d8`) or 0, on Discord's UI
/// thread, where the chat box sends.
pub unsafe fn of(cache: u64, channel: u64, id: u64) -> Option<StickerFacts> {
    if !crate::native::sticker_facts_wanted() || cache == 0 || channel == 0 || id == 0 { return None; }
    let discord = DISCORD.get()?;
    let facts = unsafe { collect(discord, cache, channel, id, crate::emoji_facts::pretend_no_nitro()) };
    let _ = std::panic::catch_unwind(|| crate::log(&match &facts {
        Ok(Some(f)) => format!(
            "sticker: Discord has it (kind {}, format {}, name {} bytes, premium {}, {})",
            if f.sticker.standard { "pack" } else { "server" }, f.sticker.format, f.sticker.name.len(), f.premium,
            if f.server.is_some() { "in a server" } else { "a DM or group" },
        ),
        Ok(None) => "sticker: Discord doesn't have it; FakeNitro leaves it alone".into(),
        Err(why) => format!("sticker: {why}; FakeNitro leaves it alone"),
    }));
    facts.ok().flatten()
}

/// A sticker just picked: Discord's own answer about sending it (sendability:
/// 0 sendable), as if Vinny's picker hooks weren't in, its format and kind, and
/// whether you may attach files in the channel (an animated one goes as a GIF file).
pub struct Picked { pub answer: u8, pub format: u8, pub standard: bool, pub attach: bool }

/// About sticker `id`, picked to send in `channel`. `None` if Discord doesn't
/// have the sticker, or Vinny doesn't know its functions.
///
/// # Safety
/// `cache` must be the client's cache, on a thread that may take its lock now.
pub unsafe fn picked(cache: u64, channel: u64, id: u64) -> Option<Picked> {
    let discord = DISCORD.get()?;
    if cache == 0 || channel == 0 || id == 0 { return None; }
    let locked = unsafe { Locked::new(discord.lock, discord.unlock, cache, &HERE) };
    let cache = locked.cache();
    if !careful(|| Ok(map_looks_right(cache + STICKERS))).unwrap_or(false) {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| crate::log("sticker: the stickers aren't where Vinny expects them; a sticker picked is sent as Discord would"));
        return None;
    }
    let record = unsafe { (discord.sticker)(cache + STICKERS, id) };
    if record == 0 { return None; }
    let kind = safe_read(record + KIND as u64, 2)?;
    let standard = match kind[0] { STANDARD => true, OF_A_SERVER => false, _ => return None };
    let answer = unsafe { crate::sticker_unlock::real_sendability(cache, channel, record as *const u8) }?;
    let attach = unsafe { where_to(discord.channel, discord.permissions, cache, channel) }.ok()?.may(ATTACH_FILES);
    Some(Picked { answer, format: researched(kind[1], standard), standard, attach })
}

/// Sticker `id`'s name and `format_type` as Discord's sticker store has them, or `None` if it
/// doesn't have the sticker (or Vinny doesn't know its functions). For FakeNitro's
/// "transform stickers" (Vencord: `StickersStore.getStickerById(id)?.name`).
///
/// # Safety
/// `cache` must be the client's cache as its lock holder sees it ([`Locked::cache`]), and
/// this thread must hold that lock now (Discord's chat preparer does): nothing is locked here.
pub unsafe fn known_while_locked(cache: u64, id: u64) -> Option<(String, u8)> {
    let discord = DISCORD.get()?;
    if cache < 0x1000 || id == 0 || !careful(|| Ok(map_looks_right(cache + STICKERS))).unwrap_or(false) { return None; }
    let record = unsafe { (discord.sticker)(cache + STICKERS, id) };
    if record == 0 { return None; }
    let sticker = careful(|| fact(&safe_read(record, RECORD).ok_or("a sticker's record isn't readable")?, id)).ok()?;
    Some((sticker.name, sticker.format))
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    match [LOCK, UNLOCK, CHANNEL, PERMISSIONS, STICKER].into_iter().chain(READ_ALIKE).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(range) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => Ok(()),
    }
}

/// Finds Discord's functions if this is the build Vinny knows. Patches nothing.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    let at = |range: Range| (m.text_base + slide + range.0) as usize;
    let discord = unsafe {
        Discord {
            lock: std::mem::transmute::<usize, Lock>(at(LOCK)),
            unlock: std::mem::transmute::<usize, Unlock>(at(UNLOCK)),
            channel: std::mem::transmute::<usize, ChannelOf>(at(CHANNEL)),
            permissions: std::mem::transmute::<usize, PermissionsIn>(at(PERMISSIONS)),
            sticker: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64) -> u64>(at(STICKER)),
        }
    };
    DISCORD.set(discord).map_err(|_| "already found".to_string())
}

/// Whether [`install`] found Discord's functions.
pub fn found() -> bool { DISCORD.get().is_some() }

#[cfg(test)]
mod tests {
    use super::*;

    /// A record as Discord lays it out, its name at `name`.
    fn record(id: u64, pack: bool, server: Option<u64>, name: &str, format: u8, available: bool) -> Vec<u8> {
        let mut r = vec![0u8; RECORD];
        let put = |r: &mut Vec<u8>, at: usize, w: u64| r[at..at + 8].copy_from_slice(&w.to_le_bytes());
        put(&mut r, PACK, pack as u64);
        if let Some(s) = server { put(&mut r, SERVER, 1); put(&mut r, SERVER + 8, s); }
        put(&mut r, NAME, name.len() as u64);
        put(&mut r, NAME + 8, name.as_ptr() as u64);
        put(&mut r, NAME + 16, name.len() as u64);
        put(&mut r, ID, id);
        r[AVAILABLE] = available as u8;
        r[KIND] = if pack { STANDARD } else { OF_A_SERVER };
        r[FORMAT] = format;
        r
    }

    #[test]
    fn a_stickers_record_reads_as_discord_has_it() {
        let name = String::from("wave hello");
        let f = fact(&record(7, false, Some(5), &name, 1, true), 7).unwrap();
        assert_eq!(f, StickerFact { id: 7, name: name.clone(), format: 1, available: true, standard: false, server: Some(5) });
        let pack = fact(&record(8, true, None, &name, 3, true), 8).unwrap();
        assert!(pack.standard && pack.server.is_none() && pack.format == 3);
        assert!(!fact(&record(7, false, Some(5), &name, 2, false), 7).unwrap().available);
    }

    #[test]
    fn stickers_somewhere_else_are_never_looked_up() {
        let target = [0u64; 0x140 / 8];
        let mut map = [0u64; MAP / 8];
        map[PACKS_CONTROL / 8] = target.as_ptr() as u64;
        assert!(!map_looks_right(map.as_ptr() as u64), "no first entry: Discord reads it even when the list is empty");
        map[LIST_FIRST / 8] = target.as_ptr() as u64;
        assert!(map_looks_right(map.as_ptr() as u64), "no servers, a readable table and list");
        map[SERVERS_LEN / 8] = 3;
        assert!(!map_looks_right(map.as_ptr() as u64), "servers with no table");
        map[SERVERS_CONTROL / 8] = target.as_ptr() as u64;
        assert!(map_looks_right(map.as_ptr() as u64));
        map[PACKS_CONTROL / 8] = 0;
        assert!(!map_looks_right(map.as_ptr() as u64), "the crash seen with the wrong address: a null table");
        assert!(!map_looks_right(0x10), "unmapped");
    }

    #[test]
    fn anything_unexpected_is_no_facts() {
        let name = String::from("x");
        assert!(fact(&record(7, false, Some(5), &name, 1, true), 8).is_err(), "another id");
        let mut r = record(7, false, Some(5), &name, 1, true);
        r[KIND] = STANDARD;
        assert!(fact(&r, 7).is_err(), "a server's sticker said to be Discord's");
        let mut r = record(7, false, Some(5), &name, 1, true);
        r[AVAILABLE] = 2;
        assert!(fact(&r, 7).is_err(), "not a yes or no");
        let mut r = record(7, false, Some(5), &name, 1, true);
        r[NAME + 16..NAME + 24].copy_from_slice(&0u64.to_le_bytes());
        assert!(fact(&r, 7).is_err(), "no name");
        let mut r = record(7, false, Some(5), &name, 1, true);
        r[SERVER + 8..SERVER + 16].copy_from_slice(&0u64.to_le_bytes());
        assert!(fact(&r, 7).is_err(), "a server with no id");
        assert!(fact(&r[..RECORD - 8], 7).is_err(), "cut short");
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen
    /// copy of stable 2.0.101989.
    #[test]
    #[ignore]
    fn these_are_the_functions_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert_eq!(check(&m), Ok(()));
        let text = m.section("__TEXT", "__text").unwrap();
        for range in [STICKER, READ_ALIKE[0], READ_ALIKE[1], READ_ALIKE[2]] {
            let mut other = file.clone();
            other[(text.offset + m.text_base + range.0 + 8 - text.addr) as usize] ^= 1;
            assert!(check(&vinny_hook::macho::MachO::parse(&other).unwrap()).is_err(), "one changed bit is refused");
        }
    }
}
