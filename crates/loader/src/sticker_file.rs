//! The GIF FakeNitro sends for an animated (APNG) sticker, and its way into the
//! files waiting above the chat box: Vencord's `makeAnimatedStickerFile` and
//! its `CloudUpload` of `{id}.gif`.
//!
//! Vencord fetches the sticker's picture and builds the GIF while the send
//! waits. Vinny's send runs on Discord's UI thread, which must never wait on
//! the network, so the GIF is started as soon as such a sticker is picked
//! (`sticker_send.rs`), on a thread of its own, and the send takes it when it is
//! ready ([`get`]). The picture is fetched from the same address as Vencord's
//! (`media.discordapp.net`), and made into a GIF by D's port of Vencord's
//! converter (`vinny::plugins::sticker_gif`), byte for byte as `gifenc` writes it.
//!
//! Stable 2.0.102170 (`vault/Research/FakeNitro Stickers Upload.md`): the GIF
//! goes in through `+0x3c88b8c(pane, &name, &bytes, cx)`, Discord's own "pasted
//! image", which adds it to the waiting files under the box (with Discord's own
//! size and count checks, and their notices) before it returns, on the UI
//! thread. Nothing is logged but lengths and times (D15).

use std::io::Read;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use vinny::core::StickerGif;

type Range = (u64, u64, u64);

/// `(pane, &name String, &bytes Vec<u8>, cx) -> added`: a pasted image into the
/// waiting files. Takes both (they come from Discord's allocator, and Discord
/// frees them); returns 0 when Discord refuses (too big or too many files: it
/// says so; no permission to attach files: it doesn't).
const ADD: Range = (0x3c88b8c, 0x3c88d3c, 0xca3a0424f7ddfcac);
/// Discord's allocator and its free, as `send_hook.rs` has them.
const ALLOC: Range = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);
const FREE: Range = (0x50630c8, 0x5063114, 0x7679fd45eb4f62b3);
/// Relied on, not called: the add's chain down to the uploads store (the gate,
/// staging, staging of a file in memory, the store's add and its notice, the
/// store itself), the item made from the name, and its type from the name's
/// extension (`.gif` is `image/gif`).
const MEANING: [Range; 9] = [
    (0x3c8a398, 0x3c8a47c, 0x02645852ffbcd331),
    (0x3c88b10, 0x3c88b8c, 0x498ca86f299ed1a0),
    (0x3b001a8, 0x3b003f0, 0xb564fad203336f9a),
    (0x3affdd0, 0x3b001a8, 0x5825fbcb5fcf098e),
    (0x3c88e5c, 0x3c890b4, 0xafd11ad71b9be484),
    (0x60ba49c, 0x60ba52c, 0x25b2507f95180f00),
    (0xbd67fc8, 0xbd68168, 0x90daacf407cb68a1),
    (0xc3240a8, 0xc3243d8, 0xd220b7c31f8b8d82),
    (0xd4a56f4, 0xd4a5b18, 0xb7669a5c4fb27743),
];

/// GIFs kept at once (one per sticker and size picked; a few hundred KB each).
const KEPT: usize = 8;
/// The fetch's whole time, and the most it reads (stickers are at most 512 KB).
const FETCH_TIME: Duration = Duration::from_secs(20);
const LARGEST: u64 = 16 << 20;

/// A Rust `String` or `Vec<u8>` as Discord lays it out.
#[repr(C)]
struct Owned { cap: usize, ptr: *mut u8, len: usize }

#[derive(Clone, Copy)]
struct Discord {
    add: unsafe extern "C-unwind" fn(u64, *mut Owned, *mut Owned, u64) -> u32,
    alloc: unsafe extern "C-unwind" fn(usize, usize) -> *mut u8,
    free: unsafe extern "C-unwind" fn(*mut u8, usize, usize),
}

static DISCORD: OnceLock<Discord> = OnceLock::new();

/// Where a sticker's GIF is.
#[derive(Clone)]
pub enum Got {
    Ready(Arc<Vec<u8>>),
    /// Still being fetched or made.
    Making,
    /// It couldn't be made (no picture, or not an animated one): Vencord sends
    /// nothing then. The next ask starts over.
    Failed,
}

static GIFS: Mutex<Vec<(StickerGif, Got)>> = Mutex::new(Vec::new());

fn gifs() -> std::sync::MutexGuard<'static, Vec<(StickerGif, Got)>> { GIFS.lock().unwrap_or_else(|e| e.into_inner()) }

/// Research only: `VINNY_RESEARCH_STICKER_APNG=<id>` has a server PNG sticker
/// count as animated (`sticker_facts.rs`), and its GIF made from the picture of
/// sticker `<id>` (one of Discord's own animated ones). For testing the GIF's
/// way with no animated server sticker at hand. Off unless set.
pub fn research_apng() -> Option<u64> {
    static ID: OnceLock<Option<u64>> = OnceLock::new();
    *ID.get_or_init(|| std::env::var("VINNY_RESEARCH_STICKER_APNG").ok().and_then(|v| v.parse().ok()).filter(|&id| id != 0))
}

/// The sticker's picture, as Vencord's `fetch(stickerLink)` gets it. Errors say
/// what went wrong without the address (it has the sticker's id).
fn fetch(gif: StickerGif) -> Result<Vec<u8>, String> {
    let url = StickerGif { id: research_apng().unwrap_or(gif.id), ..gif }.url();
    let answer = match ureq::get(&url).timeout(FETCH_TIME).call() {
        Ok(a) => a,
        Err(ureq::Error::Status(code, _)) => return Err(format!("Discord's media server answered {code}")),
        Err(e) => return Err(format!("no answer from Discord's media server ({})", e.kind())),
    };
    let mut png = Vec::new();
    answer.into_reader().take(LARGEST).read_to_end(&mut png).map_err(|e| format!("the picture didn't arrive whole ({})", e.kind()))?;
    Ok(png)
}

fn set(gif: StickerGif, got: Got) {
    let mut all = gifs();
    if let Some(slot) = all.iter_mut().find(|(g, _)| *g == gif) { slot.1 = got; }
}

/// Marks the GIF as being made, making room for it. `false` if it is made or
/// being made already.
fn reserve(all: &mut Vec<(StickerGif, Got)>, gif: StickerGif) -> bool {
    if all.iter().any(|(g, got)| *g == gif && !matches!(got, Got::Failed)) { return false; }
    all.retain(|(g, _)| *g != gif);
    while all.len() >= KEPT {
        // The oldest one not being made (the newest are the ones picked last).
        let Some(i) = all.iter().position(|(_, got)| !matches!(got, Got::Making)) else { break };
        all.remove(i);
    }
    all.push((gif, Got::Making));
    true
}

/// What an ask finds: a failed GIF is said once and forgotten. `None`: not asked for yet.
fn look(all: &mut Vec<(StickerGif, Got)>, gif: StickerGif) -> Option<Got> {
    let got = all.iter().find(|(g, _)| *g == gif).map(|(_, got)| got.clone())?;
    if matches!(got, Got::Failed) { all.retain(|(g, _)| *g != gif); }
    Some(got)
}

/// Whether the sticker's GIF is made, without changing anything (a failed one
/// is still there to be said by [`get`]).
fn is_ready(all: &[(StickerGif, Got)], gif: StickerGif) -> bool {
    all.iter().any(|(g, got)| *g == gif && matches!(got, Got::Ready(_)))
}

/// Whether the sticker's GIF is made already. Changes nothing.
pub fn ready(gif: StickerGif) -> bool { is_ready(&gifs(), gif) }

/// Starts making the sticker's GIF, on a thread of its own, unless it is made
/// or being made already. Never waits.
pub fn make(gif: StickerGif) {
    if !reserve(&mut gifs(), gif) { return; }
    let started = std::thread::Builder::new().name("vinny-sticker-gif".into()).spawn(move || {
        let t = Instant::now();
        let made = std::panic::catch_unwind(|| fetch(gif).and_then(|png| vinny::plugins::sticker_gif::apng_to_gif(&png, gif.size)))
            .unwrap_or_else(|_| Err("the converter failed".into()));
        let ms = t.elapsed().as_millis();
        match made {
            Ok(bytes) => {
                crate::log(&format!("sticker: the animated sticker is a GIF now ({} bytes, {}×{}, {ms} ms)", bytes.len(), gif.size, gif.size));
                set(gif, Got::Ready(Arc::new(bytes)));
            }
            Err(why) => {
                crate::log(&format!("sticker: Vinny couldn't make the animated sticker into a GIF ({why}, {ms} ms); a message with it won't be sent, as in Vencord"));
                set(gif, Got::Failed);
            }
        }
    });
    if started.is_err() {
        crate::log("sticker: no thread to make the animated sticker's GIF on");
        set(gif, Got::Failed);
    }
}

/// The sticker's GIF if it is made. One not asked for yet is started now, and a
/// failed one is forgotten, so the next ask tries again.
pub fn get(gif: StickerGif) -> Got {
    let got = look(&mut gifs(), gif);
    got.unwrap_or_else(|| {
        make(gif);
        Got::Making
    })
}

/// Memory from Discord's allocator holding `bytes`, for Discord to own.
unsafe fn owned(discord: &Discord, bytes: &[u8]) -> Option<Owned> {
    let ptr = unsafe { (discord.alloc)(bytes.len(), 1) };
    if ptr.is_null() { return None; }
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len()) };
    Some(Owned { cap: bytes.len(), ptr, len: bytes.len() })
}

/// Adds the GIF to the files waiting above the chat box in `pane`, as a pasted
/// image named `{id}.gif`. `Some(true)` if Discord took it, `Some(false)` if it
/// refused (it says why, except for a missing permission to attach files),
/// `None` if Vinny can't add files here, or Discord gives no memory.
///
/// # Safety
/// `pane` and `cx` as the send hook was given them, on Discord's UI thread,
/// with no lock of Discord's held (the add takes the cache's and the uploads').
pub unsafe fn add(pane: u64, gif: StickerGif, bytes: &[u8], cx: u64) -> Option<bool> {
    crate::file_names::keep(&gif.file_name());
    unsafe { add_named(pane, &gif.file_name(), bytes, cx) }
}

/// Adds `bytes` to the files waiting above the chat box in `pane` under `name`, as Discord's
/// own pasted file (its type from the name's extension). As [`add`]. Vinny's own add: the Drive
/// upload's watch on Discord's adds (`drive_upload.rs`) leaves it alone.
///
/// # Safety
/// As [`add`].
pub unsafe fn add_named(pane: u64, name: &str, bytes: &[u8], cx: u64) -> Option<bool> {
    let discord = DISCORD.get()?;
    if pane == 0 || bytes.is_empty() || name.is_empty() { return None; }
    let mut name = unsafe { owned(discord, name.as_bytes()) }?;
    let Some(mut bytes) = (unsafe { owned(discord, bytes) }) else {
        // Not handed over, so still Vinny's to give back.
        unsafe { (discord.free)(name.ptr, name.cap, 1) };
        return None;
    };
    // Both are Discord's from here, whatever it answers.
    Some(crate::drive_upload::own_add(|| unsafe { (discord.add)(pane, &mut name, &mut bytes, cx) }) & 1 == 1)
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    match [ADD, ALLOC, FREE].into_iter().chain(MEANING).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(range) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => Ok(()),
    }
}

/// Finds Discord's add if this is the build Vinny knows. Patches nothing.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::send_hook::hooked() { return Err("the send hook isn't in".into()); }
    check(m)?;
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    let discord = unsafe {
        Discord {
            add: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, *mut Owned, *mut Owned, u64) -> u32>(at(ADD)),
            alloc: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(usize, usize) -> *mut u8>(at(ALLOC)),
            free: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*mut u8, usize, usize)>(at(FREE)),
        }
    };
    DISCORD.set(discord).map_err(|_| "already found".to_string())
}

/// Whether [`install`] found the add.
pub fn found() -> bool { DISCORD.get().is_some() }

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(all: &[(StickerGif, Got)]) -> Vec<u64> { all.iter().map(|(g, _)| g.id).collect() }

    #[test]
    fn a_gif_is_made_once_and_a_failed_one_starts_over() {
        let (gif, other) = (StickerGif { id: 1, size: 160 }, StickerGif { id: 1, size: 512 });
        let mut all = vec![];
        assert!(look(&mut all, gif).is_none(), "not asked for yet");
        assert!(!is_ready(&all, gif));
        assert!(reserve(&mut all, gif));
        assert!(!reserve(&mut all, gif), "being made: not again");
        assert!(!is_ready(&all, gif), "being made isn't made");
        assert!(matches!(look(&mut all, gif), Some(Got::Making)));
        all[0].1 = Got::Ready(Arc::new(vec![1, 2, 3]));
        assert!(is_ready(&all, gif) && !is_ready(&all, other), "made, at this size only");
        assert!(!reserve(&mut all, gif), "made: not again");
        assert!(matches!(look(&mut all, gif), Some(Got::Ready(b)) if *b == [1, 2, 3]), "and kept");
        assert!(look(&mut all, other).is_none(), "another size is another GIF");
        all[0].1 = Got::Failed;
        assert!(!is_ready(&all, gif) && all.len() == 1, "a failed one isn't made, and is still there to be said");
        assert!(matches!(look(&mut all, gif), Some(Got::Failed)), "said once");
        assert!(look(&mut all, gif).is_none(), "then forgotten");
        all.push((gif, Got::Failed));
        assert!(reserve(&mut all, gif), "a failed one is made again");
        assert_eq!(ids(&all), [1]);
    }

    #[test]
    fn at_most_a_few_are_kept_and_none_being_made_is_dropped() {
        let mut all: Vec<(StickerGif, Got)> = (0..KEPT as u64).map(|id| (StickerGif { id, size: 160 }, Got::Ready(Arc::new(vec![])))).collect();
        all[0].1 = Got::Making;
        assert!(reserve(&mut all, StickerGif { id: 100, size: 160 }));
        assert_eq!(all.len(), KEPT);
        assert_eq!(ids(&all)[..2], [0, 2], "the oldest made one went; the one being made stays");
        assert_eq!(ids(&all)[KEPT - 1], 100);
        let mut busy: Vec<(StickerGif, Got)> = (0..KEPT as u64).map(|id| (StickerGif { id, size: 160 }, Got::Making)).collect();
        assert!(reserve(&mut busy, StickerGif { id: 100, size: 160 }), "all being made: one more anyway");
        assert_eq!(busy.len(), KEPT + 1);
    }

    #[test]
    fn the_research_switch_is_off_unless_set() {
        if std::env::var_os("VINNY_RESEARCH_STICKER_APNG").is_none() { assert_eq!(research_apng(), None); }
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
        let text = m.section("__TEXT", "__text").unwrap();
        for r in [ADD, ALLOC, FREE].into_iter().chain(MEANING) {
            let mut other = file.clone();
            other[(text.offset + m.text_base + r.0 + 8 - text.addr) as usize] ^= 1;
            assert!(check(&vinny_hook::macho::MachO::parse(&other).unwrap()).is_err(), "one changed bit at +{:#x} is refused", r.0);
        }
    }
}
