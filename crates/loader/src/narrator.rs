//! VcNarrator: follows the voice states and speaks. What is said is made in
//! `vinny::plugins::vc_narrator`.
//!
//! Research: `vault/Research/VcNarrator.md`.
//!
//! [`before`] runs right before Discord looks at a gateway event, on its connection task, as
//! `server_names.rs`: the cache still has where someone was, and may be read there without a lock.
//! Your own voice state counts only for this Discord's session, known by a hash of its id from
//! READY. Where you are is followed while the plugin is off too, so that it can be switched on in
//! a call. macOS speaks (`AVSpeechSynthesizer`); nothing is sent anywhere. No name or text is
//! logged (D15).

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{class, msg_send};
use objc2_foundation::NSString;
use serde_json::Value;
use vinny::plugins::vc_narrator::{moved, settings, Names, Said, Settings};
use vinny_hook::inline::safe_read;

use crate::emoji_facts::{shared_text, word, ChannelOf, Location, Lock, Locked, Unlock, CACHE_LOCK, CHANNEL, CHANNELS, LOCK, LOCKED, UNLOCK};
use crate::message_row::{f, Range};
use crate::name_facts::{name, DISPLAY_NAME, MEMBER, SERVER_NICK, USERNAME, USERS};
use crate::who_reacted::USER;

const GUARDS: [Range; 5] = [CHANNEL, MEMBER, USER, LOCK, UNLOCK];
/// In a channel's record: its name, and its type.
const NAME: usize = 0x60;
const KIND: usize = 0xbc;
const STAGE: u16 = 13;
const LONGEST: u64 = 1 << 10;

static HERE: Location = Location::of(b"vinny/narrator.rs\0");
static READY: AtomicBool = AtomicBool::new(false);
static SET: Mutex<Option<Settings>> = Mutex::new(None);
/// What is known of a client's own call, by its key.
#[derive(Clone, Copy, Default)]
struct Own { session: u64, channel: Option<u64>, mute: bool, deaf: bool }
static OWN: LazyLock<Mutex<HashMap<u64, Own>>> = LazyLock::new(Default::default);
/// Session ids are kept as hashes only.
static HASH: LazyLock<RandomState> = LazyLock::new(RandomState::new);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

/// The plugin was switched on with these options, or off. Any thread.
pub fn set(settings: Option<Settings>) { *lock(&SET) = settings; }

fn id(v: &Value) -> Option<u64> { v.as_str()?.parse().ok().filter(|id| *id != 0) }

/// Discord is about to look at the event `name` for the client in the slot at `client`. Never panics.
pub fn before(client: u64, name: &str, json: impl FnOnce() -> Option<String>) {
    if !matches!(name, "READY" | "VOICE_STATE_UPDATE") { return; }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let key = crate::gateway::client_key(client);
        let json = json()?;
        if name == "READY" {
            // Only this one field is read; the rest is passed over.
            let session = HASH.hash_one(crate::ready::session_id(&json)?);
            lock(&OWN).insert(key, Own { session, ..Own::default() });
            return None;
        }
        let event: Value = serde_json::from_str(&json).ok()?;
        let d = if event.get("op").is_some() && event.get("d").is_some() { &event["d"] } else { &event };
        voice(client, key, d)
    }));
}

/// What to say about your own voice state, and the channel it is about; `own` is brought up to date.
fn own_change(own: &mut Own, channel: Option<u64>, mute: bool, deaf: bool) -> Option<(Said, u64)> {
    let was = std::mem::replace(own, Own { channel, mute, deaf, ..*own });
    moved(was.channel, channel).or_else(|| {
        // Deafening mutes too, and only the one is said.
        let said = match (deaf != was.deaf, mute != was.mute) {
            (true, _) => if deaf { Said::Deafen } else { Said::Undeafen },
            (_, true) => if mute { Said::Mute } else { Said::Unmute },
            _ => return None,
        };
        Some((said, channel?))
    })
}

fn voice(client: u64, key: u64, d: &Value) -> Option<()> {
    let (user, server, channel) = (id(&d["user_id"])?, id(&d["guild_id"]), id(&d["channel_id"]));
    let me = crate::gateway::me_of(client)?;
    let flag = |k: &str| d[k].as_bool().unwrap_or(false);
    let change = {
        let mut all = lock(&OWN);
        let own = all.get_mut(&key)?;
        if user == me {
            if HASH.hash_one(d["session_id"].as_str()?) != own.session { return None; }
            let was = own.channel;
            let change = own_change(own, channel, flag("mute") || flag("self_mute"), flag("deaf") || flag("self_deaf"));
            change.map(|(said, about)| (said, about, channel.or(was)))
        } else {
            // What it is follows below, from where they were.
            Some((Said::Join, 0, Some(own.channel?)))
        }
    };
    let (mut said, mut about, here) = change?;
    let now = lock(&SET).clone()?;
    if !READY.load(Ordering::Relaxed) { return None; }
    let cache = crate::cached_messages::cache_of(client)? + CACHE_LOCK + LOCKED;
    // SAFETY: Discord's functions, checked by `install`; this thread keeps others from writing (above).
    unsafe {
        if user != me {
            let old = crate::stream_preview::places(cache, user).into_iter().find(|p| p.0 == server).map(|p| p.1);
            // Only those who come to your channel or leave it.
            if old != here && channel != here { return None; }
            (said, about) = moved(old, channel)?;
        }
        if channel_facts(cache, here?).1 == STAGE { return None; }
        let names = Names { channel: channel_facts(cache, about).0, ..if user == me && !now.own_name { Names::default() } else { names(cache, server, user, d) } };
        let kind = if user == me { "your own" } else { "someone's" };
        crate::log(&format!("VcNarrator: said {kind} {said:?}"));
        speak(&now, said, names);
    }
    Some(())
}

/// A channel's name and type.
unsafe fn channel_facts(cache: u64, channel: u64) -> (String, u16) { unsafe {
    let at = f::<ChannelOf>(CHANNEL)(cache + CHANNELS, &channel);
    let Some(r) = (at != 0).then(|| safe_read(at, KIND + 2)).flatten() else { return Default::default() };
    let name = word(&r, NAME).zip(word(&r, NAME + 8)).and_then(|(at, len)| shared_text(at, len, LONGEST));
    (name.unwrap_or_default(), u16::from_le_bytes([r[KIND], r[KIND + 1]]))
} }

/// What `user` is called: by the cache, else by the member in the event.
unsafe fn names(cache: u64, server: Option<u64>, user: u64, d: &Value) -> Names { unsafe {
    let known = f::<unsafe extern "C-unwind" fn(u64, *const u64) -> u64>(USER)(cache + USERS, &user);
    let member = server.map_or(0, |s| f::<unsafe extern "C-unwind" fn(u64, u64, u64) -> u64>(MEMBER)(cache, s, user));
    let of = |at: u64, off: u64, v: &Value| (at != 0).then(|| name(at + off)).flatten().or_else(|| v.as_str().filter(|t| !t.is_empty()).map(str::to_owned));
    let (event, told) = (&d["member"], &d["member"]["user"]);
    let name = of(known, USERNAME, &told["username"]).unwrap_or_default();
    let display = of(known, DISPLAY_NAME, &told["global_name"]).unwrap_or_else(|| name.clone());
    let nick = of(member, SERVER_NICK, &event["nick"]).unwrap_or_else(|| display.clone());
    Names { user: name, display, nick, channel: String::new() }
} }

/// A "Play Example" button: the settings as they are now, also with the plugin off, and your name.
pub fn play(button: &str) {
    let Some(said) = Said::of_button(button) else { return };
    let text = |key: &str| Value::String(crate::native::text_setting("VcNarrator", key));
    let mut options: serde_json::Map<String, Value> = ["voice", "volume", "rate", "joinMessage", "leaveMessage", "moveMessage", "muteMessage", "unmuteMessage", "deafenMessage", "undeafenMessage"]
        .iter().map(|k| (k.to_string(), text(k))).collect();
    options.insert("latinOnly".into(), crate::native::named_setting("VcNarrator", "latinOnly").unwrap_or(false).into());
    let Some(now) = settings(&format!("vc-narrator:{}", Value::Object(options))) else { return };
    let (username, display) = own_names().unwrap_or_default();
    let names = Names { nick: username.clone(), user: username, display, channel: "general".into() };
    crate::log(&format!("VcNarrator: plays the example {said:?}"));
    speak(&now, said, names);
}

/// The username and display name of the account on screen.
fn own_names() -> Option<(String, String)> {
    if !READY.load(Ordering::Relaxed) { return None; }
    let me = crate::gateway::screen_account()?;
    crate::forget::with_client(me, 0, |client| {
        let cache = crate::cached_messages::cache_of(client as u64)?;
        // SAFETY: Discord's functions, checked by `install` and `emoji_facts.rs`; `client` is alive while this runs.
        unsafe {
            let locked = Locked::new(f::<Lock>(LOCK), f::<Unlock>(UNLOCK), cache, &HERE);
            let own = names(locked.cache(), None, me, &Value::Null);
            Some((own.user, own.display))
        }
    })?
}

/// The text in NFKC form, as Vencord has it before it takes characters out.
fn nfkc(text: &str) -> String {
    // SAFETY: a method of every NSString, which gives a new one.
    let made: Retained<NSString> = unsafe { msg_send![&*NSString::from_str(text), precomposedStringWithCompatibilityMapping] };
    made.to_string()
}

#[link(name = "AVFAudio", kind = "framework")]
unsafe extern "C" { static AVSpeechUtteranceDefaultSpeechRate: f32; }

thread_local! {
    /// The main thread's speaker. It says one text after the other, like the browser's.
    static SPEAKER: Option<Retained<NSObject>> = unsafe { msg_send![class!(AVSpeechSynthesizer), new] };
}

fn speak(now: &Settings, said: Said, names: Names) {
    let names = Names { user: nfkc(&names.user), display: nfkc(&names.display), nick: nfkc(&names.nick), channel: nfkc(&names.channel) };
    let text = now.text(said, &names);
    if text.trim().is_empty() { return; }
    let (voice, volume, rate) = (now.voice.clone(), now.volume, now.rate);
    dispatch2::DispatchQueue::main().exec_async(move || { let _ = catch_unwind(AssertUnwindSafe(|| unsafe { say(&text, &voice, volume, rate) })); });
}

/// macOS's voice of this name or identifier; none: the system's own is used.
unsafe fn voice_named(wanted: &str) -> Option<Retained<AnyObject>> { unsafe {
    if wanted.is_empty() { return None; }
    let all: Retained<AnyObject> = msg_send![class!(AVSpeechSynthesisVoice), speechVoices];
    let count: usize = msg_send![&*all, count];
    let found = (0..count).map(|i| -> Retained<AnyObject> { msg_send![&*all, objectAtIndex: i] }).find(|v| {
        let (name, id): (Retained<NSString>, Retained<NSString>) = (msg_send![&**v, name], msg_send![&**v, identifier]);
        name.to_string().eq_ignore_ascii_case(wanted) || id.to_string() == wanted
    });
    if found.is_none() { crate::log("VcNarrator: no installed voice has the name in its settings; the system's speaks"); }
    found
} }

/// On the main thread.
unsafe fn say(text: &str, voice: &str, volume: f32, rate: f32) { unsafe {
    let words: Retained<AnyObject> = msg_send![class!(AVSpeechUtterance), speechUtteranceWithString: &*NSString::from_str(text)];
    let _: () = msg_send![&*words, setVolume: volume];
    // macOS's own scale is 0 to 1, with its normal speed in the middle.
    let _: () = msg_send![&*words, setRate: (rate * AVSpeechUtteranceDefaultSpeechRate).clamp(0.0, 1.0)];
    if let Some(voice) = voice_named(voice) { let _: () = msg_send![&*words, setVoice: &*voice]; }
    SPEAKER.with(|s| if let Some(s) = s { let _: () = msg_send![&**s, speakUtterance: &*words]; });
} }

/// Checks what [`before`] calls.
pub fn install(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    READY.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn your_own_changes_are_said_once() {
        let mut own = Own::default();
        assert_eq!(own_change(&mut own, Some(5), true, false), Some((Said::Join, 5)), "joining muted says only that");
        assert_eq!(own_change(&mut own, Some(5), true, false), None, "a camera or a stream changes nothing here");
        assert_eq!(own_change(&mut own, Some(5), false, false), Some((Said::Unmute, 5)));
        assert_eq!(own_change(&mut own, Some(5), true, true), Some((Said::Deafen, 5)));
        assert_eq!(own_change(&mut own, Some(5), false, false), Some((Said::Undeafen, 5)));
        assert_eq!(own_change(&mut own, Some(6), false, false), Some((Said::Move, 6)));
        assert_eq!(own_change(&mut own, None, false, false), Some((Said::Leave, 6)));
        assert_eq!(own_change(&mut own, None, true, false), None, "outside a call nothing is said");
    }

    #[test]
    fn names_are_in_their_plain_form() { assert_eq!(nfkc("Ｖｉｎｎｙ ①"), "Vinny 1"); }

    #[test]
    fn an_unknown_voice_is_the_systems() { assert!(unsafe { voice_named("no such voice") }.is_none()); }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        install(&vinny_hook::macho::MachO::parse(&file).unwrap()).unwrap();
    }
}
