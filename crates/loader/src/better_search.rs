//! BetterSearch (port of Vencord's, by theo): ten filters for the message search that the server
//! knows and Discord's box doesn't offer. Stable 2.0.102170; `vault/Research/BetterSearch.md`.
//!
//! Discord's kinds of filter are a closed enum of twelve, so the new ones never reach it:
//! * [`PARSE`] turns the box's text into the search. It is given the text with the new filters
//!   blanked out (same length, so its places stay right), and they are added to the places the box
//!   colours. What they ask for travels in the search itself, as marked entries of its list of file
//!   names ([`MARK`]): so it is there after a page, a sort or a tab, which all copy the search.
//! * [`QUERY`] (server, channel), [`BODY`] and [`TAB`] (all private chats) write the request. They
//!   are given the search without those entries, and the parameters are written as Discord's own.
//! * [`SECTIONS`], [`ROW`], [`LABEL`] and [`PICK`] are the popup under the box: its list, how an
//!   entry looks and is read out, and what a click puts in the box.
//!
//! A text without a new filter goes through untouched. Nothing is requested here.
//! D15: no text, id or result is logged.

#![allow(unsafe_op_in_unsafe_fn)]

use std::ops::Range as Span;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use vinny_hook::inline::safe_read;

type Range = (u64, u64, u64);

/// `(&[&str], how many, _, _, _, _, &mut Vec<Place>) -> Search` (x8).
const PARSE: Range = (0xc5d6574, 0xc5d6a04, 0x1abf3737fc0629f6);
/// `(&Search, _) -> Vec<(String, String)>` (x8): the parameters of a search in a server or channel.
const QUERY: Range = (0xd19eba4, 0xd19f608, 0x91bc281191b3ea85);
/// `(&Search) -> JSON map` (x8): the body of a search in all private chats, and its one tab, which
/// `BODY` calls with the search it was given.
const BODY: Range = (0xd19e3ac, 0xd19e724, 0xecb1a33535d588a6);
const TAB: Range = (0xd19d1e0, 0xd19e3ac, 0x1198930907f4e1db);
/// `(&mode, text, its length, 5 more, and one on the stack) -> Vec<Section>` (x8): the popup's list.
const SECTIONS: Range = (0x687afbc, 0x687b54c, 0x1e8b0c1d537f0fb0);
/// `(popup, _, &entry, _, cx) -> Vec<element>` (x8): what an entry shows.
const ROW: Range = (0x7703ec, 0x7720bc, 0x066e9c7a37c3ee01);
/// `(&entry, 7 more) -> SharedString` (x8): what it is called for a screen reader.
const LABEL: Range = (0x687918c, 0x6879eec, 0x1486e119ca448512);
/// `(&entry, text, its length, 5 more, and two on the stack) -> Picked` (x8): what a click does.
const PICK: Range = (0x687c40c, 0x687c87c, 0xbbab98a54d07ed5d);
const HOOKED: [Range; 8] = [QUERY, BODY, TAB, PARSE, SECTIONS, ROW, LABEL, PICK];

/// Discord's allocator `(size, align)` and its counterpart `(ptr, size, align)`.
const ALLOC: Range = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);
const FREE: Range = (0x50630c8, 0x5063114, 0x7679fd45eb4f62b3);
/// `(&mut Vec<Place>)`: room for one more.
const GROW: Range = (0x7c2e654, 0x7c2e658, 0xfaf2176133fad2ce);
/// `(&&mut Vec<(String, String)>, key, its length, &value (moved))`: adds a parameter.
const ADD: Range = (0xd19cdd0, 0xd19ced8, 0x01768d2e7db282ce);
/// `(&mut map, &key (moved), &value (moved)) -> (index, old value)` (x8).
const INSERT: Range = (0xe9e15f0, 0xe9e1670, 0xa38785eeb81d69e1);
/// `(&Vec<String>) -> JSON` and `(&u32) -> JSON` (x8).
const STRINGS: Range = (0xe76d480, 0xe76d494, 0xaeadcc0651665945);
const NUMBER: Range = (0x8c7f550, 0x8c7f57c, 0xb926ad3da69a7075);
/// `(text, length) -> SharedString` (x8).
const SHARED: Range = (0xab8832c, 0xab883bc, 0xb770313be5f4926e);
/// `(&key String (moved), &SharedString (moved), cx) -> element`: a filter's key and what follows it.
const KEY_LINE: Range = (0x772390, 0x7725a8, 0x93ef7021594782e2);
/// `(&SharedString (moved), cx) -> element`: an entry's title.
const TITLE: Range = (0x76f3ac, 0x76f44c, 0x89a4b2cc91871072);
/// `(text, length, key, length) -> String` (x8): the text with a filter's key after it.
const WITH_KEY: Range = (0xc5cc58c, 0xc5cc61c, 0xe6fbdce7406475d7);
const CALLED: [Range; 11] = [ALLOC, FREE, GROW, ADD, INSERT, STRINGS, NUMBER, SHARED, KEY_LINE, TITLE, WITH_KEY];
/// `(text, length, places, how many) -> String` (x8): the text without unfinished filters.
const CUT: Range = (0xc5d62f4, 0xc5d6574, 0xd496e913ec5701ea);
/// Relied on, not called.
const RELIED_ON: [Range; 10] = [
    CUT,
    (0x687bdec, 0x687bf84, 0xc6aa4f96891ab82e), // running a search: is there one, then `CUT`
    (0xc5d5514, 0xc5d5584, 0x088387f0c3d3d998), // the two callers of `PARSE`: one text each
    (0xc5d5584, 0xc5d576c, 0xd1fd7b2f9182d2ea),
    (0xc5cc6fc, 0xc5cc9a8, 0x3a58d0f30f447434), // the popup's mode, from the places
    (0xd1962f4, 0xd1964d4, 0xc04fd05193941936), // the request: which of the writers for which search
    (0xd19e724, 0xd19eb08, 0x0ce661bbe9fa71f6), // the end of the body: include_nsfw
    (0x686d938, 0x686da74, 0x236e8395b0cb0c0b), // the list of filters ends with "More filters"
    (0x687ad90, 0x687aec0, 0xb5d112df1ee30fce), // the click's statistics: nothing for an entry it doesn't know
    (0x6877c48, 0x6877ca4, 0x9d860965306892de), // the list's caller
];

/// `Search`: Discord's list of ids to a user replied to and roles mentioned (both unused by its
/// box), file names; whether everyone is mentioned and age-restricted channels count (2: not said).
const SEARCH: usize = 0x148;
const REPLIED_TO: usize = 0x50 / 8;
const ROLES: usize = 0x68 / 8;
const FILES: usize = 0x110 / 8;
const EVERYONE: usize = 0x145;
const NSFW: usize = 0x147;
#[repr(C)] #[derive(Clone, Copy)] struct Search([u64; SEARCH / 8]);
impl Search {
    fn set(&mut self, at: usize, value: bool) {
        let shift = at % 8 * 8;
        self.0[at / 8] = self.0[at / 8] & !(0xff << shift) | u64::from(value) << shift;
    }
}
/// A Discord `Vec` or `String`: capacity, pointer, length. Also a `SharedString`.
type Three = [u64; 3];
#[repr(C)] struct Out3(Three);
#[repr(C)] #[derive(Clone, Copy)] struct Json([u64; 9]);
#[repr(C)] struct Inserted([u64; 10]);
/// What a click does (1: only change the text), and the text.
#[repr(C)] struct Picked([u64; 7]);
/// A filter or its value in the text, as `PARSE` reports it.
#[repr(C)] #[derive(Clone, Copy, Debug, PartialEq)] struct Place { from: u64, to: u64, kind: u8, value: bool }
/// The kind the new filters are coloured as: a file's name, the one without fixed answers.
const LIKE: u8 = 11;

/// An entry of the popup: 0x38 bytes, first what it is, then (for a filter) which.
const ENTRY: usize = 0x38;
const FILTER: u64 = 1 << 63 | 1;
const MORE: u64 = 1 << 63 | 2;
/// Discord's own filters are 0 to 3. Ours: this, the filter, and the value plus one or 0.
const OURS: u64 = 0x5642 << 16;
/// A section: its entries, a heading (first byte 0xff: none), two words more.
const SECTION: usize = 0x40;

/// Starts the entries that carry a new filter in a search's file names.
const MARK: &str = "\u{1}vinny:";

#[derive(Clone, Copy, PartialEq)]
enum Answer { YesNo, Id, Word, UpTo100 }
struct Filter { key: &'static str, query: &'static str, answer: Answer, values: &'static [&'static str] }
const YES_NO: &[&str] = &["true", "false"];
const fn filter(key: &'static str, query: &'static str, answer: Answer, values: &'static [&'static str]) -> Filter { Filter { key, query, answer, values } }
/// Vencord's, in its order.
const FILTERS: [Filter; 10] = [
    filter("includeNsfw:", "include_nsfw", Answer::YesNo, YES_NO),
    filter("repliedToMessageId:", "replied_to_message_id", Answer::Id, &[]),
    filter("repliedToUserId:", "replied_to_user_id", Answer::Id, &[]),
    filter("mentionsRoleId:", "mentions_role_id", Answer::Id, &[]),
    filter("mentionEveryone:", "mention_everyone", Answer::YesNo, YES_NO),
    filter("embedType:", "embed_type", Answer::Word, &["image", "video", "gif", "sound", "article"]),
    filter("embedProvider:", "embed_provider", Answer::Word, &[]),
    filter("commandId:", "command_id", Answer::Id, &[]),
    filter("commandName:", "command_name", Answer::Word, &[]),
    filter("slop:", "slop", Answer::UpTo100, &[]),
];

/// A new filter in the text and its value if one follows. A number that is no answer (`slop:500`) is
/// a value too, but asks for nothing (`answers`).
#[derive(Debug, PartialEq)]
struct Hit { filter: usize, key: Span<usize>, value: Option<Span<usize>>, answers: bool }
impl Hit { fn end(&self) -> usize { self.value.as_ref().map_or(self.key.end, |v| v.end) } }

/// The filter whose key starts at `at`.
fn key_at(text: &str, at: usize) -> Option<usize> {
    FILTERS.iter().position(|f| text.get(at..at + f.key.len()).is_some_and(|t| t.eq_ignore_ascii_case(f.key)))
}

/// How much of the start of `rest` answers the filter.
fn answer(kind: Answer, rest: &str) -> Option<usize> {
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let ends = !rest[digits..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
    match kind {
        Answer::YesNo => YES_NO.iter().map(|w| w.len()).zip(YES_NO).find(|(n, w)| rest.get(..*n).is_some_and(|t| t.eq_ignore_ascii_case(w))).map(|(n, _)| n),
        Answer::Word => Some(rest.find(char::is_whitespace).unwrap_or(rest.len())).filter(|n| *n != 0),
        Answer::Id => ((17..=20).contains(&digits) && ends).then_some(digits),
        Answer::UpTo100 => (ends && (digits == 1 || !rest.starts_with('0')) && rest[..digits].parse::<u32>().is_ok_and(|n| n <= 100)).then_some(digits),
    }
}

/// The new filters in `text`: at its start or after a space, and not inside "quotes".
fn hits(text: &str) -> Vec<Hit> {
    let mut found = Vec::new();
    let (mut at, mut fresh) = (0, true);
    while let Some(c) = text[at..].chars().next() {
        if let Some(filter) = fresh.then(|| key_at(text, at)).flatten() {
            let key = at..at + FILTERS[filter].key.len();
            let rest = text[key.end..].trim_start();
            let from = text.len() - rest.len();
            let answer = answer(FILTERS[filter].answer, rest);
            let number = matches!(FILTERS[filter].answer, Answer::Id | Answer::UpTo100) && rest.starts_with(|c: char| c.is_ascii_digit());
            let value = answer.or_else(|| number.then(|| rest.find(char::is_whitespace).unwrap_or(rest.len()))).map(|n| from..from + n);
            let hit = Hit { filter, key, value, answers: answer.is_some() };
            at = hit.end();
            fresh = false;
            found.push(hit);
            continue;
        }
        fresh = c.is_whitespace();
        at += match text[at + c.len_utf8()..].find('"') { Some(n) if c == '"' => n + 2, _ => c.len_utf8() };
    }
    found
}

/// `text` with those filters blanked out, as long as before.
fn blanked(text: &str, hits: &[Hit]) -> String {
    let mut bytes = text.as_bytes().to_vec();
    for h in hits { bytes[h.key.start..h.end()].fill(b' '); }
    String::from_utf8(bytes).expect("whole characters were blanked")
}

/// The filter the text ends in, where its value starts, and the values to offer for it.
fn offered(text: &str) -> Option<(usize, usize, Vec<usize>)> {
    let last = hits(text).pop()?;
    let typed = text[last.key.end..].trim_start();
    if typed.contains(char::is_whitespace) { return None; }
    let f = &FILTERS[last.filter];
    let low = typed.to_lowercase();
    // Vencord offers both of true and false whatever is typed.
    let values: Vec<_> = (0..f.values.len()).filter(|v| f.answer == Answer::YesNo || f.values[*v].starts_with(&low)).collect();
    (!values.is_empty()).then_some((last.filter, text.len() - typed.len(), values))
}

/// What the marked entries of a search ask for.
#[derive(Debug, Default, PartialEq)]
struct Extra { everyone: Option<bool>, nsfw: Option<bool>, replied_to: Vec<u64>, roles: Vec<u64>, slop: Option<u32>, words: Vec<(&'static str, Vec<String>)> }
impl Extra {
    /// Takes one entry; false if it isn't marked. A second true/false or slop replaces the first.
    fn take(&mut self, entry: &str) -> bool {
        let Some((query, value)) = entry.strip_prefix(MARK).and_then(|e| e.split_once('=')) else { return false };
        let Some(f) = FILTERS.iter().find(|f| f.query == query) else { return false };
        match f.query {
            "mention_everyone" => self.everyone = Some(value.eq_ignore_ascii_case("true")),
            "include_nsfw" => self.nsfw = Some(value.eq_ignore_ascii_case("true")),
            "replied_to_user_id" => add(&mut self.replied_to, value.parse().ok()),
            "mentions_role_id" => add(&mut self.roles, value.parse().ok()),
            "slop" => self.slop = value.parse().ok(),
            query => match self.words.iter_mut().find(|w| w.0 == query) {
                Some(w) => add(&mut w.1, Some(value.to_string())),
                None => self.words.push((query, vec![value.to_string()])),
            },
        }
        true
    }
}
fn add<T: PartialEq>(to: &mut Vec<T>, value: Option<T>) { if let Some(v) = value { if !to.contains(&v) { to.push(v); } } }

static ON: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static BASE: AtomicU64 = AtomicU64::new(0);
static ORIGINAL: [AtomicU64; HOOKED.len()] = [const { AtomicU64::new(0) }; HOOKED.len()];

pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }
fn on() -> bool { ON.load(Ordering::Relaxed) && READY.load(Ordering::Relaxed) }

/// # Safety
/// `F` must be the type of the function at `r`: one of [`HOOKED`] (then Discord's own) or [`CALLED`].
unsafe fn f<F: Copy>(r: Range) -> F {
    const { assert!(std::mem::size_of::<F>() == 8) };
    let at = match HOOKED.iter().position(|h| h.0 == r.0) {
        Some(i) => ORIGINAL[i].load(Ordering::Relaxed),
        None => BASE.load(Ordering::Relaxed) + r.0,
    };
    std::mem::transmute_copy(&at)
}

/// Vinny's part of a hook; None (a panic, or something unreadable) leaves it to the caller.
fn guarded<T>(what: impl FnOnce() -> Option<T>) -> Option<T> { catch_unwind(AssertUnwindSafe(what)).ok().flatten() }

fn words<const N: usize>(at: u64) -> Option<[u64; N]> {
    let b = safe_read(at, N * 8)?;
    Some(std::array::from_fn(|i| u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap())))
}
fn text_at(ptr: u64, len: u64) -> Option<String> {
    if len == 0 { return Some(String::new()); }
    String::from_utf8(safe_read(ptr, len as usize)?).ok()
}

/// Discord's memory with `parts` one after the other, `room` bytes in all.
unsafe fn memory(room: usize, align: u64, parts: &[(u64, usize)]) -> Option<u64> {
    let new = f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(ALLOC)(room as u64, align);
    if new == 0 { return None; }
    let mut at = new;
    for (from, len) in parts { std::ptr::copy_nonoverlapping(*from as *const u8, at as *mut u8, *len); at += *len as u64; }
    Some(new)
}
unsafe fn free(ptr: u64, size: usize, align: u64) {
    if size != 0 { f::<unsafe extern "C-unwind" fn(u64, u64, u64)>(FREE)(ptr, size as u64, align); }
}
unsafe fn string(text: &str) -> Option<Three> {
    if text.is_empty() { return Some([0, 1, 0]); }
    Some([text.len() as u64, memory(text.len(), 1, &[(text.as_ptr() as u64, text.len())])?, text.len() as u64])
}
unsafe fn shared(text: &str) -> Three { f::<unsafe extern "C-unwind" fn(*const u8, usize) -> Out3>(SHARED)(text.as_ptr(), text.len()).0 }

// The search.

type Parse = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, *mut Three) -> Search;
unsafe extern "C-unwind" fn parse(texts: u64, count: u64, a: u64, b: u64, c: u64, d: u64, places: *mut Three) -> Search {
    let ours = if on() && count == 1 {
        guarded(|| {
            let [ptr, len] = words(texts)?;
            let text = text_at(ptr, len)?;
            let hits = hits(&text);
            (!hits.is_empty()).then(|| (blanked(&text, &hits), text, hits))
        })
    } else { None };
    let original = f::<Parse>(PARSE);
    let Some((blank, text, hits)) = ours else { return original(texts, count, a, b, c, d, places) };
    let given = [blank.as_ptr() as u64, blank.len() as u64];
    let mut search = original(given.as_ptr() as u64, 1, a, b, c, d, places);
    let _ = guarded(|| { carry(&mut search, &text, &hits)?; show(places, &hits); Some(()) });
    search
}

/// Puts what the filters ask for into the search's file names.
unsafe fn carry(search: &mut Search, text: &str, hits: &[Hit]) -> Option<()> {
    let entries: Vec<String> = hits.iter().filter(|h| h.answers).filter_map(|h| Some(format!("{MARK}{}={}", FILTERS[h.filter].query, &text[h.value.clone()?]))).collect();
    if entries.is_empty() { return Some(()); }
    let new: Vec<Three> = entries.iter().map(|e| string(e)).collect::<Option<_>>()?;
    let [cap, ptr, len] = [search.0[FILES], search.0[FILES + 1], search.0[FILES + 2]];
    let (old, more) = (len as usize * 24, new.len() * 24);
    let all = memory(old + more, 8, &[(ptr, old), (new.as_ptr() as u64, more)])?;
    free(ptr, cap as usize * 24, 8);
    let len = len + new.len() as u64;
    search.0[FILES..FILES + 3].copy_from_slice(&[len, all, len]);
    Some(())
}

/// Where the filters are. When a search is run, Discord cuts every key without a value place out of
/// the text ([`CUT`]) and reads the rest again: a number left without its place would become a word.
fn places_of(hits: &[Hit]) -> Vec<Place> {
    let place = |span: &Span<usize>, value| Place { from: span.start as u64, to: span.end as u64, kind: LIKE, value };
    hits.iter().flat_map(|h| [Some(place(&h.key, false)), h.value.as_ref().map(|v| place(v, true))]).flatten().collect()
}

/// Adds the filters to the places the box colours, in the order of the text.
unsafe fn show(places: *mut Three, hits: &[Hit]) {
    for place in places_of(hits) {
        if (*places)[2] == (*places)[0] { f::<unsafe extern "C-unwind" fn(*mut Three)>(GROW)(places); }
        let [_, ptr, len] = *places;
        (ptr as *mut Place).add(len as usize).write(place);
        (*places)[2] += 1;
    }
    let [_, ptr, len] = *places;
    std::slice::from_raw_parts_mut(ptr as *mut Place, len as usize).sort_by_key(|p| p.from);
}

// The request.

/// What the marked entries ask for, and the search's other file names. None without any.
fn extra(search: &Search) -> Option<(Extra, Vec<Three>)> {
    let [_, ptr, len] = [search.0[FILES], search.0[FILES + 1], search.0[FILES + 2]];
    let (mut extra, mut rest, mut any) = (Extra::default(), Vec::new(), false);
    for i in 0..len {
        let name: Three = words(ptr + i * 24)?;
        if text_at(name[1], name[2]).is_some_and(|t| extra.take(&t)) { any = true } else { rest.push(name) }
    }
    any.then_some((extra, rest))
}

/// The search as Discord would have it with those filters: borrows from `extra` and `rest`, and like
/// `search` it is only read.
fn plain(search: &Search, extra: &Extra, rest: &[Three]) -> Search {
    let mut s = *search;
    let vec = |len: usize, ptr: u64| [len as u64, ptr, len as u64];
    s.0[FILES..FILES + 3].copy_from_slice(&vec(rest.len(), rest.as_ptr() as u64));
    // Discord's box never fills these two.
    if !extra.replied_to.is_empty() { s.0[REPLIED_TO..REPLIED_TO + 3].copy_from_slice(&vec(extra.replied_to.len(), extra.replied_to.as_ptr() as u64)); }
    if !extra.roles.is_empty() { s.0[ROLES..ROLES + 3].copy_from_slice(&vec(extra.roles.len(), extra.roles.as_ptr() as u64)); }
    if let Some(v) = extra.everyone { s.set(EVERYONE, v); }
    if let Some(v) = extra.nsfw { s.set(NSFW, v); }
    s
}

type Query = unsafe extern "C-unwind" fn(*const Search, u64) -> Out3;
unsafe extern "C-unwind" fn query(search: *const Search, a: u64) -> Out3 {
    let original = f::<Query>(QUERY);
    let Some((more, rest)) = guarded(|| extra(&*search)) else { return original(search, a) };
    let mut out = original(&plain(&*search, &more, &rest), a);
    let _ = guarded(|| {
        let sink = &mut out.0 as *mut Three;
        let add = f::<unsafe extern "C-unwind" fn(*const *mut Three, *const u8, usize, *const Three) -> u64>(ADD);
        let slop = more.slop.map(|n| ("slop", vec![n.to_string()]));
        for (key, values) in more.words.iter().chain(&slop) {
            for value in values { add(&sink, key.as_ptr(), key.len(), &string(value)?); }
        }
        Some(())
    });
    out
}

type Writes = unsafe extern "C-unwind" fn(*const Search) -> Json;
unsafe extern "C-unwind" fn body(search: *const Search) -> Json {
    let original = f::<Writes>(BODY);
    // Only what the body itself holds: the marked entries stay for `tab`, which it calls.
    match guarded(|| extra(&*search)?.0.nsfw) {
        Some(nsfw) => { let mut s = *search; s.set(NSFW, nsfw); original(&s) }
        None => original(search),
    }
}
unsafe extern "C-unwind" fn tab(search: *const Search) -> Json {
    let original = f::<Writes>(TAB);
    let Some((more, rest)) = guarded(|| extra(&*search)) else { return original(search) };
    let mut out = original(&plain(&*search, &more, &rest));
    let _ = guarded(|| {
        // Discord's map counts its entries twice; if the two differ this isn't one: leave it alone.
        if out.0[2] != out.0[6] || out.0[0] < out.0[2] { return None; }
        let mut insert = |key: &str, value: Json| {
            // Discord's "couldn't be written".
            if value.0[0] == u64::MAX { return None; }
            // The key is new, so there is no old value to drop.
            f::<unsafe extern "C-unwind" fn(*mut Json, *const Three, *const Json) -> Inserted>(INSERT)(&mut out, &string(key)?, &value);
            Some(())
        };
        for (key, values) in &more.words {
            let list: Vec<Three> = values.iter().map(|v| [v.len() as u64, v.as_ptr() as u64, v.len() as u64]).collect();
            let list: Three = [list.len() as u64, list.as_ptr() as u64, list.len() as u64];
            insert(key, f::<unsafe extern "C-unwind" fn(*const Three) -> Json>(STRINGS)(&list))?;
        }
        if let Some(n) = more.slop { insert("slop", f::<unsafe extern "C-unwind" fn(*const u32) -> Json>(NUMBER)(&n))?; }
        Some(())
    });
    out
}

// The popup.

fn entry(filter: usize, value: Option<usize>) -> [u64; ENTRY / 8] {
    [FILTER, OURS | (filter as u64) << 8 | value.map_or(0, |v| v as u64 + 1), 0, 0, 0, 0, 0]
}
/// Which of ours an entry is.
fn ours([what, which]: [u64; 2]) -> Option<(&'static Filter, Option<&'static str>)> {
    if what != FILTER || which & !0xffff != OURS { return None; }
    let f = FILTERS.get((which >> 8 & 0xff) as usize)?;
    match which & 0xff { 0 => Some((f, None)), v => Some((f, Some(f.values.get(v as usize - 1)?))) }
}

type Sections = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64, u64) -> Out3;
#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn sections(mode: u64, text: u64, len: u64, a: u64, b: u64, c: u64, d: u64, e: u64, g: u64) -> Out3 {
    if on() {
        if let Some(list) = guarded(|| values(&text_at(text, len)?)) { return Out3(list); }
    }
    let out = f::<Sections>(SECTIONS)(mode, text, len, a, b, c, d, e, g);
    if on() { let _ = guarded(|| filters(&out.0)); }
    out
}

/// One section without a heading, with the values for the filter the text ends in.
unsafe fn values(text: &str) -> Option<Three> {
    let (filter, _, values) = offered(text)?;
    let entries: Vec<_> = values.iter().map(|v| entry(filter, Some(*v))).collect();
    let (n, size) = (entries.len() as u64, entries.len() * ENTRY);
    let section = [n, memory(size, 8, &[(entries.as_ptr() as u64, size)])?, n, 0xff, 0, 0, 0, 0];
    Some([1, memory(SECTION, 8, &[(section.as_ptr() as u64, SECTION)])?, 1])
}

/// Adds the new filters to Discord's list of filters, before its last entry, "More filters".
unsafe fn filters(list: &Three) -> Option<()> {
    for i in 0..list[2] {
        let section = list[1] + i * SECTION as u64;
        let [cap, ptr, len] = words(section)?;
        let Some(last) = len.checked_sub(1) else { continue };
        let last = last as usize * ENTRY;
        if words(ptr + last as u64)? != [MORE] { continue; }
        let new: Vec<_> = (0..FILTERS.len()).map(|f| entry(f, None)).collect();
        let more = new.len() * ENTRY;
        let all = memory(last + more + ENTRY, 8, &[(ptr, last), (new.as_ptr() as u64, more), (ptr + last as u64, ENTRY)])?;
        free(ptr, cap as usize * ENTRY, 8);
        let len = len + new.len() as u64;
        (section as *mut Three).write([len, all, len]);
    }
    Some(())
}

type Row = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64) -> Out3;
unsafe extern "C-unwind" fn row(popup: u64, a: u64, entry: u64, b: u64, cx: u64) -> Out3 {
    let Some((filter, value)) = guarded(|| ours(words(entry)?)) else { return f::<Row>(ROW)(popup, a, entry, b, cx) };
    // Never Discord's for one of ours: it would look for a fifth filter and panic.
    Out3(guarded(|| {
        let element = match value {
            None => f::<unsafe extern "C-unwind" fn(*const Three, *const Three, u64) -> u64>(KEY_LINE)(&string(filter.key)?, &shared(""), cx),
            Some(v) => f::<unsafe extern "C-unwind" fn(*const Three, u64) -> u64>(TITLE)(&shared(v), cx),
        };
        Some([1, memory(8, 8, &[(&element as *const u64 as u64, 8)])?, 1])
    }).unwrap_or([0, 8, 0]))
}

type Label = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64) -> Out3;
#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn label(entry: u64, a: u64, b: u64, c: u64, d: u64, e: u64, g: u64, h: u64) -> Out3 {
    match guarded(|| ours(words(entry)?)) {
        Some((filter, value)) => Out3(shared(value.unwrap_or(filter.key))),
        None => f::<Label>(LABEL)(entry, a, b, c, d, e, g, h),
    }
}

type Pick = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64, u64, u64) -> Picked;
#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn pick(entry: u64, text: u64, len: u64, a: u64, b: u64, c: u64, d: u64, e: u64, g: u64, h: u64) -> Picked {
    let Some((filter, value)) = guarded(|| ours(words(entry)?)) else { return f::<Pick>(PICK)(entry, text, len, a, b, c, d, e, g, h) };
    let new = guarded(|| match value {
        None => Some(f::<unsafe extern "C-unwind" fn(u64, u64, *const u8, usize) -> Out3>(WITH_KEY)(text, len, filter.key.as_ptr(), filter.key.len()).0),
        Some(v) => { let text = text_at(text, len)?; let (_, from, _) = offered(&text)?; string(&format!("{}{v} ", &text[..from])) }
    });
    // Without a text: Discord's own "nothing to do".
    match new { Some([cap, ptr, len]) => Picked([1, cap, ptr, len, 0, 0, 0]), None => Picked([u64::MAX, 0, 0, 0, 0, 0, 0]) }
}

fn guards() -> impl Iterator<Item = Range> { HOOKED.into_iter().chain(CALLED).chain(RELIED_ON) }

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    if let Some(range) = guards().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
    }
    HOOKED.iter().try_for_each(|r| vinny_hook::points::hookable(m, m.text_base + r.0).map(|_| ()))
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    let base = m.text_base + slide;
    BASE.store(base, Ordering::Relaxed);
    // In `HOOKED`'s order: the writers first, so that a marked entry can never go out.
    let with = [query as *const () as usize, body as *const () as usize, tab as *const () as usize, parse as *const () as usize,
        sections as *const () as usize, row as *const () as usize, label as *const () as usize, pick as *const () as usize];
    for (i, (r, with)) in HOOKED.iter().zip(with).enumerate() {
        let hook = unsafe { vinny_hook::inline::install((base + r.0) as usize, with)? };
        ORIGINAL[i].store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    READY.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<(&'static str, Option<&str>)> { hits(text).into_iter().map(|h| (FILTERS[h.filter].query, h.value.filter(|_| h.answers).map(|v| &text[v]))).collect() }

    #[test]
    fn a_text_without_a_new_filter_has_none() {
        for text in ["", " ", "hello", "from:me has:link hello", "slop", "xslop:3", "fileName:slop:3", "\"a slop:3 b\"", "é slo", "https://slop:3"] { assert_eq!(found(text), [], "{text}"); }
    }

    #[test]
    fn the_filters_and_their_answers() {
        assert_eq!(found("a includeNsfw:true b"), [("include_nsfw", Some("true"))]);
        assert_eq!(found("INCLUDENSFW: False"), [("include_nsfw", Some("False"))]);
        assert_eq!(found("mentionEveryone:maybe"), [("mention_everyone", None)]);
        assert_eq!(found("repliedToUserId:12345678901234567 é"), [("replied_to_user_id", Some("12345678901234567"))]);
        for bad in ["1234567890123456", "123456789012345678901", "12345678901234567x"] { assert_eq!(found(&format!("commandId:{bad}")), [("command_id", None)]); }
        for (text, value) in [("0", Some("0")), ("7", Some("7")), ("100", Some("100")), ("101", None), ("05", None), ("5a", None), ("", None), ("-1", None)] { assert_eq!(found(&format!("slop:{text}")), [("slop", value)], "{text}"); }
        assert_eq!(found("embedType:image from:me commandName:ping slop:3"), [("embed_type", Some("image")), ("command_name", Some("ping")), ("slop", Some("3"))]);
        assert_eq!(found("one \" slop:3"), [("slop", Some("3"))], "a quote that never closes");
    }

    #[test]
    fn blanking_keeps_every_place() {
        let text = "é from:me embedProvider:yöu slop:x end";
        let blank = blanked(text, &hits(text));
        assert_eq!(blank.len(), text.len());
        assert_eq!(blank.split_whitespace().collect::<Vec<_>>(), ["é", "from:me", "x", "end"]);
        assert_eq!(blank.find("end"), text.find("end"));
        for (text, left) in [("a slop:500 b", "a b"), ("repliedToUserId: 12é b", "b"), ("slop: hello", "hello"), ("slop:7 7", "7"), ("mentionEveryone:1", "1")] {
            assert_eq!(blanked(text, &hits(text)).split_whitespace().collect::<Vec<_>>().join(" "), left, "{text}");
        }
    }

    /// What Discord makes of the text when the search is run ([`CUT`]), and the words left of that.
    fn run(text: &str) -> String {
        let places = places_of(&hits(text));
        let mut cut = text.to_string();
        for (i, p) in places.iter().enumerate().rev() {
            if !p.value && !places.get(i + 1).is_some_and(|n| n.value) { cut.replace_range(p.from as usize..p.to as usize, ""); }
        }
        blanked(&cut, &hits(&cut)).split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_number_that_is_no_answer_is_not_searched_for() {
        for (text, words) in [("apple slop:500", "apple"), ("apple repliedToUserId:12", "apple"), ("commandId: 5x apple slop:101 pie", "apple pie"), ("apple slop:5", "apple"),
            ("slop:500", ""), ("apple slop:", "apple"), ("apple slop: pie", "apple pie"), ("a embedType:gif slop:500 b slop:2", "a b")] { assert_eq!(run(text), words, "{text}"); }
        assert!(hits("slop:500 repliedToUserId:12").iter().all(|h| h.value.is_some() && !h.answers), "nothing is asked for");
    }

    #[test]
    fn the_values_offered() {
        let names = |t: &str| offered(t).map(|(f, from, v)| (from, v.into_iter().map(|v| FILTERS[f].values[v]).collect::<Vec<_>>()));
        assert_eq!(names("a includeNsfw:"), Some((14, vec!["true", "false"])));
        assert_eq!(names("includeNsfw: t"), Some((13, vec!["true", "false"])));
        assert_eq!(names("embedType:"), Some((10, vec!["image", "video", "gif", "sound", "article"])));
        assert_eq!(names("embedType:V"), Some((10, vec!["video"])));
        for none in ["", "embedType:x", "embedType:image ", "slop:", "includeNsfw:true hi", "from:"] { assert_eq!(names(none), None, "{none}"); }
    }

    #[test]
    fn what_a_search_carries_is_taken_out_again() {
        let mut e = Extra::default();
        for entry in ["include_nsfw=true", "mention_everyone=false", "replied_to_user_id=12345678901234567", "mentions_role_id=12345678901234568", "embed_type=image", "embed_type=gif", "embed_type=gif", "command_name=a=b", "slop=2", "slop=9"] {
            assert!(e.take(&format!("{MARK}{entry}")), "{entry}");
        }
        assert!(!e.take("photo.png") && !e.take("include_nsfw=true") && !e.take(&format!("{MARK}other=1")));
        assert_eq!(e, Extra { nsfw: Some(true), everyone: Some(false), replied_to: vec![12345678901234567], roles: vec![12345678901234568], slop: Some(9),
            words: vec![("embed_type", vec!["image".into(), "gif".into()]), ("command_name", vec!["a=b".into()])] });
    }

    #[test]
    fn the_search_without_the_marks_is_as_discord_would_have_it() {
        let names = ["photo.png".to_string(), format!("{MARK}mention_everyone=true"), format!("{MARK}replied_to_user_id=12345678901234567")];
        let list: Vec<Three> = names.iter().map(|n| [n.len() as u64, n.as_ptr() as u64, n.len() as u64]).collect();
        let mut s = Search([7; SEARCH / 8]);
        s.0[FILES..FILES + 3].copy_from_slice(&[1, list.as_ptr() as u64, 1]);
        assert!(extra(&s).is_none(), "nothing marked: Discord's own search is used");
        s.0[FILES + 2] = 3;
        let (e, rest) = extra(&s).unwrap();
        let p = plain(&s, &e, &rest);
        assert_eq!((rest.len(), p.0[FILES + 2], p.0[REPLIED_TO + 2]), (1, 1, 1));
        assert_eq!(p.0[EVERYONE / 8].to_le_bytes()[EVERYONE % 8], 1);
        let same = |i: &usize| ![FILES, FILES + 1, FILES + 2, REPLIED_TO, REPLIED_TO + 1, REPLIED_TO + 2, EVERYONE / 8].contains(i);
        assert!((0..SEARCH / 8).filter(same).all(|i| p.0[i] == s.0[i]));
    }

    #[test]
    fn a_no_and_a_role_reach_discords_own_fields() {
        for (value, byte) in [("false", 0), ("true", 1)] {
            let mut e = Extra::default();
            for entry in [format!("mention_everyone={value}"), format!("include_nsfw={value}"), "mentions_role_id=12345678901234567".into()] { assert!(e.take(&format!("{MARK}{entry}"))); }
            let mut s = Search([0; SEARCH / 8]);
            // Not said, and the byte between them (the sort) stays.
            s.0[EVERYONE / 8] = u64::from_le_bytes([9, 9, 9, 9, 9, 2, 1, 2]);
            let p = plain(&s, &e, &[]);
            assert_eq!(p.0[EVERYONE / 8].to_le_bytes(), [9, 9, 9, 9, 9, byte, 1, byte]);
            assert_eq!((p.0[ROLES + 2], unsafe { *(p.0[ROLES + 1] as *const u64) }), (1, 12345678901234567));
            assert_eq!(p.0[REPLIED_TO + 2], 0);
        }
    }

    #[test]
    fn entries_say_which_filter_they_are() {
        for (i, f) in FILTERS.iter().enumerate() {
            let e = entry(i, None);
            assert!(ours([e[0], e[1]]).is_some_and(|(g, v)| g.key == f.key && v.is_none()));
            for (v, name) in f.values.iter().enumerate() { let e = entry(i, Some(v)); assert_eq!(ours([e[0], e[1]]).unwrap().1, Some(*name)); }
        }
        for own in [[FILTER, 0], [FILTER, 3], [MORE, OURS], [FILTER, OURS | 0xff00], [FILTER, OURS | 9], [1 << 63 | 4, OURS], [0, OURS]] { assert!(ours(own).is_none()); }
        assert_eq!((std::mem::size_of::<Place>(), std::mem::offset_of!(Place, value)), (24, 0x11));
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        let wrong: Vec<_> = guards().filter_map(|r| { let h = crate::settings_menu::section_hash(&m, r)?; (h != r.2).then(|| format!("({:#x}, {:#x}, {h:#018x})", r.0, r.1)) }).collect();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        check(&m).unwrap();
    }
}
