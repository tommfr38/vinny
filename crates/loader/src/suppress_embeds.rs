//! UnsuppressEmbeds: "Suppress Embeds" / "Unsuppress Embeds" in the message menu, sent by
//! Discord's own request.
//!
//! Stable 2.0.102170 (`vault/Research/Message Plugins - Embeds.md`). The X on an embed
//! ("Remove all embeds") starts a task: [`START`] `(&[channel, message], session, app)`. The task
//! ([`TASK`], `ops/messages.rs:830`) opens an archived thread again, reads the flags of its cached
//! message, sets bit 2 and awaits [`PATCH`], `{"flags": …}` to `/channels/…/messages/…`. Then it
//! applies the server's answer.
//!
//! - **Suppress** starts that task, as the X does.
//! - **Unsuppress** starts it too, and notes the message in [`CLEAR`]. A probe on [`PATCH`] sees
//!   the request before it is made, and takes bit 2 out of the flags of a noted one, once. The
//!   other flags stay as Discord read them.
//!
//! So Vinny makes no request of its own and never sees the token. The probe leaves every
//! other request alone: the task of another feature that sends flags has the same function.
//! D15: no text or id is logged.

use std::panic::catch_unwind;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use vinny::plugins::unsuppress_embeds as plugin;
use vinny_hook::inline::safe_read;

use crate::menus::{icons, Line, Place, Rich};

type Range = (u64, u64, u64);

/// `(&[channel, message], session, app)`: "Remove all embeds". Borrows everything.
const START: Range = (0x3b88eb4, 0x3b88fac, 0x3b7ed939d39f01ed);
/// The request with a message's flags, an async function's poll: `(&its state, …)`. Probed.
const PATCH: Range = (0x3b9014c, 0x3b904dc, 0x2704c9e0d6cb3acf);
/// `(window, app) -> the window's session`, and `(session) -> &Client`.
const IN_WINDOW: Range = (0x95a0d48, 0x95a0e18, 0xccb03148d529fef4);
const CLIENT_REF: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);

/// Relied on, not called.
const RELIED_ON: [Range; 6] = [
    (0x3b7f1f0, 0x3b7f6d4, 0xb4fdb51c908e701f), // TASK: the ids' places, bit 2, what it hands `PATCH`
    (0x3bd3914, 0x3bd393c, 0xdead8ed0bdef4e13), // the X's click: passes the session and the app on
    (0x3a54710, 0x3a54834, 0xd7ffcfdc58c76676), // the spawn: takes the whole state over
    (0x912faac, 0x912fc38, 0xedfa9ca2f5ea1c99), // lets the task run on, and logs a failure
    (0x9567020, 0x956704c, 0x5f19d91b9c525786), // what a session runs its tasks on
    (0x3c8eb80, 0x3c8ec38, 0x38b2234c9d9b53e0), // the other flag's start: the same steps, from a click's session and app
];
#[cfg(test)]
const TASK: u64 = RELIED_ON[0].0;

/// In `PATCH`'s state: the client's part for requests, the channel, the message, the flags; and
/// how far it is (0: not started, so the flags haven't been used).
const FLAGS: usize = 3;
const STEP: u64 = 0x368;
/// That part of the client.
const CLIENT_HTTP: u64 = 0x7d0;

/// `EyeSlash`: Discord has no crossed-out picture as Vencord's `ImageInvisible`.
const HIDE: u16 = 0x122;

type Start = unsafe extern "C-unwind" fn(*const [u64; 2], u64, u64);
type InWindow = unsafe extern "C-unwind" fn(u64, u64) -> u64;
type ClientRef = unsafe extern "C-unwind" fn(u64) -> u64;
struct Discord { start: Start, in_window: InWindow, client_ref: ClientRef }
static DISCORD: OnceLock<Discord> = OnceLock::new();

static ON: AtomicBool = AtomicBool::new(false);
pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }

/// `[client's part, channel, message]` whose next flags request clears bit 2, and since when. One
/// that never came (Discord had dropped the message) must not turn a later "Remove all embeds" around.
static CLEAR: Mutex<Vec<([u64; 3], Instant)>> = Mutex::new(Vec::new());
const FORGET: Duration = Duration::from_secs(60);

fn noted() -> std::sync::MutexGuard<'static, Vec<([u64; 3], Instant)>> {
    let mut all = CLEAR.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(_, at)| at.elapsed() < FORGET);
    all
}
/// Notes `request` if `clear`; otherwise it isn't noted any more.
fn note(request: [u64; 3], clear: bool) {
    let mut all = noted();
    all.retain(|(r, _)| *r != request);
    if clear { all.push((request, Instant::now())); }
}
/// Whether `request` was noted; only once.
fn take(request: [u64; 3]) -> bool {
    let mut all = noted();
    let at = all.iter().position(|(r, _)| *r == request);
    at.map(|i| all.swap_remove(i)).is_some()
}

/// A poll of `PATCH` is about to run.
extern "C" fn sending(_: u64, regs: *const [u64; 9]) {
    let _ = catch_unwind(|| unsafe {
        let state = (*regs)[0];
        if ((state + STEP) as *const u8).read() != 0 { return; }
        let words = state as *mut u64;
        if !take([words.read(), words.add(1).read(), words.add(2).read()]) { return; }
        let flags = words.add(FLAGS);
        flags.write(flags.read() & !plugin::SUPPRESS_EMBEDS);
        crate::log("embeds: Discord's own request goes out with the suppress flag cleared");
    });
}

/// What a message's menu needs, read before its builder runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found { channel: u64, message: u64, me: u64, suppressed: bool }

/// For the menu whose props are at `props`. Takes the cache's lock: only where nobody has it.
pub fn found(props: u64) -> Option<Found> {
    if !ON.load(Ordering::Relaxed) || DISCORD.get().is_none() { return None; }
    let (channel, message) = crate::menus::message_ids(props)?;
    let account = crate::gateway::screen_account()?;
    crate::forget::with_client(account, channel, |client| {
        let client = client as u64;
        let (_, json) = crate::cached_messages::message(client, channel, false, message)?;
        let (me, may_embed) = crate::message_actions::may_embed(client, channel, message)?;
        let suppressed = plugin::offer(&json, me, may_embed)?;
        (me == account).then_some(Found { channel, message, me, suppressed })
    }).flatten()
}

/// The menu's line, where Vencord has it.
pub fn line(f: Found) -> (Place, Vec<Line>) {
    let label = plugin::label(f.suppressed).to_string();
    let act = Rc::new(move |window, app| if let Err(why) = unsafe { click(f, window, app) } { crate::log(&format!("embeds: {why}; nothing is sent")); });
    let rich = |icon| Rich { id: "unsuppress-embeds", label, icon: Some(icon), act };
    (Place::OneBefore("delete"), vec![if f.suppressed { Line::Rich(rich(icons::IMAGE)) } else { Line::Red(rich(HIDE)) }])
}

/// # Safety
/// From a menu item's click, on Discord's UI thread, with gpui's window and app.
unsafe fn click(f: Found, window: u64, app: u64) -> Result<(), &'static str> {
    let d = DISCORD.get().ok_or("Discord's request isn't known")?;
    if !ON.load(Ordering::Relaxed) { return Err("the plugin was switched off"); }
    // SAFETY: Discord's functions, by `install`'s hashes, called as its own clicks call them.
    unsafe {
        let session = (d.in_window)(window, app);
        if session == 0 { return Err("the window has no account"); }
        let client = (d.client_ref)(session);
        if crate::gateway::me_of(client) != Some(f.me) { return Err("the window shows another account now"); }
        let inner = safe_read(client, 8).and_then(|b| crate::emoji_facts::word(&b, 0)).filter(|c| *c != 0).ok_or("the account can't be read")?;
        note([inner + CLIENT_HTTP, f.channel, f.message], f.suppressed);
        (d.start)(&[f.channel, f.message], session, app);
    }
    Ok(())
}

fn guards() -> impl Iterator<Item = Range> { [START, PATCH, IN_WINDOW, CLIENT_REF].into_iter().chain(RELIED_ON) }

/// Hooks [`PATCH`] if this is the build Vinny knows. Without it the plugin adds nothing.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if let Some(r) = guards().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    vinny_hook::points::hookable(m, m.text_base + PATCH.0)?;
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    // SAFETY: each is the function its type says, by the hashes above.
    unsafe {
        std::mem::forget(vinny_hook::inline::probe(at(PATCH), 0, sending)?);
        let _ = DISCORD.set(Discord {
            start: std::mem::transmute::<usize, Start>(at(START)),
            in_window: std::mem::transmute::<usize, InWindow>(at(IN_WINDOW)),
            client_ref: std::mem::transmute::<usize, ClientRef>(at(CLIENT_REF)),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poll(state: &mut [u64; 0x70]) {
        let mut regs = [0u64; 9];
        regs[0] = state.as_mut_ptr() as u64;
        sending(0, &regs);
    }
    fn state(request: [u64; 3], flags: u64, step: u64) -> [u64; 0x70] {
        let mut s = [0; 0x70];
        s[..3].copy_from_slice(&request);
        (s[FLAGS], s[STEP as usize / 8]) = (flags, step);
        s
    }

    #[test]
    fn only_a_noted_request_is_turned_around_and_once() {
        let request = [0x7000, 31, 32];
        note(request, true);
        for (other, step) in [([0x7001, 31, 32], 0), ([0x7000, 30, 32], 0), ([0x7000, 31, 33], 0), (request, 3)] {
            let mut s = state(other, 0x44, step);
            poll(&mut s);
            assert_eq!(s[FLAGS], 0x44, "another client, channel or message, or already on its way");
        }
        let mut s = state(request, 1 << 40 | 0x44, 0);
        poll(&mut s);
        assert_eq!(s[FLAGS], 1 << 40 | 0x40, "the other flags stay");
        assert_eq!((s[..3].to_vec(), s[STEP as usize / 8]), (request.to_vec(), 0));
        s[FLAGS] = 0x44;
        poll(&mut s);
        assert_eq!(s[FLAGS], 0x44, "Discord's own \"Remove all embeds\" afterwards");
        note(request, true);
        note(request, false);
        assert!(!take(request), "suppressing takes the note back");
    }

    #[test]
    fn an_old_note_is_forgotten() {
        let Some(old) = Instant::now().checked_sub(FORGET) else { return };
        CLEAR.lock().unwrap().push(([0x7100, 1, 2], old));
        assert!(!take([0x7100, 1, 2]));
    }

    #[test]
    fn the_line_is_vencords() {
        let f = Found { channel: 1, message: 2, me: 3, suppressed: true };
        let (place, lines) = line(f);
        assert_eq!(place, Place::OneBefore("delete"));
        assert!(matches!(&lines[..], [Line::Rich(r)] if r.label == "Unsuppress Embeds" && r.id == "unsuppress-embeds"));
        assert!(matches!(&line(Found { suppressed: false, ..f }).1[..], [Line::Red(r)] if r.label == "Suppress Embeds"));
        assert!(unsafe { click(f, 0, 0) }.is_err(), "without Discord's functions nothing is sent");
        assert_eq!(found(0), None, "off: nothing is read");
    }

    /// Needs the frozen copy of stable 2.0.102170 (`--ignored`).
    #[test]
    #[ignore = "needs the frozen Discord"]
    fn this_is_the_discord_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in guards() { assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0); }
        vinny_hook::points::hookable(&m, m.text_base + PATCH.0).unwrap();

        let text = m.section("__TEXT", "__text").unwrap();
        let place = |o: u64| (text.offset + o + m.text_base - text.addr) as usize;
        let at = |o: u64| u32::from_le_bytes(file[place(o)..place(o) + 4].try_into().unwrap());
        let bl = |o: u64| { let w = at(o); assert_eq!(w >> 26, 0b100101, "+{o:#x}"); (o as i64 + ((w << 6) as i32 >> 4) as i64) as u64 };
        assert_eq!(at(0x3b7f3a8), 0xb27e_011b, "orr x27, x8, #4 (TASK sets bit 2 of the cached flags)");
        assert_eq!(at(0x3b7f3c4), 0x911f_4108, "add x8, x8, #0x7d0 (the client's part for requests)");
        assert_eq!(at(0x3b7f3cc), 0xa905_2668, "stp x8, x9, [x19, #0x50] (that part, the channel)");
        assert_eq!(at(0x3b7f3d0), 0xa906_6e6a, "stp x10, x27, [x19, #0x60] (the message, the flags)");
        assert_eq!(at(0x3b90174), 0x394d_a008, "ldrb w8, [x0, #0x368] (PATCH's step)");
        assert_eq!((bl(0x3b7f3e4), bl(0x3bd392c)), (PATCH.0, START.0));
        // The task's table names its poll; the pointer's low bits are the place in the file.
        let slot = place(0x19f7d968);
        assert_eq!(u64::from_le_bytes(file[slot..slot + 8].try_into().unwrap()) & 0xffff_ffff, TASK);
        assert_eq!(&file[place(0x16398f38)..place(0x16398f38) + 23], b"\n/channels/\xc0\n/messages/", "the address");
    }
}
