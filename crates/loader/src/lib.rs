//! vinny-loader: the library vinny-launcher injects into Discord Phoenix.
//!
//! On load (before Discord's `main`), in Discord's main process only, it finds
//! Vinny's hook points in this Phoenix build, hooks them, and starts Vinny's core
//! and plugins natively on their own thread (`native`). No Sunbird, no
//! WebAssembly. Nothing here may crash Discord.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub mod builds;
pub mod gateway;
pub mod message_row;
mod message_text;
mod blur_nsfw;
mod deleted_media;
mod deleted_remove;
mod direct_download;
mod image_link;
mod image_filename;
mod image_zoom;
mod image_quality;
mod copy_file_contents;
mod voice_download;
mod picture_in_picture;
mod picture_window;
mod account;
mod add_attachments;
mod ready;
mod own_delete;
mod cached_messages;
mod attachment_requests;
mod own_removal;
mod auth_sessions;
mod link_stickers;
mod link_transform;
mod loading_quotes;
mod call_idle;
mod char_counter;
mod preview_message;
mod jump_to_top;
mod custom_idle;
mod call_timer;
mod file_names;
mod gif_paste;
mod gif_picker;
mod gif_favorites;
mod narrator;
mod emoji_search;
mod gif_provider;
mod code_blocks;
mod all_message_buttons;
mod quick_mention;
mod hide_media;
mod name_facts;
mod show_name;
mod irc_colors;
mod timeout_left;
mod show_hidden_things;
mod quick_reactions;
mod sound_volume;
mod secret_ringtone;
mod gif_alt_text;
mod message_link_embeds;
mod stream_preview;
mod relative_time;
mod status_shapes;
mod suppress_embeds;
mod commands;
mod friend_invites;
mod my_plugins;
mod no_blocked;
mod typing_dots;
mod typing_list;
mod typing_tweaks;
mod expand_roles;
mod no_f1;
mod no_unblock_to_jump;
mod reveal_spoilers;
mod vc_double_click;
mod always_trust;
mod open_in_app;
mod onboarding_delay;
mod pending_counts;
mod edit_last;
mod folder_icon;
mod folder_sidebar;
mod hidden_channels;
mod hidden_page;
mod friends;
mod server_folders;
mod server_list;
mod who_reacted;
mod send_hook;
mod thread_send;
mod edit_hook;
mod emoji_facts;
mod emoji_unlock;
mod sticker_facts;
mod sticker_file;
mod sticker_send;
mod sticker_unlock;
mod question;
mod drive_upload;
mod send_wait;
mod overlay;
mod translate_dialog;
mod category_dialog;
mod timestamp_input;
mod timestamp_picker;
mod server_names;
mod hover_bar;
mod forget;
mod inject;
mod message_actions;
mod message_click;
mod window_refresh;
mod emoji_menu;
mod menu_plugins;
mod menus;
mod picture_menu;
mod translation_row;
mod name_extras;
mod name_line;
mod new_guild_settings;
mod account_age;
mod member_count;
mod member_rows;
mod mobile_status;
mod mutual_groups;
mod platform_status;
mod mention_avatars;
mod asked;
mod petpet;
mod role_colors;
mod user_voice_show;
mod profile_badges;
mod typing;
mod composer;
mod reply_ping;
mod quick_reply;
mod full_search_context;
mod custom_commands;
mod edit_users;
mod edit_users_dialog;
mod tag_dialog;
mod reply_timestamp;
mod jump;
mod silent_message;
mod panel;
mod raw_data;
mod raw_dialog;
mod member_permissions;
mod permissions_dialog;
mod server_info;
mod server_info_dialog;
mod better_role_context;
mod better_role_dot;
mod better_search;
mod one_ping;
mod keep_channel;
mod streamer_on_stream;
mod better_upload_button;
mod no_masked_url_paste;
mod super_reactions;
mod account_panel;
mod spotify_controls;
mod sort_friend_requests;
mod auto_dnd;
mod ignore_activities;
mod music_presence;
mod expression_manager;
mod expression_requests;
mod expression_dialog;
mod experiments;
mod fake_profile_themes;
mod always_animate;
mod youtube_embeds;
mod player_clicks;
mod volume_booster;
mod voice_audio;
mod voice_messages;
mod press;
mod valid_reply;
mod valid_user;
mod review_api;
mod review_auth;
mod connections;
mod dearrow;
mod profile_themes;
mod review_card;
mod review_dialog;
mod rpc;
pub mod native;
pub mod scrub;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod settings_menu;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod settings_page;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod theme;
mod colours;
mod ui;
mod updater;
mod notifications;
#[cfg(target_os = "macos")]
mod permissions;
mod pin_dms;
mod backup;
pub mod drive;
mod patch_helper;
mod avatar_edit_menu;
mod icon_clicks;
mod image_viewer;
mod discord_updates;
mod view_icons;

pub fn data_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(Path::new(&home).join("Library/Application Support/Vinny"))
}

static LOG_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The log never grows past this; the older half is dropped.
const LOG_MAX: u64 = 512 * 1024;

/// Appends a line to the loader log (and stderr). Best-effort. Every line is
/// scrubbed of personal data first (see `scrub`), and the file is readable by
/// your macOS account only.
pub fn log(line: &str) {
    let line = &scrub::scrub(line);
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    // Not eprintln!: that panics when stderr can't be written.
    let _ = writeln!(std::io::stderr(), "[vinny-loader] {line}");
    // Unit tests never write to the real log: their made-up events read like live ones.
    let path = LOG_PATH.lock().ok().and_then(|p| p.clone()).or_else(|| if cfg!(test) { None } else { data_dir().map(|d| d.join("loader.log")) });
    if let Some(path) = path {
        use std::os::unix::fs::OpenOptionsExt;
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_MAX) {
            if let Ok(old) = std::fs::read(&path) {
                let half = &old[old.len() / 2..];
                let keep = half.iter().position(|&b| b == b'\n').map_or(&[][..], |i| &half[i + 1..]);
                let _ = std::fs::write(&path, keep);
            }
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(&path) {
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
            // One write for the whole line: lines from two threads can't mix.
            let _ = f.write_all(format!("{secs} {line}\n").as_bytes());
        }
    }
}

/// What a panic said, for the log: only up to its first quote. Rust quotes the text it was
/// working on there, which can be someone's message.
pub(crate) fn panic_text(e: &(dyn std::any::Any + Send)) -> String {
    let said = e.downcast_ref::<&str>().copied().or_else(|| e.downcast_ref::<String>().map(String::as_str)).unwrap_or_default();
    said.split(['`', '\'', '"']).next().unwrap_or_default().trim_end().to_string()
}

#[test]
fn a_panic_never_logs_the_text_it_was_about() {
    let text = String::from("\u{e9} my secret");
    let e = std::panic::catch_unwind(|| text[1..].len()).unwrap_err();
    let said = panic_text(&*e);
    assert!(said.contains("byte index") && !said.contains("secret"), "{said}");
}

/// In `Contents/Resources` of a Discord that `vinny patch` put Vinny in.
pub const PATCHED: &str = "vinny-patched";

/// Started from a Discord Vinny was put in, or from a Vinny.app that an older Vinny made (it sets VINNY).
/// Anywhere else Vinny stays silent.
fn is_wanted() -> bool {
    std::env::var_os("VINNY").is_some()
        || std::env::current_exe().is_ok_and(|e| e.ancestors().nth(2).is_some_and(|contents| contents.join("Resources").join(PATCHED).exists()))
}

/// True in Discord's main process: not the CEF helpers or the crash handler,
/// which inherit the insert. The crash handler is Discord's own executable run
/// under another name.
fn is_main_process() -> bool {
    if !is_wanted() { return false; }
    let exe = std::env::current_exe().unwrap_or_default();
    let name = exe.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let called = std::env::args().next().unwrap_or_default();
    !name.contains("Helper") && !called.contains("Crash Handler") && exe.parent().is_some_and(|p| p.ends_with("Contents/MacOS"))
}

fn start() {
    if !is_wanted() { return; }
    let Some(dir) = data_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    // What is in it (settings with keys, kept messages) is for this macOS account only.
    let _ = std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700));
    if let Ok(mut p) = LOG_PATH.lock() { *p = Some(dir.join("loader.log")); }
    log(&format!("vinny-loader {} in pid {} ({})", env!("CARGO_PKG_VERSION"), std::process::id(), std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()));
    if !is_main_process() { return; }
    // Vinny's core first (so hooks have somewhere to send work), then the hooks.
    let started = native::start(dir.join("storage.json"));
    discord_updates::watch();
    #[cfg(target_os = "macos")]
    if std::env::var("VINNY_REQUEST_PERMISSIONS").as_deref() == Ok("1") {
        permissions::setup();
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    install_hooks();
    updater::on_start(builds::chosen().is_some());
    // Discord goes on when this returns, and soon picks the quote for its loading screen: the
    // plugins must have said theirs. They usually have by now; never waits long.
    let _ = started.recv_timeout(std::time::Duration::from_secs(1));
}

/// Calls seen at each hook point (index = position in vinny_hook::points::POINTS).
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
static PROBE_CALLS: [std::sync::atomic::AtomicU64; 16] = [const { std::sync::atomic::AtomicU64::new(0) }; 16];

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
extern "C" fn probe_hit(id: u64, regs: *const [u64; 9]) {
    // Discord is about to apply a batch of gateway events (its first in x1): plugins may rewrite them.
    if id == GATEWAY_SCAN {
        let r = unsafe { *regs };
        let _ = std::panic::catch_unwind(|| gateway::scan("raw", &r));
        return;
    }
    if id == GATEWAY_PARSE || id == GATEWAY_DISPATCH {
        let r = unsafe { *regs };
        let (step, run): (&str, fn(&[u64; 9])) = if id == GATEWAY_PARSE { ("parse", gateway::parse) } else { ("dispatch", gateway::dispatch) };
        if let Err(e) = std::panic::catch_unwind(|| run(&r)) {
            static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let why = crate::panic_text(&*e);
            if N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 5 { log(&format!("gateway.{step} panicked: {}", why.chars().take(160).collect::<String>())); }
        }
        return;
    }
    if settings_menu::hit(id, unsafe { &*regs }) { return; }
    let n = PROBE_CALLS.get(id as usize).map_or(0, |c| c.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    // Gateway events go to Vinny's plugins.
    if vinny_hook::points::POINTS.get(id as usize).is_some_and(|p| p.name == "gateway.apply") {
        // Events rewritten in the parse loop are brought in line in the batch
        // too (see `gateway::apply`); then plugins observe them all.
        let (client, batch) = unsafe { ((*regs)[0], (*regs)[1]) };
        if let Err(e) = std::panic::catch_unwind(|| gateway::apply(batch)) {
            static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let why = crate::panic_text(&*e);
            if N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 5 { log(&format!("gateway.apply panicked: {}", why.chars().take(160).collect::<String>())); }
        }
        let handed_on = std::panic::catch_unwind(|| {
            // READY holds your token and more: only its reduced form leaves here.
            // An event about a server you lost gets the server's name, read before it was applied.
            let events = gateway::read_batch(batch);
            if events.iter().any(|(name, _)| name == "READY") { panel::ready_applied(); }
            let events = server_names::add(ready::settle(events));
            // x0 is the client the batch came to: plugins learn whose events they are.
            if !events.is_empty() {
                let me = gateway::me_of(client);
                // A friend you removed or a server or group you left says so.
                let events = own_removal::mark(events, me);
                // After its READY, an account's servers by name.
                let events = server_names::with_names(events, client);
                for (_, json) in events.iter().filter(|(name, _)| name == "SESSIONS_REPLACE") { gateway::note_sessions(me, json); }
                native::send(native::Work::Gateway(events, me));
            }
        });
        if handed_on.is_err() { log("gateway.apply: plugins missed a batch, Vinny panicked"); }
    }
    if vinny_hook::points::POINTS.get(id as usize).is_some_and(|p| p.name == "ops.typing") {
        let regs = unsafe { &*regs };
        let _ = std::panic::catch_unwind(|| typing::on_task(regs));
    }
    // VINNY_PROBE=inspect: describe the arguments of the first few calls.
    // Research: VINNY_PROBE_ADDRS hooks raw offsets (ids 100+); VINNY_PROBE_MATCH
    // reports where a marker word sits in the arguments. Only the location is
    // logged, never the text around it.
    if let Some(marker) = MARKER.get() {
        let regs = unsafe { *regs };
        let _ = std::panic::catch_unwind(|| find_marker(id, &regs, marker.as_bytes()));
    }
    if id >= 100 {
        // Research: each distinct caller of a raw hook, once (offsets and small numbers only).
        if std::env::var_os("VINNY_PROBE_LR").is_some() {
            let lr = unsafe { *(regs as *const u64).sub(1) };
            static SEEN: std::sync::Mutex<Vec<(u64, u64, u64)>> = std::sync::Mutex::new(Vec::new());
            let x0 = unsafe { (*regs)[0] };
            let page = vinny_hook::inline::safe_read(x0, 2).map_or(0xffff, |b| u16::from_le_bytes([b[0], b[1]]) as u64);
            let key = (id, lr, page);
            let mut seen = SEEN.lock().unwrap();
            if seen.len() < 400 && !seen.contains(&key) {
                seen.push(key);
                let base = RAW_BASE.load(std::sync::atomic::Ordering::Relaxed);
                log(&format!("raw {id} from exe+{:#x} page {page:#06x} n={n}", lr.wrapping_sub(base)));
            }
        }
        return;
    }
    if n < 4 && INSPECT.load(std::sync::atomic::Ordering::Relaxed) {
        let regs = unsafe { *regs };
        let name = vinny_hook::points::POINTS.get(id as usize).map_or("?", |p| p.name);
        let _ = std::panic::catch_unwind(|| inspect(name, n, &regs));
    }
}

/// Probe ids of the hooks in front of Discord's gateway parsing: the parse
/// step (first event) and its per-event dispatch closure (every event).
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const GATEWAY_PARSE: u64 = 202;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const GATEWAY_DISPATCH: u64 = 204;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const GATEWAY_SCAN: u64 = 203;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
static RAW_BASE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
static MARKER: std::sync::OnceLock<String> = std::sync::OnceLock::new();
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
static RAW: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());

/// Looks for `marker` behind each argument register, three pointers deep,
/// skipping Vinny's own copies of it (the setting and the environment).
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn find_marker(id: u64, regs: &[u64; 9], marker: &[u8]) {
    use vinny_hook::inline::safe_read;
    let own = |a: u64| {
        let ours = MARKER.get().map_or(0, |m| m.as_ptr() as u64);
        let env = unsafe { libc_getenv(c"VINNY_PROBE_MATCH".as_ptr()) } as u64;
        a == ours || a == env
    };
    let at = |a: u64| if own(a) { None } else { safe_read(a, 512).and_then(|b| b.windows(marker.len()).position(|w| w == marker)) };
    let name = if id >= 100 { RAW.lock().ok().and_then(|r| r.get((id - 100) as usize).map(|o| format!("raw +{o:#x}"))).unwrap_or_default() }
        else { vinny_hook::points::POINTS.get(id as usize).map_or("?".into(), |p| p.name.to_string()) };
    let words = |a: u64, n: usize| safe_read(a, n * 8).map(|b| b.chunks_exact(8).map(|w| u64::from_le_bytes(w.try_into().unwrap())).collect::<Vec<_>>()).unwrap_or_default();
    let mut hits = 0;
    for (ri, &r) in regs.iter().enumerate() {
        if let Some(o) = at(r) {
        log(&format!("marker: {name} x{ri} -> text at +{o:#x}")); hits += 1;
        // Numbers only (pointers, lengths, flags): the layout of the other arguments.
        if ri == 0 && std::env::var_os("VINNY_PROBE_DUMP").is_some() {
            for (k, n) in [(2usize, 8usize), (6, 6), (8, 4)] {
                log(&format!("dump: {name} *x{k} = {}", words(regs[k], n).iter().map(|w| format!("{w:#x}")).collect::<Vec<_>>().join(" ")));
            }
            log(&format!("dump: {name} regs = {}", regs.iter().map(|w| format!("{w:#x}")).collect::<Vec<_>>().join(" ")));
        }
    }
        for (o1, p1) in words(r, 16).into_iter().enumerate() {
            if let Some(o) = at(p1) { log(&format!("marker: {name} x{ri}+{:#x} -> text at +{o:#x}", o1 * 8)); hits += 1; continue; }
            for (o2, p2) in words(p1, 8).into_iter().enumerate() {
                if let Some(o) = at(p2) { log(&format!("marker: {name} x{ri}+{:#x} -> +{:#x} -> text at +{o:#x}", o1 * 8, o2 * 8)); hits += 1; continue; }
                for (o3, p3) in words(p2, 0).into_iter().enumerate() {
                    if let Some(o) = at(p3) { log(&format!("marker: {name} x{ri}+{:#x} -> +{:#x} -> +{:#x} -> text at +{o:#x}", o1 * 8, o2 * 8, o3 * 8)); hits += 1; }
                    if hits > 6 { return; }
                }
            }
        }
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
unsafe extern "C" { #[link_name = "getenv"] fn libc_getenv(name: *const std::ffi::c_char) -> *const u8; }

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
static INSPECT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Logs where readable text sits behind each argument register, following
/// pointers two levels deep: how Vinny learns a hook point's argument layout.
/// Whether `addr` lies in a loaded binary (its built-in strings), not the heap.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn in_loaded_image(addr: u64) -> bool {
    #[repr(C)]
    struct DlInfo { fname: *const i8, fbase: *mut u8, sname: *const i8, saddr: *mut u8 }
    unsafe extern "C" { fn dladdr(addr: *const u8, info: *mut DlInfo) -> i32; }
    let mut info = DlInfo { fname: std::ptr::null(), fbase: std::ptr::null_mut(), sname: std::ptr::null(), saddr: std::ptr::null_mut() };
    unsafe { dladdr(addr as *const u8, &mut info) != 0 && !info.fbase.is_null() }
}

/// `addr` as an offset into the loaded binary that holds it.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(crate) fn image_offset(addr: u64) -> Option<u64> {
    #[repr(C)]
    struct DlInfo { fname: *const i8, fbase: *mut u8, sname: *const i8, saddr: *mut u8 }
    unsafe extern "C" { fn dladdr(addr: *const u8, info: *mut DlInfo) -> i32; }
    let mut info = DlInfo { fname: std::ptr::null(), fbase: std::ptr::null_mut(), sname: std::ptr::null(), saddr: std::ptr::null_mut() };
    (unsafe { dladdr(addr as *const u8, &mut info) } != 0 && !info.fbase.is_null()).then(|| addr - info.fbase as u64)
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn inspect(name: &str, call: u64, regs: &[u64; 9]) {
    use vinny_hook::inline::safe_read;
    fn text_at(addr: u64) -> Option<String> {
        // Only text that is part of Discord's (or a library's) own files is shown.
        // Anything else (heap, stack) can be your data: only its length is logged.
        let b = safe_read(addr, 48)?;
        if !in_loaded_image(addr) {
            let n = b.iter().take_while(|&&c| (0x20..0x7f).contains(&c)).count();
            return (n >= 5).then(|| format!("<your data, {n}+ chars>"));
        }
        let n = b.iter().take_while(|&&c| (0x20..0x7f).contains(&c)).count();
        if n < 5 { return None; }
        let t = String::from_utf8_lossy(&b[..n]).into_owned();
        // Never log personal data: only the first 24 chars, and nothing that looks like an email, phone or token.
        let private = t.contains('@') || t.starts_with('+') || t.chars().filter(|c| c.is_ascii_digit()).count() > 8 && !t.contains('"');
        Some(if private { "<redacted>".into() } else { t.chars().take(24).collect() })
    }
    let mut lines = vec![format!("inspect {name} call {call}: x0..x8 = {}", regs.iter().map(|r| format!("{r:#x}")).collect::<Vec<_>>().join(" "))];
    let words = |a: u64, n: usize| safe_read(a, n * 8).map(|b| b.chunks_exact(8).map(|w| format!("{:#x}", u64::from_le_bytes(w.try_into().unwrap()))).collect::<Vec<_>>().join(" ")).unwrap_or_default();
    lines.push(format!("  words x1: {}", words(regs[1], 6)));
    if let Some(b) = safe_read(regs[1] + 8, 8) {
        let ev = u64::from_le_bytes(b.try_into().unwrap());
        lines.push(format!("  words *(x1+8): {}", words(ev, 12)));
    }
    for (ri, &r) in regs.iter().enumerate() {
        let Some(level1) = safe_read(r, 256) else { continue };
        for (o1, w) in level1.chunks_exact(8).enumerate() {
            let p1 = u64::from_le_bytes(w.try_into().unwrap());
            if let Some(t) = text_at(p1) { lines.push(format!("  x{ri}+{:#x} -> {t:?}", o1 * 8)); continue; }
            let Some(level2) = safe_read(p1, 128) else { continue };
            for (o2, w2) in level2.chunks_exact(8).enumerate() {
                let p2 = u64::from_le_bytes(w2.try_into().unwrap());
                if let Some(t) = text_at(p2) { lines.push(format!("  x{ri}+{:#x} -> +{:#x} -> {t:?}", o1 * 8, o2 * 8)); }
            }
        }
    }
    for l in lines.iter().take(80) { log(l); }
}

/// Before Discord's main() (no other threads yet): find Vinny's hook points in
/// this Phoenix build and hook them. The hooks observe (they never change what
/// Discord does) and pass what they see to Vinny. VINNY_PROBE=1 also logs call
/// counts every 30 s; VINNY_PROBE=inspect logs argument layouts.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn install_hooks() {
    unsafe extern "C" { fn _NSGetMachExecuteHeader() -> *const u8; }
    let Ok(exe) = std::env::current_exe() else { return };
    let Ok(file) = std::fs::read(&exe) else { return log("probe: can't read the executable") };
    let m = match vinny_hook::macho::MachO::parse(&file) { Ok(m) => m, Err(e) => return log(&format!("probe: {e}")) };
    let slide = unsafe { _NSGetMachExecuteHeader() } as u64 - m.text_base;
    if std::env::var("VINNY_PROBE").as_deref() == Ok("inspect") { INSPECT.store(true, std::sync::atomic::Ordering::Relaxed); }
    let points = vinny_hook::points::resolve(&m);
    let mut names = Vec::new();
    for (i, f) in points {
        let name = vinny_hook::points::POINTS[i].name;
        match unsafe { vinny_hook::inline::probe((f + slide) as usize, i as u64, probe_hit) } {
            Ok(hook) => {
                std::mem::forget(hook);
                names.push((i, name));
                log(&format!("hooked {name} at +{:#x}", f - m.text_base));
                if name == "ops.typing" && !typing::check(f + slide) { log("ops.typing: not the layout Vinny knows; SilentTyping stays off"); }
            }
            Err(e) => log(&format!("couldn't hook {name}: {e}")),
        }
    }
    for p in vinny_hook::points::POINTS.iter().filter(|p| !names.iter().any(|(_, n)| *n == p.name)) { log(&format!("hook point {} not found in this Phoenix build", p.name)); }
    if let Some(off) = std::env::var("VINNY_SCAN_ADDR").ok().and_then(|a| u64::from_str_radix(a.trim_start_matches("0x"), 16).ok()) {
        let f = m.text_base + off;
        match vinny_hook::points::hookable(&m, f).and_then(|_| unsafe { vinny_hook::inline::probe((f + slide) as usize, GATEWAY_SCAN, probe_hit) }) {
            Ok(h) => { std::mem::forget(h); log(&format!("scan: hooked +{off:#x}")); }
            Err(e) => log(&format!("scan: +{off:#x}: {e}")),
        }
    }
    match gateway::install(&m, slide, (GATEWAY_PARSE, GATEWAY_DISPATCH), probe_hit) {
        Ok(()) => log("hooked gateway.parse and its per-event dispatch: plugins can rewrite events"),
        Err(e) => log(&format!("gateway.parse off: {e}")),
    }
    match window_refresh::install(&m, slide) {
        Ok(()) => log("found gpui's window refresh: a deleted message's reactions change look at once"),
        Err(e) => log(&format!("MessageLogger: reactions of a newly deleted message keep their look until the row is drawn again: {e}")),
    }
    match message_row::install(&m, slide) {
        Ok(()) => log("hooked message rows: MessageLogger can colour deleted messages"),
        Err(e) => log(&format!("message rows off: {e}")),
    }
    match message_click::install(&m, slide) {
        Ok(()) => log("hooked messages' boxes: clicks on messages can do something"),
        Err(e) => log(&format!("MessageClickActions: clicks on messages do nothing: {e}")),
    }
    match translation_row::install(&m, slide) {
        Ok(()) => log("hooked the end of a message: Translate can draw a translation under it"),
        Err(e) => log(&format!("Translate: translations won't be drawn under messages: {e}")),
    }
    match deleted_media::install(&m, slide) {
        Ok(()) => log("hooked box ids: MessageLogger draws deleted attachments gray, in colour while hovered"),
        Err(e) => log(&format!("MessageLogger: deleted attachments stay in colour: {e}")),
    }
    match blur_nsfw::install(&m, slide) {
        Ok(()) => log("hooked how messages and their pictures are drawn: BlurNSFW can blur them"),
        Err(e) => log(&format!("BlurNSFW: no picture is blurred: {e}")),
    }
    match deleted_remove::install(&m, slide) {
        Ok(()) => log("hooked media hover buttons: no Remove on a deleted attachment"),
        Err(e) => log(&format!("MessageLogger: Remove stays on deleted attachments: {e}")),
    }
    match hover_bar::install(&m, slide) {
        Ok(()) => log("hooked the message hover toolbar: plugin buttons, and Discord's taken out on deleted messages"),
        Err(e) => log(&format!("hover toolbar: no plugin buttons, and deleted messages keep Discord's buttons: {e}")),
    }
    if let Err(e) = image_link::install(&m, slide) { log(&format!("ImageLink: image links are hidden as before: {e}")); }
    if let Err(e) = image_quality::install(&m, slide) { log(&format!("FixImagesQuality: pictures are loaded as before: {e}")); }
    // After the hover toolbar: its delivers catch the file card's button.
    if let Err(e) = direct_download::install(&m, slide) { log(&format!("DirectFileDownload: Download opens the browser as before: {e}")); }
    match account::install(&m, slide) {
        Ok(()) => log("hooked READY's user: Vinny learns your account itself, with any plugins on or off"),
        Err(e) => log(&format!("account: Vinny won't know your account (Ignore Self can't tell your messages apart): {e}")),
    }
    match ready::install(&m, slide) {
        Ok(()) => log("READY goes to plugins, reduced (no token, session, e-mail or phone)"),
        Err(e) => log(&format!("ready: plugins don't learn your servers, emoji or Nitro: {e}")),
    }
    match server_names::install(&m) {
        Ok(()) => log("server names: a plugin told that you lost a server is told its name"),
        Err(e) => log(&format!("server names: a server you lose may be named by its number: {e}")),
    }
    match own_removal::install(&m, slide) {
        Ok(()) => log("hooked Discord's remove-friend, leave-server and leave-group requests: your own removals aren't told back to you"),
        Err(e) => log(&format!("RelationshipNotifier: a friend you remove or a server you leave may be told back to you: {e}")),
    }
    match link_transform::install(&m, slide) {
        Ok(()) => {
            log("hooked Discord's parse of the texts the chat draws: FakeNitro can draw a link to an emoji as the emoji");
            match link_stickers::install(&m, slide) {
                Ok(()) => log("hooked Discord's chat preparer: FakeNitro can draw a link to a sticker as the sticker"),
                Err(e) => log(&format!("FakeNitro: sticker links are drawn as links: {e}")),
            }
        }
        Err(e) => log(&format!("FakeNitro: emoji and sticker links are drawn as links: {e}")),
    }
    match auth_sessions::install(&m, slide) {
        Ok(()) => log("hooked Discord's reading of your login list: BetterSessions sees each login when Discord fetches it"),
        Err(e) => log(&format!("BetterSessions: Vinny can't read your login list: {e}")),
    }
    match cached_messages::install(&m, slide) {
        Ok(()) => log("found Discord's loaded messages: MessageLogger keeps deletes and edits of older messages too"),
        Err(e) => log(&format!("MessageLogger: only messages that arrived since Vinny started are kept: {e}")),
    }
    match own_delete::install(&m, slide) {
        Ok(()) => log("hooked Discord's own message drop: messages you delete can stay"),
        Err(e) => log(&format!("MessageLogger: messages you delete will vanish: {e}")),
    }
    match attachment_requests::install(&m, slide) {
        Ok(()) => log("hooked Discord's attachment lists for requests: MessageLogger's deleted attachments are left out"),
        Err(e) => log(&format!("MessageLogger: removing an attachment may fail while a deleted one is kept: {e}")),
    }
    match edit_last::install(&m, slide) {
        Ok(()) => log("hooked Discord's \"may you edit this message\": Up and s/// pass over kept deletes"),
        Err(e) => log(&format!("MessageLogger: Up arrow may open a kept delete for editing: {e}")),
    }
    match send_hook::install(&m, slide) {
        Ok(()) => log("hooked message sending: plugins can change what you send"),
        Err(e) => log(&format!("send: plugins can't change what you send: {e}")),
    }
    match thread_send::install(&m, slide) {
        Ok(()) => log("hooked creating a thread or forum post: plugins can change its first message"),
        Err(e) => log(&format!("thread send: a new thread's or post's first message goes as typed: {e}")),
    }
    match edit_hook::install(&m, slide) {
        Ok(()) => log("hooked saving an edit: plugins can change the text you save"),
        Err(e) => log(&format!("edit: plugins can't change the edits you save: {e}")),
    }
    // Before the facts: they ask the original "may use", not the hooked one.
    match emoji_unlock::install(&m, slide) {
        Ok(()) => log("hooked Discord's \"may you use this emoji\" and its poll picker: FakeNitro can offer every emoji in chat, not in polls"),
        Err(e) => log(&format!("FakeNitro: the emoji picker shows what Discord allows: {e}")),
    }
    match emoji_facts::install(&m, slide) {
        Ok(()) => log("found Discord's own answers about emoji, your permissions and Nitro: FakeNitro can ask"),
        Err(e) => log(&format!("FakeNitro: Vinny can't ask Discord about emoji, so it leaves every message alone: {e}")),
    }
    // The sticker bypass, in this order: the facts, Discord's own answers, the
    // file add for animated ones' GIFs (needs the send hook), the stage on pick
    // (needs those), then the picker (needs the rest).
    match sticker_facts::install(&m, slide) {
        Ok(()) => log("found Discord's own answers about stickers: FakeNitro can ask"),
        Err(e) => log(&format!("FakeNitro: Vinny can't ask Discord about stickers: {e}")),
    }
    if let Err(e) = sticker_unlock::prepare(&m, slide) { log(&format!("FakeNitro: Discord's own sticker answer isn't known: {e}")); }
    match sticker_file::install(&m, slide) {
        Ok(()) => log("found Discord's own add of a pasted image: FakeNitro can send an animated sticker as a GIF"),
        Err(e) => log(&format!("FakeNitro: Vinny can't add files to a message: {e}")),
    }
    match sticker_send::install(&m, slide) {
        Ok(()) => log("hooked picking a sticker: one Discord wouldn't send waits above the box, for FakeNitro to send"),
        Err(e) => log(&format!("FakeNitro: stickers go as Discord sends them: {e}")),
    }
    match sticker_send::install_at_once(&m, slide) {
        Ok(()) => log("hooked the sticker picker: one Discord would have sent at once still goes at once"),
        Err(e) => log(&format!("FakeNitro: a sticker picked waits above the box for Enter: {e}")),
    }
    match sticker_unlock::install(&m, slide) {
        Ok(()) => log("hooked Discord's \"can you send this sticker\": FakeNitro can offer every sticker"),
        Err(e) => log(&format!("FakeNitro: the sticker picker shows what Discord allows, and the sticker bypass is off: {e}")),
    }
    // After everything that asks whether FakeNitro's stickers are hooked: this hooks the pick for StickerPaste even where they aren't.
    if let Err(e) = sticker_send::install_paste(&m, slide) { log(&format!("StickerPaste: a picked sticker is still sent: {e}")); }
    match inject::install(&m, slide) {
        Ok(()) => log("found Discord's own local apply: plugins can hand Discord a MESSAGE_UPDATE"),
        Err(e) => log(&format!("plugins can't hand Discord events (MessageLogger's Clear Message History keeps removed attachments; DeArrow changes nothing): {e}")),
    }
    match inject::install_own(&m, slide) {
        Ok(()) => log("hooked Discord's own local apply: plugins rewrite its MESSAGE_UPDATEs (Remove Attachment's answer, …) as the gateway's"),
        Err(e) => log(&format!("Discord's own local MESSAGE_UPDATEs go by unrewritten (MessageLogger may lose an attachment it kept when you remove another): {e}")),
    }
    match forget::install(&m, slide) {
        Ok(()) => log("found Discord's own message remove: MessageLogger can clear what it kept"),
        Err(e) => log(&format!("MessageLogger: clearing kept messages is off: {e}")),
    }
    match message_actions::install(&m, slide) {
        Ok(()) => log("found Discord's own message actions: MessageClickActions can use them"),
        Err(e) => log(&format!("MessageClickActions does nothing: {e}")),
    }
    match suppress_embeds::install(&m, slide) {
        Ok(()) => log("hooked Discord's own flags request: UnsuppressEmbeds can use it both ways"),
        Err(e) => log(&format!("UnsuppressEmbeds adds nothing: {e}")),
    }
    match reply_ping::install(&m, slide) {
        Ok(()) => log("hooked starting a reply: NoReplyMention can say whether it pings"),
        Err(e) => log(&format!("NoReplyMention: replies start as Discord has them: {e}")),
    }
    match menus::install(&m, slide) {
        Ok(hooked) => log(&format!("hooked context menus for plugin items: {}", if hooked.is_empty() { "none".into() } else { hooked.join(", ") })),
        Err(e) => log(&format!("context menu items off: {e}")),
    }
    match picture_menu::install(&m, slide) {
        Ok(()) => log("hooked the media viewer's image menu: ReverseImageSearch can search images"),
        Err(e) => log(&format!("ReverseImageSearch: images have no \"Search Image\": {e}")),
    }
    match image_viewer::install(&m, slide).and_then(|()| view_icons::install(&m, slide)) {
        Ok(()) => {
            log("Discord's media viewer can be opened: ViewIcons can show pictures");
            icon_clicks::install(&m, slide);
            if let Err(e) = avatar_edit_menu::install(&m, slide) { log(&format!("ViewIcons: the profile editor's avatar menu stays as it is: {e}")); }
        }
        Err(e) => log(&format!("ViewIcons does nothing: {e}")),
    }
    match image_zoom::install(&m, slide) {
        Ok(()) => log("hooked the media viewer's picture: ImageZoom can show its lens"),
        Err(e) => log(&format!("ImageZoom does nothing: {e}")),
    }
    match emoji_menu::install(&m, slide) {
        Ok(()) => log("hooked the emoji pickers' menus: CopyEmojiMarkdown can add its item"),
        Err(e) => log(&format!("CopyEmojiMarkdown: emoji menus stay as they are: {e}")),
    }
    match builds::choose(&m) {
        Some(b) => log(&format!("Discord build: {} (Vinny's table for it)", b.name)),
        None => log("Discord build: none of Vinny's tables match; the settings pages and themes stay off"),
    }
    // Plugins' questions (FakeNitro's "Hold on!"): Discord's UI pieces, then the root's draw.
    // Neither needs the settings hooks.
    match (ui::prepare(&m, slide), question::install(&m, slide)) {
        (true, Ok(())) => log("hooked the window's root draw: plugins can ask before a message is sent"),
        (false, _) => log("questions off: Discord's UI builders differ on this build; a message a plugin would ask about isn't sent"),
        (true, Err(e)) => log(&format!("questions off: a message a plugin would ask about isn't sent: {e}")),
    }
    // FakeNitro's "Upload and Send from Drive": Discord's "too big" popup, the add and the send.
    match drive_upload::install(&m, slide) {
        Ok(()) => log("drive upload: hooked Discord's file add, its too-big popup and Enter; on only while FakeNitro runs with a Drive connected"),
        Err(e) => log(&format!("drive upload off (Discord's too-big popup stays its own): {e}")),
    }
    // Translate's Auto Translate: needs the send hook, the pane updates and the box's readers above.
    match send_wait::install(&m, slide) {
        Ok(()) => log("a message can wait for a plugin's web answer and then go (Translate's Auto Translate)"),
        Err(e) => log(&format!("Translate: a message to translate first isn't sent (Vinny can't wait with it here): {e}")),
    }
    // PlainFolderIcon: needs Discord's UI pieces, chosen above.
    match folder_icon::install(&m, slide) {
        Ok(()) => log("hooked a server folder's face: PlainFolderIcon can draw a plain folder icon"),
        Err(e) => log(&format!("PlainFolderIcon: folders keep their small server icons: {e}")),
    }
    // ReadAllNotificationsButton and ServerListIndicators.
    match server_list::install(&m, slide) {
        Ok(()) => log("hooked the server list's rows: \"Read All\" and the counters can go above the servers"),
        Err(e) => log(&format!("ReadAllNotificationsButton and ServerListIndicators: nothing above the servers: {e}")),
    }
    match folder_sidebar::install(&m, slide) {
        Ok(()) => log("hooked the server list: BetterFolders can show open folders in a second one"),
        Err(e) => log(&format!("BetterFolders: no second server list: {e}")),
    }
    match server_folders::install(&m, slide) {
        Ok(()) => log("hooked server folders: BetterFolders can open and close them"),
        Err(e) => log(&format!("BetterFolders: folders don't open or close by themselves: {e}")),
    }
    match hidden_channels::install(&m, slide) {
        Ok(()) => log("hooked the channel list: ShowHiddenChannels can list hidden channels"),
        Err(e) => log(&format!("ShowHiddenChannels: hidden channels stay hidden: {e}")),
    }
    match pin_dms::install(&m, slide) {
        Ok(()) => log("hooked the DM list: PinDMs can pin DMs in categories"),
        Err(e) => log(&format!("PinDMs: the DM list stays as it is: {e}")),
    }
    match loading_quotes::install(&m, slide) {
        Ok(()) => log("hooked the loading screen's quote: LoadingQuotes can pick it"),
        Err(e) => log(&format!("LoadingQuotes: the loading screen keeps Discord's quotes: {e}")),
    }
    match gif_provider::install(&m, slide) {
        Ok(()) => match gif_picker::install(&m, slide) {
            Ok(()) => log("hooked the GIF requests and the GIF picker: GifProviderSwitcher works"),
            Err(e) => log(&format!("GifProviderSwitcher: hooked the GIF requests, but the picker has no choice of provider: {e}")),
        },
        Err(e) => log(&format!("GifProviderSwitcher: GIFs still come from Klipy: {e}")),
    }
    match commands::install(&m, slide) {
        Ok(()) => log("hooked slash commands: plugins' commands are in Discord's \"/\" list"),
        Err(e) => log(&format!("commands: plugins add no slash commands: {e}")),
    }
    if let Err(e) = friend_invites::install(&m, slide) { log(&format!("FriendInvites: no requests can be made: {e}")); }
    match code_blocks::install(&m, slide) {
        Ok(()) => log("hooked the code blocks' highlighter: ShikiCodeblocks can colour them"),
        Err(e) => log(&format!("ShikiCodeblocks: code blocks stay as they are: {e}")),
    }
    match reveal_spoilers::install(&m, slide) {
        Ok(()) => log("hooked what opens a spoiler: RevealAllSpoilers can open them all"),
        Err(e) => log(&format!("RevealAllSpoilers: a click opens one spoiler: {e}")),
    }
    match vc_double_click::install(&m, slide) {
        Ok(()) => log("hooked the channel list's click: VoiceChatDoubleClick can ask for a second one"),
        Err(e) => log(&format!("VoiceChatDoubleClick: one click still joins: {e}")),
    }
    match no_unblock_to_jump::install(&m, slide) {
        Ok(()) => log("hooked the check before a jump: NoUnblockToJump can leave its notice out"),
        Err(e) => log(&format!("NoUnblockToJump: the notice stays: {e}")),
    }
    match gif_favorites::install(&m, slide) {
        Ok(()) => log("hooked the GIF picker's start: BetterGifPicker can open it on the favourites"),
        Err(e) => log(&format!("BetterGifPicker: the GIF picker starts on its front page: {e}")),
    }
    match narrator::install(&m) {
        Ok(()) => log("found the channels and names of a call: VcNarrator can speak"),
        Err(e) => log(&format!("VcNarrator: it stays silent: {e}")),
    }
    match emoji_search::install(&m, slide) {
        Ok(()) => log("hooked the emoji autocomplete: NoServerEmojis and FavoriteEmojiFirst can change it"),
        Err(e) => log(&format!("NoServerEmojis, FavoriteEmojiFirst: the emoji autocomplete stays as it is: {e}")),
    }
    match always_trust::install(&m, slide) {
        Ok(()) => log("hooked what a clicked link does: AlwaysTrust can leave the popups out"),
        Err(e) => log(&format!("AlwaysTrust: the popups stay: {e}")),
    }
    match open_in_app::install(&m, slide) {
        Ok(()) => log("hooked Discord's opening of links: OpenInApp can open them in their apps"),
        Err(e) => log(&format!("OpenInApp: links open in the browser: {e}")),
    }
    match gif_paste::install(&m, slide) {
        Ok(()) => log("hooked the GIF picker's picks: GifPaste can put them in the box"),
        Err(e) => log(&format!("GifPaste: a picked GIF is still sent: {e}")),
    }
    match file_names::install(&m, slide) {
        Ok(()) => {
            log("hooked sent files: AnonymiseFileNames can rename them");
            if let Err(e) = file_names::install_button(&m, slide) { log(&format!("AnonymiseFileNames: no button on waiting files: {e}")); }
        }
        Err(e) => log(&format!("AnonymiseFileNames: files keep their names: {e}")),
    }
    match call_idle::install(&m, slide) {
        Ok(()) => log("hooked the idle timers of calls: DisableCallIdle can hold them"),
        Err(e) => log(&format!("DisableCallIdle: Discord still ends idle calls: {e}")),
    }
    match char_counter::install(&m, slide) {
        Ok(()) => log("hooked the message box's counter: CharacterCounter can show its own"),
        Err(e) => log(&format!("CharacterCounter: only Discord's own counter is shown: {e}")),
    }
    match custom_idle::install(&m, slide) {
        Ok(()) => log("hooked your idle state and its timer: CustomIdle can change them"),
        Err(e) => log(&format!("CustomIdle: Discord's own 10 minutes stay: {e}")),
    }
    match jump_to_top::install(&m, slide) {
        Ok(()) => log("hooked the channel header's toolbar: JumpToTop can add its arrow"),
        Err(e) => log(&format!("JumpToTop: no arrow in the channel header: {e}")),
    }
    match call_timer::install(&m, slide) {
        Ok(()) => log("hooked the voice panel and the cards of people in voice: CallTimer can show its times"),
        Err(e) => log(&format!("CallTimer: no times are shown: {e}")),
    }
    match all_message_buttons::install(&m, slide) {
        Ok(()) => log("hooked what the hover bar may show: ShowAllMessageButtons can show all of it"),
        Err(e) => log(&format!("ShowAllMessageButtons: Shift still decides: {e}")),
    }
    match quick_reactions::install(&m, slide) {
        Ok(()) => log("hooked the hover bar's quick reactions: MoreQuickReactions can show more"),
        Err(e) => log(&format!("MoreQuickReactions: the hover bar keeps Discord's three: {e}")),
    }
    match sound_volume::install(&m, slide) {
        Ok(()) => log("hooked Discord's own sounds: NotificationVolume can make them quieter"),
        Err(e) => log(&format!("NotificationVolume: Discord's sounds stay as loud as they are: {e}")),
    }
    match stream_preview::install(&m, slide) {
        Ok(()) => log("Discord's stream previews can be asked for: BiggerStreamPreview can show them"),
        Err(e) => log(&format!("BiggerStreamPreview does nothing: {e}")),
    }
    match relative_time::install(&m, slide) {
        Ok(()) => log("hooked relative times: DontRoundMyTimestamps can round them down"),
        Err(e) => log(&format!("DontRoundMyTimestamps: times stay as they are: {e}")),
    }
    match status_shapes::install(&m, slide) {
        Ok(()) => log("hooked status shapes: ColorSighted can make them discs"),
        Err(e) => log(&format!("ColorSighted: statuses keep their shapes: {e}")),
    }
    match member_rows::install(&m, slide) {
        Ok(()) => log("hooked the names in the member list and the DM list: PlatformIndicators and AccountAge can add to them, ForceOwnerCrown can show the crown"),
        Err(e) => log(&format!("PlatformIndicators, AccountAge and ForceOwnerCrown: the member list and the DM list stay as they are: {e}")),
    }
    match platform_status::install(&m, slide) {
        Ok(()) => log("found Discord's statuses by device: PlatformIndicators can show them"),
        Err(e) => log(&format!("PlatformIndicators: shows nothing: {e}")),
    }
    match profile_badges::install(&m, slide) {
        Ok(()) => log("hooked the badges of profiles: PlatformIndicators can add to them"),
        Err(e) => log(&format!("PlatformIndicators: profiles stay as they are: {e}")),
    }
    // After the places it draws in.
    match user_voice_show::install(&m, slide) {
        Ok(Ok(())) => log("found who is in voice: UserVoiceShow can show it, in the friends list too"),
        Ok(Err(e)) => log(&format!("found who is in voice: UserVoiceShow can show it; the friends list stays as it is: {e}")),
        Err(e) => log(&format!("UserVoiceShow: shows nothing: {e}")),
    }
    role_colors::install(&m, slide);
    if let Err(e) = voice_download::install(&m, slide) { log(&format!("VoiceDownload: no icon on voice messages: {e}")); }
    match picture_in_picture::install(&m, slide) {
        Ok(()) => log("hooked videos' hover buttons and players: PictureInPicture can add its button"),
        Err(e) => log(&format!("PictureInPicture: does nothing: {e}")),
    }
    match better_role_context::install(&m, slide) {
        Ok(()) => log("hooked roles' menus: BetterRoleContext can add to them"),
        Err(e) => log(&format!("BetterRoleContext does nothing: {e}")),
    }
    match better_role_dot::install(&m, slide) {
        Ok(()) => log("hooked roles' dots and the role style: BetterRoleDot can change them"),
        Err(e) => log(&format!("BetterRoleDot does nothing: {e}")),
    }
    match one_ping::install(&m, slide) {
        Ok(()) => log("hooked what decides a message's sound and notification: OnePingPerDM can hold them back"),
        Err(e) => log(&format!("OnePingPerDM does nothing: {e}")),
    }
    match streamer_on_stream::install(&m, slide) {
        Ok(()) => log("found Discord's streamer mode switch: StreamerModeOnStream can use it"),
        Err(e) => log(&format!("StreamerModeOnStream does nothing: {e}")),
    }
    match keep_channel::install(&m, slide) {
        Ok(()) => log("found Discord's way to a channel: KeepCurrentChannel can go back to yours"),
        Err(e) => log(&format!("KeepCurrentChannel does nothing: {e}")),
    }
    match better_upload_button::install(&m, slide) {
        Ok(()) => log("hooked the message box's \"+\": BetterUploadButton can change its clicks"),
        Err(e) => log(&format!("BetterUploadButton does nothing: {e}")),
    }
    match secret_ringtone::install(&m, slide) {
        Ok(()) => log("found where Discord picks the ringtone: SecretRingToneEnabler can choose the secret ones"),
        Err(e) => log(&format!("SecretRingToneEnabler does nothing: {e}")),
    }
    match gif_alt_text::install(&m, slide) {
        Ok(()) => log("found where Discord labels a GIF: BetterGifAltText can name it"),
        Err(e) => log(&format!("BetterGifAltText does nothing: {e}")),
    }
    match better_search::install(&m, slide) {
        Ok(()) => log("hooked the message search: BetterSearch can add its filters"),
        Err(e) => log(&format!("BetterSearch does nothing: {e}")),
    }
    match no_masked_url_paste::install(&m, slide) {
        Ok(()) => log("hooked the message box's paste: NoMaskedUrlPaste can keep links plain"),
        Err(e) => log(&format!("NoMaskedUrlPaste does nothing: {e}")),
    }
    match account_panel::install(&m, slide) {
        Ok(()) => log("hooked the account panel: AccountPanelServerProfile can change its clicks"),
        Err(e) => log(&format!("AccountPanelServerProfile does nothing: {e}")),
    }
    match spotify_controls::install(&m, slide) {
        Ok(()) => log("hooked the account panel's drawing and Spotify's events: SpotifyControls can show a player"),
        Err(e) => log(&format!("SpotifyControls does nothing: {e}")),
    }
    match sort_friend_requests::install(&m, slide) {
        Ok(()) => log("hooked the friends page's Pending tab: SortFriendRequests can sort it"),
        Err(e) => log(&format!("SortFriendRequests does nothing: {e}")),
    }
    match auto_dnd::install(&m, slide) {
        Ok(()) => log("found Discord's running games and status: AutoDNDWhilePlaying can use them"),
        Err(e) => log(&format!("AutoDNDWhilePlaying does nothing: {e}")),
    }
    match ignore_activities::install(&m, slide) {
        Ok(()) => log("hooked your presence: IgnoreActivities can take activities out of it"),
        Err(e) => log(&format!("IgnoreActivities does nothing: {e}")),
    }
    match always_animate::install(&m, slide) {
        Ok(()) => log("hooked avatars, names and decorations: AlwaysAnimate can keep them moving"),
        Err(e) => log(&format!("AlwaysAnimate does nothing: {e}")),
    }
    match player_clicks::install(&m, slide) {
        Ok(()) => log("hooked where Discord looks for a web page under a click: Vinny's windows over a player keep theirs"),
        Err(e) => log(&format!("clicks on a Vinny window over an embed's player go to the player: {e}")),
    }
    match youtube_embeds::install(&m, slide) {
        Ok(()) => log("hooked the page of an embed's player: BetterYouTubeEmbeds can give it its scripts"),
        Err(e) => log(&format!("BetterYouTubeEmbeds does nothing: {e}")),
    }
    match volume_booster::install(&m, slide) {
        Ok(()) => log("hooked the volumes of people and streams: VolumeBooster can raise them past 200%"),
        Err(e) => log(&format!("VolumeBooster: volumes end at Discord's 200%: {e}")),
    }
    match voice_messages::install(&m, slide) {
        Ok(()) => log("hooked the menu of the message box's \"+\": VoiceMessages can send from it"),
        Err(e) => log(&format!("VoiceMessages does nothing: {e}")),
    }
    match super_reactions::install(&m, slide) {
        Ok(()) => log("hooked the emoji picker and super reaction effects: SuperReactionTweaks can change them"),
        Err(e) => log(&format!("SuperReactionTweaks does nothing: {e}")),
    }
    match valid_reply::install(&m, slide) {
        Ok(()) => log("hooked where a reply's original is looked up: ValidReply can fetch it"),
        Err(e) => log(&format!("ValidReply does nothing: {e}")),
    }
    match message_link_embeds::install(&m, slide) {
        Ok(()) => log("hooked where Discord prepares and draws a message's embeds: MessageLinkEmbeds can add previews"),
        Err(e) => log(&format!("MessageLinkEmbeds does nothing: {e}")),
    }
    match mention_avatars::install(&m, slide) {
        Ok(()) => log("hooked the pills of mentions: MentionAvatars can put pictures in them"),
        Err(e) => log(&format!("MentionAvatars: mentions stay as they are: {e}")),
    }
    match mention_avatars::install_chips(&m, slide) {
        Ok(()) => log("hooked the message box's mentions: MentionAvatars and RoleColorEverywhere work in it"),
        Err(e) => log(&format!("MentionAvatars, RoleColorEverywhere: the message box's mentions stay as they are: {e}")),
    }
    match petpet::install(&m, slide) {
        Ok(()) => log("found who has which picture: /petpet can take a person's"),
        Err(e) => log(&format!("petpet: only files and addresses: {e}")),
    }
    // After the shapes of a status, which it needs.
    match mobile_status::install(&m, slide) {
        Ok(()) => log("hooked who is on a phone: PlatformIndicators can show it for every status"),
        Err(e) => log(&format!("PlatformIndicators: the phone stays for people who are online: {e}")),
    }
    match no_blocked::install(&m, slide) {
        Ok(()) => log("hooked the chat's groups of blocked messages: NoBlockedMessages can hide them"),
        Err(e) => log(&format!("NoBlockedMessages: blocked messages stay as they are: {e}")),
    }
    match typing_dots::install(&m, slide) {
        Ok(()) => log("hooked the typing dots: NoTypingAnimation can hold them still"),
        Err(e) => log(&format!("NoTypingAnimation: the dots keep moving: {e}")),
    }
    match typing_list::install(&m, slide) {
        Ok(()) => log("hooked the ends of the channel list's rows: TypingIndicator can show who types"),
        Err(e) => log(&format!("TypingIndicator: the channel list stays as it is: {e}")),
    }
    match typing_tweaks::install(&m, slide) {
        Ok(()) => log("hooked the line that says who is typing: TypingTweaks can draw its names"),
        Err(e) => log(&format!("TypingTweaks: the line stays as it is: {e}")),
    }
    match member_count::install(&m, slide) {
        Ok(()) => log("hooked servers' tooltips and the member list: MemberCount can show its counts"),
        Err(e) => log(&format!("MemberCount: no counts are shown: {e}")),
    }
    match expand_roles::install(&m, slide) {
        Ok(()) => log("hooked role lists: AlwaysExpandRoles can expand them"),
        Err(e) => log(&format!("AlwaysExpandRoles: role lists stay as they are: {e}")),
    }
    match no_f1::install(&m, slide) {
        Ok(()) => log("hooked the shortcuts: NoF1 can switch F1 off"),
        Err(e) => log(&format!("NoF1: F1 still opens the help page: {e}")),
    }
    match onboarding_delay::install(&m, slide) {
        Ok(()) => log("found the onboarding cover's timer: NoOnboardingDelay can skip it"),
        Err(e) => log(&format!("NoOnboardingDelay: the cover keeps its delay: {e}")),
    }
    match pending_counts::install(&m, slide) {
        Ok(()) => log("hooked the counts of requests: NoPendingCount can hide them"),
        Err(e) => log(&format!("NoPendingCount: the counts stay: {e}")),
    }
    match who_reacted::install(&m, slide) {
        Ok(()) => log("hooked reactions: WhoReacted can show who reacted"),
        Err(e) => log(&format!("WhoReacted: reactions stay as they are: {e}")),
    }
    match who_reacted::install_cards(&m, slide) {
        Ok(()) => log("hooked the cards of forum posts: WhoReacted can show who reacted there too"),
        Err(e) => log(&format!("WhoReacted: nothing on the cards of forum posts: {e}")),
    }
    match who_reacted::install_list(&m, slide) {
        Ok(()) => log("hooked the cards of forums shown as a list, for WhoReacted"),
        Err(e) => log(&format!("WhoReacted: nothing on the cards of forums shown as a list: {e}")),
    }
    // SendTimestamps' picker: calls Discord's functions, hooks none.
    match timestamp_picker::install(&m, slide) {
        Ok(()) => log("timestamp picker: found Discord's timestamp text and the chat box's insert"),
        Err(e) => log(&format!("timestamp picker off (no button in the message bar): {e}")),
    }
    // QuickMention's button in the hover bar: calls Discord's functions, hooks none. After what it uses.
    if let Err(e) = hide_media::install(&m, slide) { log(&format!("HideMedia: nothing is hidden: {e}")); }
    match quick_mention::install(&m, slide) {
        Ok(()) => log("QuickMention: found what its button needs"),
        Err(e) => log(&format!("QuickMention: no button in the hover bar: {e}")),
    }
    if let Err(e) = jump::install(&m, slide) { log(&format!("QuickReply: it can't jump to a message: {e}")); }
    if let Err(e) = full_search_context::install(&m, slide) { log(&format!("FullSearchContext does nothing: {e}")); }
    if let Err(e) = quick_reply::install(&m, slide) { log(&format!("QuickReply: it can't end a reply or an edit: {e}")); }
    if let Err(e) = reply_timestamp::install(&m, slide) { log(&format!("ReplyTimestamp: no times: {e}")); }
    // After the cached messages and the rows, which both use.
    match show_name::install(&m, slide) {
        Ok(()) => log("hooked the names on messages: ShowMeYourName can change them"),
        Err(e) => log(&format!("ShowMeYourName: names stay as Discord has them: {e}")),
    }
    match timeout_left::install(&m, slide) {
        Ok(()) => log("hooked the timeout icon: ShowTimeoutDuration can add the time left"),
        Err(e) => log(&format!("ShowTimeoutDuration: timeout icons stay as Discord has them: {e}")),
    }
    if let Err(e) = show_hidden_things::install_timeouts(&m, slide) { log(&format!("ShowHiddenThings: timeout icons only where Discord has them: {e}")); }
    if let Err(e) = show_hidden_things::install_paused(&m, slide) { log(&format!("ShowHiddenThings: no word on paused invites: {e}")); }
    if let Err(e) = show_hidden_things::install_mod_view(&m, slide) { log(&format!("ShowHiddenThings: Mod View only where Discord has it: {e}")); }
    // After the cached messages.
    match mutual_groups::install(&m, slide) {
        Ok(()) => log("hooked the tabs of full profiles: MutualGroupDMs can add its own"),
        Err(e) => log(&format!("MutualGroupDMs: no tab in profiles: {e}")),
    }
    // PinDMs' "New Category": calls Discord's functions, hooks none.
    match category_dialog::install(&m, slide) {
        Ok(()) => log("category dialog: found Discord's text boxes and its keyboard focus"),
        Err(e) => log(&format!("category dialog off (no \"New Category\"): {e}")),
    }
    // ReviewDB: the card on profiles, the popup, and Discord's own authorize dialog.
    match review_card::install(&m, slide) {
        Ok(()) => {
            log("hooked profiles: ReviewDB can add its card");
            // Its row goes in with the same hooks.
            match dearrow::install(&m, slide) {
        Ok(()) => log("hooked embeds: Dearrow can draw other titles and thumbnails"),
        Err(e) => log(&format!("Dearrow does nothing: {e}")),
    }
    match connections::install(&m, slide) {
                Ok(()) => log("connections: found Discord's icons and addresses for ShowConnections"),
                Err(e) => log(&format!("ShowConnections: no icons on profiles: {e}")),
            }
        }
        Err(e) => log(&format!("ReviewDB, ShowConnections: nothing is added to profiles: {e}")),
    }
    match profile_themes::install(&m, slide) {
        Ok(()) => log("hooked profile themes: NoProfileThemes and FakeProfileThemes can change them"),
        Err(e) => log(&format!("NoProfileThemes, FakeProfileThemes: profiles keep their themes: {e}")),
    }
    match review_dialog::install(&m, slide) {
        Ok(()) => log("review dialog: found what it needs"),
        Err(e) => log(&format!("ReviewDB: no reviews popup: {e}")),
    }
    match raw_dialog::install(&m, slide) {
        Ok(()) => log("raw data: found how Discord writes messages, channels, servers, users, roles and profiles"),
        Err(e) => log(&format!("ViewRaw: no window and no menu items: {e}")),
    }
    // After what it reads servers, channels and users with.
    match member_permissions::install(&m, slide) {
        Ok(parts) => log(&format!("PermissionsViewer can use {}", parts.join(", "))),
        Err(e) => log(&format!("PermissionsViewer: nothing of it works: {e}")),
    }
    match server_info::install(&m, slide) {
        Ok(()) => log("server info: found what it reads"),
        Err(e) => log(&format!("ServerInfo: no window and no menu items: {e}")),
    }
    match experiments::install(&m, slide) {
        Ok(()) => log("found Discord's experiments: Experiments can open them"),
        Err(e) => log(&format!("Experiments does nothing: {e}")),
    }
    match expression_manager::install(&m, slide) {
        Ok(()) => log("found servers' emoji and stickers: ExpressionManager can clone, edit and delete them"),
        Err(e) => log(&format!("ExpressionManager does nothing: {e}")),
    }
    match add_attachments::install(&m, slide) {
        Ok(()) => log("hooked the edit box and pasting: AddAttachments can add files to a sent message"),
        Err(e) => log(&format!("AddAttachments does nothing: {e}")),
    }
    match new_guild_settings::install(&m, slide) {
        Ok(()) => log("server settings: found how Discord saves a server's notification settings"),
        Err(e) => log(&format!("NewGuildSettings: nothing is changed and no menu items: {e}")),
    }
    // After what it reads messages and profiles with.
    match name_line::install(&m, slide) {
        Ok(()) => log("hooked the name line of messages: UserMessagesPronouns, MessageLatency and others can add to it"),
        Err(e) => log(&format!("name line: UserMessagesPronouns, MessageLatency and others add nothing to names: {e}")),
    }
    match edit_users::install(&m, slide) {
        Ok(()) => log("hooked names, avatars and banners of users: EditUsers can change them on this computer"),
        Err(e) => log(&format!("EditUsers does nothing: {e}")),
    }
    match review_auth::install(&m, slide) {
        Ok(()) => log("found Discord's authorize dialog: ReviewDB can ask you to log in"),
        Err(e) => log(&format!("ReviewDB: logging in is off: {e}")),
    }
    // Which account is on screen (several can be signed in).
    match panel::install_store(&m, slide) {
        Ok(()) => log("watching which account is on screen"),
        Err(e) => log(&format!("which account is on screen isn't known: {e}")),
    }
    // Vinny's rows in Discord's settings sidebar (probe ids 14 and 15).
    match settings_menu::install(&m, slide, (14, 15), probe_hit) {
        Ok(()) => {
            log("hooked settings menu rows");
            match settings_page::install(&m, slide) {
                Ok(()) => {
                    log("hooked settings page content");
                    if let Err(e) = composer::install(&m, slide) { log(&format!("message bar button off: {e}")); }
                    if let Err(e) = panel::install(&m, slide) { log(&format!("account panel button off: {e}")); }
                    // After the panel (its boxes) and MessageLogger (which checks the same tile as it was).
                    if let Err(e) = copy_file_contents::install(&m, slide) { log(&format!("CopyFileContents: no copy button: {e}")); }
                    if let Err(e) = image_filename::install(&m, slide) { log(&format!("ImageFilename: no names over pictures: {e}")); }
                    match rpc::install(&m, slide) {
                        Ok(()) => log("rpc: found Discord's activity check; Streaming is allowed only while CustomRPC is on"),
                        Err(e) => log(&format!("rpc: Streaming off: {e}")),
                    }
                }
                Err(e) => log(&format!("settings page off: {e}")),
            }
        }
        Err(e) => log(&format!("settings menu rows off: {e}")),
    }
    if let Ok(m) = std::env::var("VINNY_PROBE_MATCH") { if m.len() >= 6 { let _ = MARKER.set(m); } }
    if let Ok(list) = std::env::var("VINNY_PROBE_ADDRS") {
        let offs: Vec<u64> = list.split(',').filter_map(|a| u64::from_str_radix(a.trim().trim_start_matches("0x"), 16).ok()).collect();
        if let Ok(mut r) = RAW.lock() { *r = offs.clone(); }
        RAW_BASE.store(m.text_base + slide, std::sync::atomic::Ordering::Relaxed);
        for (k, off) in offs.into_iter().enumerate() {
            let f = m.text_base + off;
            if let Err(e) = vinny_hook::points::hookable(&m, f) { log(&format!("raw +{off:#x} not hookable: {e}")); continue; }
            match unsafe { vinny_hook::inline::probe((f + slide) as usize, 100 + k as u64, probe_hit) } {
                Ok(h) => { std::mem::forget(h); log(&format!("hooked raw +{off:#x}")); }
                Err(e) => log(&format!("couldn't hook raw +{off:#x}: {e}")),
            }
        }
    }
    if let Err(e) = theme::install(&m, slide) { log(&format!("theme off: {e}")); }
    drop(file);
    if std::env::var_os("VINNY_PROBE").is_none() { return; }
    let _ = std::thread::Builder::new().name("vinny-probes".into()).spawn(move || {
        let mut last = vec![0u64; names.len()];
        loop {
            std::thread::sleep(std::time::Duration::from_secs(30));
            let now: Vec<u64> = names.iter().map(|(i, _)| PROBE_CALLS[*i].load(std::sync::atomic::Ordering::Relaxed)).collect();
            if now != last {
                log(&format!("probe calls: {}", names.iter().zip(&now).map(|((_, n), c)| format!("{n}={c}")).collect::<Vec<_>>().join(" ")));
                last = now;
            }
        }
    });
}

extern "C" fn on_load() {
    // Never let a panic cross into Discord: here it would end it.
    let _ = std::panic::catch_unwind(start);
}

// Runs when dyld loads the library, before Discord's main().
#[cfg(target_os = "macos")]
#[used]
#[unsafe(link_section = "__DATA,__mod_init_func")]
static ON_LOAD: extern "C" fn() = on_load;
