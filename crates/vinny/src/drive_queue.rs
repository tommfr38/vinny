//! FakeNitro's "Upload and Send from Drive": the pure half of what happens in Discord.
//! The hooks are `crates/loader/src/drive_upload.rs`; the design is
//! `vinny/Research/FakeNitro Drive Upload.md` and `vinny/Research/Drive Upload Phoenix.md`.
//!
//! - [`take_over`]: whether Vinny shows its own "too big" popup in place of Discord's.
//! - [`split`]: which refused files go to Drive and which go back to Discord's tray.
//! - [`with_links`]: the message with the links, each on its own line.
//! - [`Queue`]: the files waiting for a message, one entry per channel. Enter in that channel
//!   holds the message while any upload runs ([`AtEnter::Hold`]) and sends it with the links once
//!   they are all done ([`AtEnter::Send`]); a failed upload sends nothing ([`Event::Failed`]).
//!   A message is only ever sent to the channel its files were meant for.
//!
//! Nothing here knows a file's name or a link beyond carrying them (D15: the loader logs counts).

/// How long after Discord refused files its popup may still be the one for them.
pub const FRESH_MS: u64 = 2_000;
/// How long the popup waits for Google's first good answer before it closes anyway.
pub const FIRST_OK_MS: u64 = 5_000;
/// Files under the limit that Discord dropped with the big ones go back to its tray, read into
/// memory; above this they go to Drive too (reading more on Discord's UI thread would stall it).
pub const READD_MAX: u64 = 64 * 1024 * 1024;

/// One refused file, as Vinny copied it before Discord dropped it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused {
    pub size: u64,
    /// Whether Vinny has its bytes or its path (it can upload or re-add it).
    pub has_data: bool,
}

/// Whether Vinny shows its own popup for Discord's refusal: a "too big" refusal (error tag 0) of
/// files Vinny copied just now, at least one of them over the limit Discord names, and all of
/// those over it copied with their data. Any other refusal is Discord's to show.
pub fn take_over(tag: u8, limit: u64, files: &[Refused], age_ms: u64) -> bool {
    let mut over = files.iter().filter(|f| f.size > limit).peekable();
    tag == 0 && age_ms <= FRESH_MS && limit > 0 && over.peek().is_some() && over.all(|f| f.has_data)
}

/// Which of the refused files go to Drive and which go back into Discord's tray (by index):
/// over the limit (or too big to read back in) to Drive, the rest back, as if never refused.
/// A file whose data Vinny lacks goes nowhere.
pub fn split(files: &[Refused], limit: u64) -> (Vec<usize>, Vec<usize>) {
    let (mut drive, mut back) = (Vec::new(), Vec::new());
    for (i, f) in files.iter().enumerate() {
        if !f.has_data { continue; }
        if f.size > limit || f.size > READD_MAX { drive.push(i) } else { back.push(i) }
    }
    (drive, back)
}

/// At Enter (the send-time check, for accounts whose add skips the per-file check): which of the
/// files in Discord's tray go to Drive, by index. Only those over the limit; the rest stay in the
/// tray and go with the message as Discord sends them. A file whose data Vinny lacks goes nowhere
/// (then [`take_over`] has already left the refusal to Discord).
pub fn over_limit(files: &[Refused], limit: u64) -> Vec<usize> {
    files.iter().enumerate().filter(|(_, f)| f.has_data && f.size > limit).map(|(i, _)| i).collect()
}

/// How a message refused at Enter waits for its links: with its text (Discord put it back in the
/// box), or, the box being empty, the links go alone.
pub fn held_for(box_blank: bool) -> Held { if box_blank { Held::LinksAlone } else { Held::Message } }

/// Whether Discord finds nothing to send in `text` (only spaces, or only `@silent`).
pub fn blank(text: &str) -> bool {
    let text = text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    text.is_empty() || text == "@silent"
}

/// The message with the links after it, each on its own line as a bare URL (a lone bare media
/// link is drawn as the picture: `Research/Drive Upload Embeds.md` § 4). No text: the links alone.
pub fn with_links(text: &str, links: &[String]) -> String {
    let links = links.join("\n");
    let kept = text.trim_end_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if blank(kept) {
        // `@silent` alone stays in front, so the links still go silently.
        return if kept.trim_start().starts_with("@silent") { format!("@silent {links}") } else { links };
    }
    format!("{kept}\n{links}")
}

/// Whether `text` already ends with these links (Vinny put them in the box and Discord didn't
/// send it): they aren't added twice.
pub fn has_links(text: &str, links: &[String]) -> bool {
    !links.is_empty() && text.trim_end_matches(|c: char| c.is_whitespace() || c == '\u{feff}').ends_with(&links.join("\n"))
}

/// How one upload is going.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Up {
    Uploading { sent: u64, total: u64 },
    /// Uploaded and shared: the link that goes in the message.
    Done(String),
    /// Why not, in words for the user.
    Failed(String),
}

/// What an upload is, for the queue: its state, and a way to stop it.
pub trait Upload {
    fn state(&self) -> Up;
    fn cancel(&self);
}

/// Whether the user pressed Enter for these files, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    No,
    /// Enter with text: the message waits, its text in the box.
    Message,
    /// Enter on an empty box: the links go alone.
    LinksAlone,
}

/// One file waiting for a message.
pub struct File<U> {
    pub upload: U,
    pub size: u64,
}

/// The files waiting for the next message in one channel, and where they were added (`P`: the
/// chat pane and its window, for the loader).
pub struct Entry<U, P> {
    pub channel: u64,
    pub place: P,
    pub files: Vec<File<U>>,
    pub held: Held,
    /// Vinny tried sending the held message and couldn't (the chat shows another channel now, the
    /// window went, Discord refused): it waits for the next Enter in its channel.
    pub not_sent: bool,
    /// The resend for this entry has been started (only once per finish).
    pub resending: bool,
}

/// What Enter in a channel does with what waits for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AtEnter {
    /// Nothing waits in this channel: Discord's send, untouched.
    Nothing,
    /// An upload still runs: nothing is sent yet, the box keeps its text.
    Hold,
    /// Every upload is done: send with these links.
    Send(Vec<String>),
}

/// What the queue tells the loader when uploads end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Every upload for `channel` is done and the user had pressed Enter: send it now.
    Resend { channel: u64, held: Held },
    /// An upload for `channel` failed: nothing is sent, the entry is gone. `held`: the user had
    /// pressed Enter (their text is still in the box).
    Failed { channel: u64, why: String, held: Held },
}

/// Where the uploads of one entry stand together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Together {
    /// Bytes sent so far of the whole.
    Uploading { sent: u64, total: u64 },
    Done(Vec<String>),
    Failed(String),
}

/// The uploads of one entry together: the first failure, else all links in order, else progress.
pub fn together(states: &[Up]) -> Together {
    if let Some(why) = states.iter().find_map(|s| if let Up::Failed(w) = s { Some(w.clone()) } else { None }) {
        return Together::Failed(why);
    }
    if states.iter().all(|s| matches!(s, Up::Done(_))) {
        return Together::Done(states.iter().filter_map(|s| if let Up::Done(l) = s { Some(l.clone()) } else { None }).collect());
    }
    let (mut sent, mut total) = (0, 0);
    for s in states {
        match s {
            Up::Uploading { sent: s, total: t } => { sent += s; total += t; }
            Up::Done(_) | Up::Failed(_) => {}
        }
    }
    Together::Uploading { sent, total }
}

/// A whole percent, for the chip (0 while nothing is known).
pub fn percent(sent: u64, total: u64) -> u8 {
    if total == 0 { 0 } else { ((sent.min(total) as u128 * 100) / total as u128) as u8 }
}

/// What the chip above the chat box says about one entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    /// Uploading, `percent` done, and whether a message waits for it.
    Uploading { files: usize, percent: u8, held: bool },
    /// Done, nothing pressed yet: Enter sends the links (with any text).
    Ready { files: usize },
    /// Done, and Vinny couldn't send it: Enter in its chat sends it.
    NotSent { files: usize },
    /// Being sent now.
    Sending { files: usize },
}

/// The queue: at most one entry per channel; a second batch of files for the same channel joins
/// it (one message carries all their links, in the order they were added).
pub struct Queue<U, P> {
    pub entries: Vec<Entry<U, P>>,
}

impl<U, P> Default for Queue<U, P> {
    fn default() -> Self { Queue { entries: Vec::new() } }
}

impl<U: Upload, P> Queue<U, P> {
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }

    pub fn get(&self, channel: u64) -> Option<&Entry<U, P>> { self.entries.iter().find(|e| e.channel == channel) }

    fn get_mut(&mut self, channel: u64) -> Option<&mut Entry<U, P>> { self.entries.iter_mut().find(|e| e.channel == channel) }

    /// Files for `channel`, added from `place` (the latest place wins: it is where the user is).
    pub fn add(&mut self, channel: u64, place: P, files: Vec<File<U>>) {
        if files.is_empty() { return; }
        match self.get_mut(channel) {
            Some(e) => {
                e.files.extend(files);
                e.place = place;
                e.resending = false;
            }
            None => self.entries.push(Entry { channel, place, files, held: Held::No, not_sent: false, resending: false }),
        }
    }

    /// Enter in `channel` (or Vinny's resend there). A hold is remembered as `how`.
    pub fn at_enter(&mut self, channel: u64, how: Held) -> AtEnter {
        let Some(e) = self.get_mut(channel) else { return AtEnter::Nothing };
        let states: Vec<Up> = e.files.iter().map(|f| f.upload.state()).collect();
        match together(&states) {
            Together::Done(links) => AtEnter::Send(links),
            // The failure is told by `poll`, which drops the entry; until then, nothing goes.
            Together::Uploading { .. } | Together::Failed(_) => {
                // An empty Enter after a message was held doesn't make it lose its text.
                if !(e.held == Held::Message && how == Held::LinksAlone) { e.held = how; }
                e.not_sent = false;
                AtEnter::Hold
            }
        }
    }

    /// The user had already pressed Enter for these files (Discord refused that send for their
    /// size): the message is sent as soon as they are all done, even if they already are.
    pub fn send_when_done(&mut self, channel: u64, how: Held) {
        let Some(e) = self.get_mut(channel) else { return };
        if how == Held::No || (e.held == Held::Message && how == Held::LinksAlone) { return; }
        e.held = how;
        e.not_sent = false;
        e.resending = false;
    }

    /// The message carrying `channel`'s links went to Discord's send: the entry is done.
    pub fn sent(&mut self, channel: u64) -> Option<Entry<U, P>> {
        let i = self.entries.iter().position(|e| e.channel == channel)?;
        Some(self.entries.remove(i))
    }

    /// Vinny's resend didn't go: the entry waits for the next Enter in its channel.
    pub fn not_sent(&mut self, channel: u64) {
        if let Some(e) = self.get_mut(channel) { e.not_sent = true; e.resending = false; }
    }

    /// The user took the files off (the chip's ✕): their uploads stop and nothing waits.
    pub fn remove(&mut self, channel: u64) -> Option<Entry<U, P>> {
        let e = self.sent(channel)?;
        for f in &e.files { f.upload.cancel(); }
        Some(e)
    }

    /// Everything stops (FakeNitro switched off, Drive disconnected).
    pub fn clear(&mut self) -> usize {
        let n = self.entries.len();
        for e in self.entries.drain(..) { for f in &e.files { f.upload.cancel(); } }
        n
    }

    /// Looks at every entry: a failed upload drops its entry (and stops the others); a finished
    /// entry whose message waits is to be sent now (once).
    pub fn poll(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        let mut i = 0;
        while i < self.entries.len() {
            let e = &mut self.entries[i];
            let states: Vec<Up> = e.files.iter().map(|f| f.upload.state()).collect();
            match together(&states) {
                Together::Failed(why) => {
                    let e = self.entries.remove(i);
                    for f in &e.files { f.upload.cancel(); }
                    events.push(Event::Failed { channel: e.channel, why, held: e.held });
                    continue;
                }
                Together::Done(_) if e.held != Held::No && !e.resending && !e.not_sent => {
                    e.resending = true;
                    events.push(Event::Resend { channel: e.channel, held: e.held });
                }
                _ => {}
            }
            i += 1;
        }
        events
    }

    /// What the chip says about `channel`'s entry.
    pub fn chip(&self, channel: u64) -> Option<Chip> {
        let e = self.get(channel)?;
        let files = e.files.len();
        let states: Vec<Up> = e.files.iter().map(|f| f.upload.state()).collect();
        Some(match together(&states) {
            Together::Uploading { sent, total } => {
                let total = if total == 0 { e.files.iter().map(|f| f.size).sum() } else { total };
                Chip::Uploading { files, percent: percent(sent, total), held: e.held != Held::No }
            }
            Together::Failed(_) => Chip::Uploading { files, percent: 0, held: e.held != Held::No },
            Together::Done(_) if e.not_sent => Chip::NotSent { files },
            Together::Done(_) if e.resending => Chip::Sending { files },
            Together::Done(_) => Chip::Ready { files },
        })
    }
}

/// Where a finished upload's message may go now: only to the chat pane it was added in, still
/// alive, still showing that channel, in a window that is still there. Anything else waits for
/// the user's next Enter in that channel, so a message never goes to another channel.
pub fn may_resend(pane_found: bool, pane_channel: Option<u64>, channel: u64, window_live: bool) -> Result<(), &'static str> {
    if !window_live { return Err("its window is gone"); }
    if !pane_found { return Err("the chat it was added in is gone"); }
    if pane_channel != Some(channel) { return Err("the chat shows another channel now"); }
    Ok(())
}

/// The words of a chip.
pub fn chip_text(chip: Chip) -> String {
    let n = |files: usize| if files == 1 { "1 file".to_string() } else { format!("{files} files") };
    match chip {
        Chip::Uploading { files, percent, held: true } => format!("Uploading {} to Drive · {percent}% · your message is sent when it's done", n(files)),
        Chip::Uploading { files, percent, held: false } => format!("Uploading {} to Drive · {percent}% · press Enter to send it with your message", n(files)),
        Chip::Ready { files } => format!("{} uploaded to Drive · press Enter to send the link{}", n(files), if files == 1 { "" } else { "s" }),
        Chip::NotSent { files } => format!("{} uploaded to Drive · not sent yet: go back to that chat and press Enter", n(files)),
        Chip::Sending { files } => format!("Sending {} from Drive…", n(files)),
    }
}

/// The upsell's words, as Discord's English ones (`UPLOAD_AREA_TOO_LARGE_TITLE_V2`,
/// `UPLOAD_AREA_PREMIUM_UPSELL_BODY_V4`), with the sizes as Discord writes them.
pub fn upsell_texts(max: &str, premium: &str) -> (String, String) {
    (
        "Uh oh, this file exceeds the size limit.".to_string(),
        format!("The max file size is {max}. Upgrade to Discord Nitro to upload files up to {premium}."),
    )
}

/// A file name safe to put in a folder of Vinny's own: its last part, no separators or control
/// characters, at most 200 bytes, never empty or a dot name.
pub fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut out: String = last.chars().map(|c| if c.is_control() || c == ':' { '_' } else { c }).collect();
    if out.len() > 200 {
        let mut cut = 200;
        while !out.is_char_boundary(cut) { cut -= 1; }
        // Keep the extension (Google and Discord go by it).
        let ext = out.rsplit_once('.').map(|(_, e)| e.to_string()).filter(|e| e.len() <= 16);
        out.truncate(cut);
        if let Some(ext) = ext {
            let mut cut = 200usize.saturating_sub(ext.len() + 1);
            while !out.is_char_boundary(cut) { cut -= 1; }
            out.truncate(cut);
            out.push('.');
            out.push_str(&ext);
        }
    }
    if out.trim_matches('.').is_empty() { "file".to_string() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    #[derive(Clone)]
    struct Fake(Rc<RefCell<Up>>, Rc<Cell<bool>>);
    impl Fake {
        fn new() -> Fake { Fake(Rc::new(RefCell::new(Up::Uploading { sent: 0, total: 100 })), Rc::new(Cell::new(false))) }
        fn set(&self, up: Up) { *self.0.borrow_mut() = up; }
        fn cancelled(&self) -> bool { self.1.get() }
    }
    impl Upload for Fake {
        fn state(&self) -> Up { self.0.borrow().clone() }
        fn cancel(&self) { self.1.set(true); }
    }
    fn file(f: &Fake) -> File<Fake> { File { upload: f.clone(), size: 100 } }
    const C: u64 = 7;
    const D: u64 = 8;

    #[test]
    fn vinny_takes_over_only_a_fresh_too_big_refusal_it_has_the_files_of() {
        let big = Refused { size: 30, has_data: true };
        let small = Refused { size: 5, has_data: true };
        assert!(take_over(0, 10, &[big], 0));
        assert!(take_over(0, 10, &[small, big], FRESH_MS), "one over the limit is enough");
        assert!(!take_over(2, 10, &[big], 0), "the total-size refusal is Discord's");
        assert!(!take_over(3, 10, &[big], 0), "too many files");
        assert!(!take_over(4, 10, &[big], 0), "empty file");
        assert!(!take_over(0, 10, &[small], 0), "none over the limit: not these files' refusal");
        assert!(!take_over(0, 10, &[big], FRESH_MS + 1), "an old copy");
        assert!(!take_over(0, 10, &[], 0), "no copy");
        assert!(!take_over(0, 0, &[big], 0), "no limit known");
        assert!(!take_over(0, 10, &[Refused { size: 30, has_data: false }, big], 0), "a big one Vinny has no data for");
        assert!(take_over(0, 10, &[Refused { size: 5, has_data: false }, big], 0), "a small one without data doesn't matter");
    }

    #[test]
    fn at_enter_only_the_files_over_the_limit_go_to_drive() {
        let files = [Refused { size: 30, has_data: true }, Refused { size: 5, has_data: true }, Refused { size: 40, has_data: false }, Refused { size: READD_MAX + 1, has_data: true }];
        assert_eq!(over_limit(&files, 10), vec![0, 3], "the small one stays in Discord's tray; one without data goes nowhere");
        assert_eq!(over_limit(&files, READD_MAX + 10), Vec::<usize>::new(), "under a big limit nothing goes: no READD_MAX here, nothing is read back in");
        assert!(take_over(0, 10, &files[..2], 0) && !take_over(0, 10, &files[..3], 0), "a big one without data leaves the refusal to Discord");
        assert_eq!(held_for(false), Held::Message);
        assert_eq!(held_for(true), Held::LinksAlone);
    }

    #[test]
    fn a_message_refused_at_enter_is_sent_when_its_files_are_done() {
        let a = Fake::new();
        let mut q: Queue<Fake, ()> = Queue::default();
        q.send_when_done(C, Held::Message);
        assert!(q.is_empty(), "nothing waits: nothing to mark");
        q.add(C, (), vec![file(&a)]);
        q.send_when_done(C, Held::Message);
        assert_eq!(q.poll(), vec![], "still uploading");
        q.send_when_done(C, Held::LinksAlone);
        assert_eq!(q.get(C).unwrap().held, Held::Message, "its text isn't lost");
        a.set(Up::Done("L".into()));
        assert_eq!(q.poll(), vec![Event::Resend { channel: C, held: Held::Message }]);
        assert_eq!(q.poll(), vec![], "once");
        // Done before it was marked (Google was quick): sent all the same.
        let b = Fake::new();
        b.set(Up::Done("M".into()));
        q.add(D, (), vec![file(&b)]);
        q.send_when_done(D, Held::LinksAlone);
        assert_eq!(q.poll(), vec![Event::Resend { channel: D, held: Held::LinksAlone }]);
        // A resend that didn't go waits for Enter, until marked again.
        q.not_sent(D);
        assert_eq!(q.poll(), vec![]);
        q.send_when_done(D, Held::No);
        assert_eq!(q.poll(), vec![], "No marks nothing");
    }

    #[test]
    fn big_files_go_to_drive_and_small_ones_back() {
        let files = [Refused { size: 30, has_data: true }, Refused { size: 5, has_data: true }, Refused { size: 5, has_data: false }, Refused { size: READD_MAX + 1, has_data: true }];
        assert_eq!(split(&files, 10), (vec![0, 3], vec![1]));
        assert_eq!(split(&files, READD_MAX + 10), (vec![3], vec![0, 1]), "too big to read back in: to Drive anyway");
    }

    #[test]
    fn links_go_after_the_text_each_on_its_own_line() {
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(with_links("hi", &l(&["https://a"])), "hi\nhttps://a");
        assert_eq!(with_links("hi  \n", &l(&["https://a", "https://b"])), "hi\nhttps://a\nhttps://b");
        assert_eq!(with_links("", &l(&["https://a", "https://b"])), "https://a\nhttps://b", "no text: the links alone");
        assert_eq!(with_links(" \n\u{feff}", &l(&["https://a"])), "https://a");
        assert_eq!(with_links("@silent", &l(&["https://a"])), "@silent https://a", "still silent");
        assert_eq!(with_links("  line one\nline two", &l(&["https://a"])), "  line one\nline two\nhttps://a", "the text is kept as typed");
        assert!(blank("@silent ") && blank("") && !blank("a"));
        assert!(has_links("https://a\nhttps://b\n", &l(&["https://a", "https://b"])));
        assert!(has_links("hi\nhttps://a", &l(&["https://a"])));
        assert!(!has_links("hi", &l(&["https://a"])) && !has_links("hi", &[]));
    }

    #[test]
    fn enter_holds_while_uploading_and_sends_with_the_links_when_done() {
        let (a, b) = (Fake::new(), Fake::new());
        let mut q: Queue<Fake, ()> = Queue::default();
        assert_eq!(q.at_enter(C, Held::Message), AtEnter::Nothing, "nothing waits");
        q.add(C, (), vec![file(&a)]);
        q.add(C, (), vec![file(&b)]);
        assert_eq!(q.entries.len(), 1, "one message per channel");
        assert_eq!(q.at_enter(D, Held::Message), AtEnter::Nothing, "another channel isn't held");
        assert_eq!(q.at_enter(C, Held::Message), AtEnter::Hold);
        assert_eq!(q.get(C).unwrap().held, Held::Message);
        assert_eq!(q.at_enter(C, Held::LinksAlone), AtEnter::Hold, "an empty Enter after");
        assert_eq!(q.get(C).unwrap().held, Held::Message, "the held text still goes");
        assert!(q.poll().is_empty());
        a.set(Up::Done("https://a".into()));
        assert!(q.poll().is_empty(), "one still uploads");
        b.set(Up::Done("https://b".into()));
        assert_eq!(q.poll(), vec![Event::Resend { channel: C, held: Held::Message }]);
        assert!(q.poll().is_empty(), "once");
        assert_eq!(q.at_enter(C, Held::Message), AtEnter::Send(vec!["https://a".into(), "https://b".into()]), "in the order added");
        assert!(q.sent(C).is_some());
        assert!(q.is_empty());
        assert!(!a.cancelled() && !b.cancelled());
    }

    #[test]
    fn done_before_enter_waits_for_enter() {
        let a = Fake::new();
        let mut q: Queue<Fake, ()> = Queue::default();
        q.add(C, (), vec![file(&a)]);
        a.set(Up::Done("https://a".into()));
        assert!(q.poll().is_empty(), "nobody pressed Enter: nothing is sent by itself");
        assert_eq!(q.chip(C), Some(Chip::Ready { files: 1 }));
        assert_eq!(q.at_enter(C, Held::LinksAlone), AtEnter::Send(vec!["https://a".into()]));
    }

    #[test]
    fn a_failed_upload_sends_nothing_and_says_why() {
        let (a, b) = (Fake::new(), Fake::new());
        let mut q: Queue<Fake, ()> = Queue::default();
        q.add(C, (), vec![file(&a), file(&b)]);
        assert_eq!(q.at_enter(C, Held::Message), AtEnter::Hold);
        a.set(Up::Done("https://a".into()));
        b.set(Up::Failed("Your Drive is full.".into()));
        assert_eq!(q.at_enter(C, Held::Message), AtEnter::Hold, "never sent with a failed file");
        assert_eq!(q.poll(), vec![Event::Failed { channel: C, why: "Your Drive is full.".into(), held: Held::Message }]);
        assert!(q.is_empty(), "the entry is gone");
        assert!(a.cancelled() && b.cancelled(), "the others stop too");
        assert_eq!(q.at_enter(C, Held::Message), AtEnter::Nothing, "the next Enter is Discord's own");
    }

    #[test]
    fn a_resend_that_cant_go_waits_for_enter_in_its_channel() {
        let a = Fake::new();
        let mut q: Queue<Fake, ()> = Queue::default();
        q.add(C, (), vec![file(&a)]);
        assert_eq!(q.at_enter(C, Held::LinksAlone), AtEnter::Hold);
        a.set(Up::Done("https://a".into()));
        assert_eq!(q.poll(), vec![Event::Resend { channel: C, held: Held::LinksAlone }]);
        assert_eq!(q.chip(C), Some(Chip::Sending { files: 1 }));
        q.not_sent(C);
        assert_eq!(q.chip(C), Some(Chip::NotSent { files: 1 }));
        assert!(q.poll().is_empty(), "not tried again by itself");
        assert_eq!(q.at_enter(D, Held::Message), AtEnter::Nothing, "never in another channel");
        assert_eq!(q.at_enter(C, Held::Message), AtEnter::Send(vec!["https://a".into()]));
    }

    #[test]
    fn the_resend_goes_only_to_its_own_chat() {
        assert_eq!(may_resend(true, Some(C), C, true), Ok(()));
        assert!(may_resend(true, Some(D), C, true).is_err(), "switched channel");
        assert!(may_resend(true, None, C, true).is_err(), "unreadable");
        assert!(may_resend(false, Some(C), C, true).is_err(), "pane gone");
        assert!(may_resend(true, Some(C), C, false).is_err(), "window gone");
    }

    #[test]
    fn removing_and_clearing_stop_the_uploads() {
        let (a, b) = (Fake::new(), Fake::new());
        let mut q: Queue<Fake, ()> = Queue::default();
        q.add(C, (), vec![file(&a)]);
        q.add(D, (), vec![file(&b)]);
        assert!(q.remove(C).is_some());
        assert!(a.cancelled() && !b.cancelled());
        assert_eq!(q.clear(), 1);
        assert!(b.cancelled() && q.is_empty());
        q.add(C, (), vec![]);
        assert!(q.is_empty(), "no files, no entry");
    }

    #[test]
    fn the_chip_follows_the_uploads() {
        let (a, b) = (Fake::new(), Fake::new());
        let mut q: Queue<Fake, ()> = Queue::default();
        q.add(C, (), vec![file(&a), file(&b)]);
        a.set(Up::Uploading { sent: 50, total: 100 });
        b.set(Up::Uploading { sent: 0, total: 100 });
        assert_eq!(q.chip(C), Some(Chip::Uploading { files: 2, percent: 25, held: false }));
        q.at_enter(C, Held::Message);
        assert_eq!(q.chip(C), Some(Chip::Uploading { files: 2, percent: 25, held: true }));
        assert_eq!(q.chip(D), None);
        assert_eq!(chip_text(Chip::Ready { files: 1 }), "1 file uploaded to Drive · press Enter to send the link");
        assert_eq!(chip_text(Chip::Uploading { files: 2, percent: 7, held: true }), "Uploading 2 files to Drive · 7% · your message is sent when it's done");
        assert_eq!(percent(5, 0), 0);
        assert_eq!(percent(200, 100), 100);
        assert_eq!(percent(u64::MAX / 2, u64::MAX), 49);
    }

    #[test]
    fn together_reports_the_first_failure_then_progress() {
        assert_eq!(together(&[]), Together::Done(vec![]));
        assert_eq!(together(&[Up::Uploading { sent: 1, total: 2 }, Up::Done("l".into())]), Together::Uploading { sent: 1, total: 2 });
        assert_eq!(together(&[Up::Failed("x".into()), Up::Failed("y".into())]), Together::Failed("x".into()));
    }

    #[test]
    fn the_upsell_reads_as_discords() {
        let (title, body) = upsell_texts("10 MB", "500 MB");
        assert_eq!(title, "Uh oh, this file exceeds the size limit.");
        assert_eq!(body, "The max file size is 10 MB. Upgrade to Discord Nitro to upload files up to 500 MB.");
    }

    #[test]
    fn names_are_made_safe_for_a_folder() {
        assert_eq!(safe_name("clip.mp4"), "clip.mp4");
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("a\\b.png"), "b.png");
        assert_eq!(safe_name("a\u{0}b:c.png"), "a_b_c.png");
        assert_eq!(safe_name(".."), "file");
        assert_eq!(safe_name(""), "file");
        let long = format!("{}.mp4", "é".repeat(300));
        let s = safe_name(&long);
        assert!(s.len() <= 200 && s.ends_with(".mp4"), "{}", s.len());
    }
}
