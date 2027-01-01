//! Everything a Vinny plugin needs. The guide is in Vinny: Settings → My Plugins → VPG.
//!
//! A plugin is a WebAssembly file. Vinny hands it something (a message you are
//! sending, a command you typed) and it hands an answer back. It can't reach
//! anything else: no files, no internet, no Discord account.

use std::cell::RefCell;
use std::collections::BTreeMap;

pub mod wire;

/// What your plugin is called and what it does. Vinny shows this on the My Plugins
/// page, and only ever calls your plugin for the things you name here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub name: String,
    pub description: String,
    pub by: String,
    pub version: String,
    pub changes_sent_messages: bool,
    pub reads_new_messages: bool,
    /// (name, what it does)
    pub commands: Vec<(String, String)>,
    pub message_buttons: Vec<String>,
}

impl About {
    pub fn new(name: &str, description: &str) -> Self {
        Self { name: name.into(), description: description.into(), version: "1.0".into(), ..Self::default() }
    }
    /// Who made it.
    pub fn by(mut self, by: &str) -> Self { self.by = by.into(); self }
    pub fn version(mut self, version: &str) -> Self { self.version = version.into(); self }
    /// Vinny calls [`Plugin::before_send`] for each message you send.
    pub fn changes_sent_messages(mut self) -> Self { self.changes_sent_messages = true; self }
    /// Vinny calls [`Plugin::on_message`] for each new message, yours too.
    pub fn reads_new_messages(mut self) -> Self { self.reads_new_messages = true; self }
    /// Adds a slash command: small letters, numbers and dashes, without the slash.
    pub fn command(mut self, name: &str, description: &str) -> Self { self.commands.push((name.into(), description.into())); self }
    /// Adds a line to the menu you get by right-clicking a message.
    pub fn message_button(mut self, label: &str) -> Self { self.message_buttons.push(label.into()); self }
}

/// What happens to a message you are sending.
#[derive(Clone, Debug, PartialEq)]
pub enum Sending {
    /// It is sent as you wrote it.
    AsIs,
    /// This is sent instead.
    Change(String),
    /// Nothing is sent, and you see why.
    Stop(String),
}

/// What a slash command does.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Nothing,
    /// Shows this in the chat, to you only.
    OnlyMe(String),
    /// Sends this as your message.
    Send(String),
}

/// A message in Discord.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub text: String,
    /// Who wrote it. Empty in [`Plugin::on_button`].
    pub author: String,
    pub author_id: String,
    /// You wrote it. Always false in [`Plugin::on_button`].
    pub mine: bool,
    pub id: String,
    pub channel_id: String,
    /// Empty in a private chat.
    pub server_id: String,
}

/// Your plugin. Only `about` is needed; add the others you want.
#[allow(unused_variables)]
pub trait Plugin: Default + 'static {
    fn about() -> About;
    /// Once, when the plugin is switched on or Discord starts.
    fn started(&mut self, vinny: &mut Vinny) {}
    /// A message you are about to send.
    fn before_send(&mut self, vinny: &mut Vinny, text: &str) -> Sending { Sending::AsIs }
    /// A new message arrived.
    fn on_message(&mut self, vinny: &mut Vinny, message: &Message) {}
    /// You used one of your commands. `text` is what you typed after it.
    fn on_command(&mut self, vinny: &mut Vinny, name: &str, text: &str) -> Answer { Answer::Nothing }
    /// You clicked one of your buttons in a message's right-click menu.
    fn on_button(&mut self, vinny: &mut Vinny, label: &str, message: &Message) {}
}

/// What your plugin can ask Vinny for.
#[derive(Default)]
pub struct Vinny { now: u64, seed: u64, saved: BTreeMap<String, String>, asked: wire::Pairs }

impl Vinny {
    /// Shows a small pop-up for a few seconds.
    pub fn toast(&mut self, text: &str) { self.asked.push(("toast".into(), text.into())); }
    /// Puts text on the clipboard. Works in commands and buttons only.
    pub fn copy(&mut self, text: &str) { self.asked.push(("copy".into(), text.into())); }
    /// Remembers text under a name, also after Discord restarts.
    pub fn save(&mut self, name: &str, text: &str) {
        self.saved.insert(name.into(), text.into());
        self.asked.push((format!("save:{name}"), text.into()));
    }
    /// What you saved under that name.
    pub fn load(&self, name: &str) -> Option<String> { self.saved.get(name).cloned() }
    pub fn forget(&mut self, name: &str) {
        self.saved.remove(name);
        self.asked.push((format!("forget:{name}"), String::new()));
    }
    /// A random number from 1 up to and including `highest`.
    pub fn random(&mut self, highest: u64) -> u64 {
        // SplitMix64, from a seed Vinny gives with each call.
        self.seed = self.seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.seed;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ z >> 31) % highest.max(1) + 1
    }
    /// The time, in milliseconds since 1970.
    pub fn now_ms(&self) -> u64 { self.now }
}

/// Makes your plugin one Vinny can load. Put it once at the end of your file.
#[macro_export]
macro_rules! vinny_plugin {
    ($plugin:ty) => {
        thread_local! { static VINNY_PLUGIN: std::cell::RefCell<$crate::Running<$plugin>> = std::cell::RefCell::default(); }
        #[unsafe(no_mangle)]
        pub extern "C" fn vinny_api() -> u32 { $crate::wire::API }
        #[unsafe(no_mangle)]
        pub extern "C" fn vinny_room(len: u32) -> u32 { $crate::room(len) }
        #[unsafe(no_mangle)]
        pub extern "C" fn vinny_call() -> u64 { VINNY_PLUGIN.with_borrow_mut($crate::call) }
        #[unsafe(no_mangle)]
        pub extern "C" fn vinny_panic() -> u64 { $crate::panicked() }
    };
}

/// For [`vinny_plugin!`].
#[doc(hidden)]
#[derive(Default)]
pub struct Running<P> { plugin: P, vinny: Vinny }

thread_local! {
    static IN: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static PANIC: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Where these bytes are: the address, then the length.
fn at(bytes: &[u8]) -> u64 { (bytes.as_ptr() as u64) << 32 | bytes.len() as u64 }

#[doc(hidden)]
pub fn room(len: u32) -> u32 {
    IN.with_borrow_mut(|b| { b.clear(); b.resize(len as usize, 0); b.as_ptr() as usize as u32 })
}

#[doc(hidden)]
pub fn panicked() -> u64 { PANIC.with_borrow(|p| at(p.as_bytes())) }

#[doc(hidden)]
pub fn call<P: Plugin>(running: &mut Running<P>) -> u64 {
    std::panic::set_hook(Box::new(|info| PANIC.with_borrow_mut(|p| *p = info.to_string())));
    let asked = IN.with_borrow(|b| wire::read(b)).unwrap_or_default();
    let out = wire::write(&answer(running, &asked));
    OUT.with_borrow_mut(|b| { *b = out; at(b) })
}

/// What the plugin makes of one call from Vinny.
#[doc(hidden)]
pub fn answer<P: Plugin>(running: &mut Running<P>, asked: &wire::Pairs) -> wire::Pairs {
    let get = |key: &str| wire::get(asked, key).unwrap_or_default();
    let message = || Message {
        text: get("text").into(), author: get("author").into(), author_id: get("author-id").into(), mine: get("mine") == "yes",
        id: get("id").into(), channel_id: get("channel").into(), server_id: get("server").into(),
    };
    let Running { plugin, vinny } = running;
    vinny.now = get("now").parse().unwrap_or(0);
    vinny.seed = get("seed").parse().unwrap_or(0);
    let mut out = wire::Pairs::new();
    let mut say = |key: &str, value: String| out.push((key.into(), value));
    match get("do") {
        "about" => return wire::about(&P::about()),
        "start" => {
            vinny.saved = asked.iter().filter_map(|(k, v)| Some((k.strip_prefix("saved:")?.to_string(), v.clone()))).collect();
            plugin.started(vinny);
        }
        "send" => match plugin.before_send(vinny, get("text")) {
            Sending::AsIs => {}
            Sending::Change(text) => say("change", text),
            Sending::Stop(why) => say("stop", why),
        },
        "message" => plugin.on_message(vinny, &message()),
        "command" => match plugin.on_command(vinny, get("name"), get("text")) {
            Answer::Nothing => {}
            Answer::OnlyMe(text) => say("only-me", text),
            Answer::Send(text) => say("send", text),
        },
        "button" => plugin.on_button(vinny, get("name"), &message()),
        // From a newer Vinny: nothing to do.
        _ => {}
    }
    out.append(&mut vinny.asked);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Count(u32);
    impl Plugin for Count {
        fn about() -> About { About::new("Count", "Counts").by("Me").changes_sent_messages().command("count", "How many") }
        fn started(&mut self, v: &mut Vinny) { self.0 = v.load("n").and_then(|n| n.parse().ok()).unwrap_or(0); }
        fn before_send(&mut self, v: &mut Vinny, text: &str) -> Sending {
            self.0 += 1;
            v.save("n", &self.0.to_string());
            if text == "no" { Sending::Stop("No.".into()) } else { Sending::Change(format!("{text} #{}", self.0)) }
        }
        fn on_command(&mut self, _: &mut Vinny, name: &str, text: &str) -> Answer { Answer::OnlyMe(format!("{name} {text} {}", self.0)) }
    }

    fn pairs(all: &[(&str, &str)]) -> wire::Pairs { all.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() }

    #[test]
    fn a_plugin_answers_and_remembers() {
        let mut r = Running::<Count>::default();
        assert_eq!(wire::read_about(&answer(&mut r, &pairs(&[("do", "about")]))), Count::about());
        assert!(answer(&mut r, &pairs(&[("do", "start"), ("saved:n", "4")])).is_empty());
        assert_eq!(answer(&mut r, &pairs(&[("do", "send"), ("text", "hi")])), pairs(&[("change", "hi #5"), ("save:n", "5")]));
        assert_eq!(answer(&mut r, &pairs(&[("do", "send"), ("text", "no")]))[0], ("stop".into(), "No.".into()));
        assert_eq!(answer(&mut r, &pairs(&[("do", "command"), ("name", "count"), ("text", "x")])), pairs(&[("only-me", "count x 6")]));
        assert!(answer(&mut r, &pairs(&[("do", "something newer")])).is_empty());
    }

    #[test]
    fn random_numbers_stay_in_range() {
        let mut v = Vinny { seed: 7, ..Vinny::default() };
        let all: Vec<u64> = (0..1000).map(|_| v.random(6)).collect();
        assert!((1..=6).all(|n| all.contains(&n)) && all.iter().all(|n| (1..=6).contains(n)));
        assert_eq!(v.random(0), 1);
    }
}
