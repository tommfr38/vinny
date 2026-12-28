//! BiggerStreamPreview: "View Stream Preview" for a person who is streaming, in their menu and in
//! their stream's own. `vault/Research/Call Plugins - Sound and Preview.md`.
//!
//! Who streams is in the cache, with the voice states. The picture is what Discord shows itself
//! when a stream is hovered: one function gives its address by the stream's key, and has it
//! fetched if there is none yet or it is old [V]. It is asked again until the address is there;
//! Discord counts its own tries and never has two under way for one stream [V].
//!
//! D15: ids, keys and addresses are never logged.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use vinny::core::{MenuKind, MenuSubject};
use vinny_hook::inline::safe_read;

use crate::cached_messages::cache_of;
use crate::emoji_facts::{Location, Lock, Locked, Unlock, LOCK, SERVERS, SERVER_SIZE, UNLOCK};
use crate::hidden_channels::CAN_VIEW;
use crate::member_count::entries;
use crate::menus::{icons, Line, Place, Rich};
use crate::message_row::f;

type Range = (u64, u64, u64);

/// `(&client, key, length) -> Preview`: the address Discord has, which it fetches if it should.
const PREVIEW: Range = (0xbcabbec, 0xbcabfec, 0x401e7e7539010d6e);
/// `(cache, channel, person) -> bool`: whether they stream there.
const STREAMS: Range = (0xe1648b4, 0xe1648dc, 0x1522ad4b49c3c3d7);
/// The items of a stream's menu: `(key, length, owner, has server, server, app)`, through x8. Hooked.
const STREAM_MENU: Range = (0x3f284a0, 0x3f292ec, 0xec028a59e5fc1e15);
/// Relied on: a stream's key; a person's voice state in a channel, which says where those are kept;
/// what a preview is asked for with: whether you may see it, whether to fetch, and the tries so far;
/// what sends it; and what makes an item of the stream's menu and what each goes through after.
const RELIED: [Range; 8] = [
    (0xe808910, 0xe8089a4, 0x28a1af9401c9477f),
    (0xe163aa0, 0xe163ec4, 0xf0a304403de2e072),
    (0xb832480, 0xb832674, 0x1c927d58ba316473),
    (0xe126dbc, 0xe127058, 0x4effa3bce18e791b),
    (0xe1270ec, 0xe1274cc, 0xc2d598cb0431e9a1),
    (0xb7a2f64, 0xb7a310c, 0x4b05779ebfd01cf6),
    (0x414cf68, 0x414cffc, 0xa0089f761a67e124),
    (0x4312094, 0x4312138, 0x215b60beb34b52d3),
];

/// Voice states: in a server's entry, back from its end; and those of calls, in a table by channel.
const SERVER_VOICE: u64 = 0xb0;
const CALLS: u64 = SERVERS + 0x348;
const CALL_SIZE: u64 = 0x30;
const CALL_VOICE: u64 = 0x28;
/// One of them: the person, and whether they are in a channel, and which.
const VOICE_SIZE: u64 = 0x70;
const VOICE_IN: u64 = 0x18;
const VOICE_CHANNEL: u64 = 0x20;
const VOICE_FLAGS: u64 = 0x68;

/// Vencord's size for the picture, its words and its id.
const SIZE: (u32, u32) = (1280, 720);
const LABEL: &str = "View Stream Preview";
pub(crate) const ID: &str = "view-stream-preview";
/// How often and how many times it is looked whether the picture came: ten seconds.
const LOOK_APART: Duration = Duration::from_millis(200);
const LOOKS: u32 = 50;
const LONGEST_KEY: u64 = 100;

static ON: AtomicBool = AtomicBool::new(false);
/// Whether [`install`] found everything it knows.
static KNOWN: AtomicBool = AtomicBool::new(false);
/// The latest click: an older one that still waits gives up.
static CLICK: AtomicU64 = AtomicU64::new(0);
static HERE: Location = Location::of(b"vinny/stream_preview.rs\0");

pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); if !on { CLICK.fetch_add(1, Ordering::Relaxed); } }
fn on() -> bool { ON.load(Ordering::Relaxed) && KNOWN.load(Ordering::Relaxed) }

/// `cap` is `u64::MAX` without an address.
#[repr(C)]
struct Preview { cap: u64, ptr: u64, len: u64, _state: u64 }

/// Discord's name for a stream.
fn key(server: Option<u64>, channel: u64, owner: u64) -> String {
    match server { Some(s) => format!("guild:{s}:{channel}:{owner}"), None => format!("call:{channel}:{owner}") }
}

unsafe fn at(at: u64) -> u64 { unsafe { (at as *const u64).read_unaligned() } }

/// The channel `person` is in, by a table of voice states.
unsafe fn channel_in(table: u64, person: u64) -> Option<u64> { unsafe {
    let state = entries(table, VOICE_SIZE).map(|end| end - VOICE_SIZE).find(|s| at(*s) == person)?;
    (at(state + VOICE_IN) & 1 == 1).then(|| at(state + VOICE_CHANNEL))
} }

/// Somebody in voice: where, and whether they are muted or deafened, by a server or by themselves.
pub(crate) struct InVoice { pub user: u64, pub server: Option<u64>, pub channel: u64, pub mute: bool, pub deaf: bool }

/// Everybody in voice, in the servers and then in calls, from the locked cache.
pub(crate) unsafe fn all_voices(cache: u64) -> Vec<InVoice> { unsafe {
    let within = |server: Option<u64>, table: u64| entries(table, VOICE_SIZE).filter_map(move |end| {
        let state = end - VOICE_SIZE;
        let flag = |off: u64| *((state + VOICE_FLAGS + off) as *const u8) == 1;
        // Server deaf, server mute, own deaf, own mute.
        (at(state + VOICE_IN) & 1 == 1).then(|| InVoice { user: at(state), server, channel: at(state + VOICE_CHANNEL), mute: flag(1) || flag(3), deaf: flag(0) || flag(2) })
    });
    let servers = entries(cache + SERVERS, SERVER_SIZE).flat_map(|end| within(Some(at(end - SERVER_SIZE)), end - SERVER_VOICE));
    let calls = entries(cache + CALLS, CALL_SIZE).flat_map(|end| within(None, end - CALL_VOICE));
    servers.chain(calls).collect()
} }

/// Every channel `person` is in, with its server; without one, a call.
pub(crate) unsafe fn places(cache: u64, person: u64) -> Vec<(Option<u64>, u64)> { unsafe {
    let servers = entries(cache + SERVERS, SERVER_SIZE).filter_map(|end| Some((Some(at(end - SERVER_SIZE)), channel_in(end - SERVER_VOICE, person)?)));
    let calls = entries(cache + CALLS, CALL_SIZE).filter_map(|end| Some((None, channel_in(end - CALL_VOICE, person)?)));
    servers.chain(calls).collect()
} }

/// The key of the stream of `person` that you can see, by the cache of the account on screen.
fn stream_of(person: u64) -> Option<String> {
    let account = crate::gateway::screen_account()?;
    crate::forget::with_client(account, 0, |client| unsafe {
        // Without that account's client it gives another one.
        if crate::gateway::account_of(crate::gateway::client_key(client as u64)) != Some(account) { return None; }
        let locked = Locked::new(f::<Lock>(LOCK), f::<Unlock>(UNLOCK), cache_of(client as u64)?, &HERE);
        let cache = locked.cache();
        places(cache, person).into_iter().find(|(server, channel)| {
            f::<unsafe extern "C-unwind" fn(u64, u64, u64) -> u64>(STREAMS)(cache, *channel, person) & 1 == 1
                && (server.is_none() || f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(CAN_VIEW)(cache, *channel) & 1 == 1)
        }).map(|(server, channel)| key(server, channel, person))
    })?
}

/// Vencord's line for the stream `key`, after a separator.
fn line(key: String, kind: fn(Rich) -> Line) -> [Line; 2] {
    let act = Rc::new(move |window, app| if on() { show(window, app, key.clone()) });
    [Line::Separator, kind(Rich { id: ID, label: LABEL.into(), icon: Some(icons::SCREEN), act })]
}

/// For a person's menu. On Discord's UI thread, which doesn't hold the cache's lock then
/// (`view_icons.rs`).
pub(crate) fn lines(s: &MenuSubject) -> Option<(Place, Vec<Line>)> {
    if s.kind != MenuKind::User || !on() { return None; }
    Some((Place::End, line(stream_of(s.user_id?)?, Line::Rich).into()))
}

/// The address of the picture, if Discord has it; it is fetched if not.
unsafe fn address(account: u64, key: &str) -> Option<String> {
    crate::forget::with_client(account, 0, |client| unsafe {
        if crate::gateway::account_of(crate::gateway::client_key(client as u64)) != Some(account) { return None; }
        let p = f::<unsafe extern "C-unwind" fn(*const u64, *const u8, usize) -> Preview>(PREVIEW)(client, key.as_ptr(), key.len());
        if p.cap == u64::MAX { return None; }
        let text = String::from_utf8_lossy(std::slice::from_raw_parts(p.ptr as *const u8, p.len as usize)).into_owned();
        if p.cap != 0 { crate::gateway::free_block(p.ptr); }
        Some(text).filter(|t| t.starts_with("https://") || t.starts_with("data:image/"))
    })?
}

/// Opens the picture of the stream `key` in Discord's viewer as soon as it is there. If none
/// comes nothing happens, as with Vencord.
fn show(window: u64, app: u64, key: String) {
    let Some(account) = crate::gateway::screen_account() else { return };
    let click = CLICK.fetch_add(1, Ordering::Relaxed) + 1;
    look(window, app, account, key, click, LOOKS);
}

/// On the main queue: nothing of Discord's is on this thread's stack there.
fn look(window: u64, app: u64, account: u64, key: String, click: u64, left: u32) {
    let work = move || {
        let _ = std::panic::catch_unwind(move || {
            if CLICK.load(Ordering::Relaxed) != click || !on() || crate::gateway::screen_account() != Some(account) { return; }
            if crate::window_refresh::is_idle(app, window) && let Some(url) = unsafe { address(account, &key) } {
                if !unsafe { crate::image_viewer::open(window, app, &url, &url, SIZE.0, Some(SIZE.1)) } { crate::log("stream preview: Discord's media viewer didn't open"); }
                return;
            }
            if left == 0 { return crate::log("stream preview: no picture came"); }
            look(window, app, account, key, click, left - 1);
        });
    };
    // The first look is at once, but for the click that has to end.
    let wait = if left == LOOKS { Duration::ZERO } else { LOOK_APART };
    if let Ok(when) = dispatch2::DispatchTime::try_from(wait) { let _ = dispatch2::DispatchQueue::main().after(when, work); }
}

thread_local! {
    /// The stream menu being made: where its items go, and the stream.
    static MENU: std::cell::Cell<Option<(u64, String)>> = const { std::cell::Cell::new(None) };
}

extern "C" fn before(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let r = unsafe { &*regs };
        let stream = on().then(|| String::from_utf8(safe_read(r[0], r[1].min(LONGEST_KEY) as usize)?).ok()).flatten();
        MENU.set(stream.map(|key| (r[8], key)));
    });
}

extern "C" fn after(_: u64, _: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        // An empty menu, of a stream that ended, stays so.
        if let Some((out, key)) = MENU.take() { unsafe { crate::menus::add(out, Place::End, &line(key, Line::Viewless)); } }
    });
}

pub(crate) fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    match [PREVIEW, STREAMS, STREAM_MENU, CAN_VIEW, LOCK, UNLOCK].into_iter().chain(RELIED).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(range) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => vinny_hook::points::hookable(m, m.text_base + STREAM_MENU.0).map(|_| ()),
    }
}

/// After `image_viewer.rs`'s.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    crate::message_row::prepare(m, slide, &[])?;
    if !crate::image_viewer::ready() { return Err("Discord's media viewer can't be opened".into()); }
    std::mem::forget(unsafe { vinny_hook::inline::around((m.text_base + slide + STREAM_MENU.0) as usize, 0, before, after)? });
    KNOWN.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table as Discord lays it out: entries before the control bytes, the first nearest.
    struct Table { _memory: Vec<u64>, head: [u64; 5] }
    fn table(entries: &[Vec<u64>], size: u64) -> Table {
        let (slots, words) = (entries.len().next_power_of_two().max(4), size as usize / 8);
        let mut memory = vec![0u64; slots * words + slots.div_ceil(8) + 1];
        for (i, e) in entries.iter().enumerate() { memory[(slots - 1 - i) * words..][..e.len()].copy_from_slice(e); }
        let control = unsafe { memory.as_mut_ptr().add(slots * words) } as u64;
        for i in 0..slots { unsafe { ((control + i as u64) as *mut u8).write(if i < entries.len() { 0x11 } else { 0xff }) } }
        Table { head: [control, slots as u64 - 1, 0, entries.len() as u64, 0], _memory: memory }
    }
    fn voice(person: u64, channel: Option<u64>) -> Vec<u64> {
        let mut v = vec![0; VOICE_SIZE as usize / 8];
        (v[0], v[VOICE_IN as usize / 8], v[VOICE_CHANNEL as usize / 8]) = (person, channel.is_some() as u64, channel.unwrap_or(0));
        v
    }

    #[test]
    fn a_person_is_found_in_servers_and_calls() {
        let (first, second, call) = (table(&[voice(1, Some(11)), voice(2, None)], VOICE_SIZE), table(&[voice(2, Some(21)), voice(3, Some(21))], VOICE_SIZE), table(&[voice(3, Some(31))], VOICE_SIZE));
        let server = |id: u64, t: &Table| {
            let mut e = vec![0; SERVER_SIZE as usize / 8];
            e[0] = id;
            e[(SERVER_SIZE - SERVER_VOICE) as usize / 8..][..5].copy_from_slice(&t.head);
            e
        };
        let servers = table(&[server(100, &first), server(200, &second)], SERVER_SIZE);
        let calls = table(&[[vec![31], call.head.to_vec()].concat()], CALL_SIZE);
        let mut cache = vec![0u64; CALLS as usize / 8 + 5];
        cache[SERVERS as usize / 8..][..5].copy_from_slice(&servers.head);
        cache[CALLS as usize / 8..][..5].copy_from_slice(&calls.head);
        let found = |p| unsafe { places(cache.as_ptr() as u64, p) };
        assert_eq!(found(1), [(Some(100), 11)]);
        assert_eq!(found(2), [(Some(200), 21)], "in no channel of the first");
        assert_eq!(found(3), [(Some(200), 21), (None, 31)]);
        assert_eq!(found(4), []);
    }

    #[test]
    fn the_line_is_vencords_and_only_a_persons() {
        assert_eq!((key(Some(1), 2, 5), key(None, 3, 5)), ("guild:1:2:5".into(), "call:3:5".into()));
        let [Line::Separator, Line::Rich(r)] = line("call:3:5".into(), Line::Rich) else { panic!("a separator, then the item") };
        assert_eq!((r.id, r.label.as_str(), r.icon), ("view-stream-preview", "View Stream Preview", Some(icons::SCREEN)));
        assert!(lines(&MenuSubject { kind: MenuKind::User, user_id: Some(5), ..Default::default() }).is_none(), "off");
    }

    /// `cargo test -p vinny-loader -- --ignored stream_preview`: the guards, and what the code there shows.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        check(&m).unwrap();
        let word = |at: u64| u32::from_le_bytes(data[at as usize..at as usize + 4].try_into().unwrap());
        let ldur = |t: u32, n: u32, back: u64| 0xf840_0000 | (0x200 - back as u32) << 12 | n << 5 | t;
        // Voice states in a channel: the servers' table, then the calls' (x22 is both's place).
        assert_eq!([0xe163ac8u64, 0xe163acc].map(word), [0x5280_0008 | (SERVERS as u32) << 5, 0x8b08_0016]);
        assert_eq!(word(0xe163c88), 0xf940_02d6 | ((CALLS - SERVERS) as u32 / 8) << 10);
        assert_eq!([0xe163be4u64, 0xe163c94, 0xe163d40].map(word), [0x5280_0018 | (SERVER_SIZE as u32) << 5, 0x5280_0017 | (CALL_SIZE as u32) << 5, 0x5280_0017 | (VOICE_SIZE as u32) << 5]);
        assert_eq!([0xe163d18u64, 0xe163dc4].map(word), [ldur(8, 26, CALL_VOICE - 0x18), ldur(8, 27, SERVER_VOICE - 0x18)], "how many are in each");
        assert_eq!([0xe163e80u64, 0xe163e8c].map(word), [ldur(8, 26, VOICE_SIZE - VOICE_IN), ldur(9, 26, VOICE_SIZE - VOICE_CHANNEL)]);
        // The answer: the text, then `strb w0, [x19, #0x18]`; none is `mov x8, #-1`, `str x8, [x19]`.
        assert_eq!([0xbcabec8u64, 0xbcabe08, 0xbcabe0c].map(word), [0x3900_6260, 0x9280_0008, 0xf900_0268]);
        // An item of the stream's menu has the handler that asks for no view: `mov w9, #1`.
        assert_eq!([0x414cfb0u64, 0x414cfbc].map(word), [0x5280_0029, 0xa900_2668]);
        // The icon in Discord's list: its number, then its file's name (pointer, length).
        const SCREEN_ARROW: u64 = 0x1a449208;
        let long = |at: u64| u64::from_le_bytes(data[at as usize..at as usize + 8].try_into().unwrap());
        let name = (long(SCREEN_ARROW + 8) & 0xffff_ffff) as usize;
        assert_eq!((long(SCREEN_ARROW), &data[name..name + long(SCREEN_ARROW + 0x10) as usize]), (icons::SCREEN as u64, &b"icons/ScreenArrow.svg"[..]));
    }
}
