//! The My Plugins page: the warning, your plugins, and the Vinny Plugin Guide.

use super::*;
use crate::my_plugins::{self as mine, Row, MOST};

pub(super) const AGREE: u64 = 0x300;
const ADD: u64 = 0x301;
const GUIDE: u64 = 0x302;
const GUIDE_BACK: u64 = 0x303;
const STARTER: u64 = 0x304;
const KEEP_IT: u64 = 0x305;
const REPLACE: u64 = 0x306;
const DONT_REPLACE: u64 = 0x307;
/// The guide's nth piece of code is copied.
const COPY: u64 = 0x310;
const COPIES: u64 = 0x30;
/// The nth plugin's switch and buttons.
const SWITCH: u64 = 0x340;
const REMOVE: u64 = 0x380;
const REMOVE_YES: u64 = 0x3c0;
pub(super) const END: u64 = 0x400;
const _: () = assert!(MOST == 0x40);

static GUIDE_OPEN: AtomicBool = AtomicBool::new(false);
/// The plugin whose Remove was pressed, until you confirm.
static REMOVING: Mutex<Option<String>> = Mutex::new(None);
fn removing() -> std::sync::MutexGuard<'static, Option<String>> { REMOVING.lock().unwrap_or_else(|e| e.into_inner()) }

const AGREEMENT: &str = "I understand the risks and want to continue";
const CODE: ui::Color = ui::Color(0.0, 0.0, 0.0, 0.35);

pub(super) fn action(action: u64) -> bool {
    if !(AGREE..END).contains(&action) { return false; }
    let asked = removing().take();
    match action {
        AGREE => { mine::agree(); crate::log("settings: the warning about community plugins was accepted"); }
        ADD => mine::choose(),
        GUIDE => GUIDE_OPEN.store(true, Ordering::Relaxed),
        GUIDE_BACK => GUIDE_OPEN.store(false, Ordering::Relaxed),
        STARTER => make_starter(),
        KEEP_IT => {}
        REPLACE | DONT_REPLACE => mine::replace_it(action == REPLACE),
        COPY.. if action < COPY + COPIES => if let Some(code) = codes().nth((action - COPY) as usize) {
            native::effects(vec![vinny::core::Effect::Copy(code.into()), vinny::core::Effect::Toast("Copied!".into())]);
        },
        SWITCH..REMOVE => mine::toggle((action - SWITCH) as usize),
        REMOVE..REMOVE_YES => *removing() = mine::shown().1.get((action - REMOVE) as usize).map(|r| r.id.clone()),
        // Only the one that was asked about, wherever it is by now.
        REMOVE_YES.. => if let Some(id) = asked { mine::remove(&id); },
        _ => {}
    }
    true
}

fn make_starter() {
    std::thread::spawn(|| match std::env::var_os("HOME").ok_or_else(|| "no home folder".to_string()).and_then(|h| mine::starter(h.as_ref())) {
        Ok(folder) => {
            native::effects(vec![vinny::core::Effect::Toast("Your starter plugin is in the folder Vinny Plugins".into())]);
            open_outside(folder.as_os_str());
        }
        Err(e) => crate::notifications::plugin("Couldn't make the starter plugin".into(), Some(e), None),
    });
}

pub(super) unsafe fn page() -> Element {
    let (agreed, rows, news, busy) = mine::shown();
    if !agreed { return warning(); }
    if GUIDE_OPEN.load(Ordering::Relaxed) { return guide(); }
    let mut page = ui::column(16.0);

    let mut intro = card(OUTLINE);
    title_sized(&mut intro, "My Plugins", 20.0);
    ui::add_text(&mut intro, "Plugins made by you, a friend or anybody else. Each is one file that ends in .wasm, and only you have it.");
    row(&mut intro, |r| if busy { ui::add_text(r, "Choose a plugin file…") } else { ui::add_button(r, ui::button("vinny-mine-add", "Add a plugin", ADD)) });
    if let Some((news, wrong)) = news {
        let mut line = ui::div();
        if wrong { ui::style(&mut line).text_color(RED); }
        ui::add_text(&mut line, keep(&news));
        ui::add_div(&mut intro, line);
    }
    if let Some(new) = mine::waiting() {
        let mut ask = card(RED);
        ui::style(&mut ask).background(RED_DARK);
        heading(&mut ask, keep(&format!("Replace {}?", new.name)));
        ui::add_text(&mut ask, "You already have a plugin with this name. The new one takes its place and gets what it had saved. This is what the new one does:");
        for line in abilities(&new) { ui::add_text(&mut ask, keep(&format!("•  {line}"))); }
        row(&mut ask, |r| {
            ui::add_button(r, ui::danger(ui::button("vinny-mine-replace", "Replace it", REPLACE)));
            ui::add_button(r, ui::secondary(ui::button("vinny-mine-dont", "Keep the one I have", DONT_REPLACE)));
        });
        ui::add_div(&mut intro, ask);
    }
    ui::add_div(&mut page, intro);

    let mut vpg = card(OUTLINE);
    ui::style(&mut vpg).flex_row().center().gap(16.0);
    ui::add_div(&mut vpg, logo());
    let mut words = ui::column(8.0);
    ui::style(&mut words).width_fraction(1.0);
    heading(&mut words, "Vinny Plugin Guide");
    ui::add_text(&mut words, "Make your own plugin, step by step. You don't need to have programmed before.");
    row(&mut words, |r| ui::add_button(r, ui::button("vinny-mine-guide", "Open the guide", GUIDE)));
    ui::add_div(&mut vpg, words);
    ui::add_div(&mut page, vpg);

    heading(&mut page, "Your Plugins");
    if rows.is_empty() { note(&mut page, "You have none yet. Add one, or make one with the guide."); }
    let asked = removing().clone();
    for (n, r) in rows.iter().enumerate().take(MOST) { ui::add_div(&mut page, plugin(n as u64, r, asked.as_ref() == Some(&r.id))); }
    ui::finish(page)
}

/// Things next to each other, as wide as they are.
unsafe fn row(parent: &mut ui::Div, fill: impl FnOnce(&mut ui::Div)) {
    let mut row = ui::div();
    ui::style(&mut row).flex_row().center().gap(8.0);
    fill(&mut row);
    ui::add_div(parent, row);
}

unsafe fn warning() -> Element {
    let mut page = ui::column(16.0);
    let mut card = card(RED);
    ui::style(&mut card).background(RED_DARK).gap(12.0);
    title_sized(&mut card, "Plugins from other people can be dangerous", 20.0);
    for line in [
        "These plugins don't come from Vinny, and nobody has checked them for you.",
        "A plugin can read and change the messages you send, and read new messages as they arrive. Its card tells you whether it does.",
        "Vinny keeps every plugin in a closed box, away from your files, your Discord login and the internet. It can still change your words into something you didn't mean.",
        "Only add plugins from people you trust. You use them at your own risk.",
    ] { ui::add_text(&mut card, line); }
    row(&mut card, |r| ui::add_button(r, ui::danger(ui::button("vinny-mine-agree", AGREEMENT, AGREE))));
    ui::add_div(&mut page, card);
    ui::finish(page)
}

/// The guide's logo, in the middle of a black tile as the owner drew it.
unsafe fn logo() -> ui::Div {
    static PATH: std::sync::OnceLock<Option<ui::SharedPath>> = std::sync::OnceLock::new();
    let file = PATH.get_or_init(|| picture("vpg-logo.png", include_bytes!("../../../icons/out/vpg-logo-288.png")));
    let mut logo = ui::div();
    ui::style(&mut logo).size(88.0, 88.0).keep_size().flex_row().center().justify_center().radius(16.0).background(PANEL);
    if let (Some(file), Some(v)) = (file, view()) { ui::add_image(&mut logo, file, 88.0, 88.0, v.app); }
    logo
}

/// What a plugin may do, in words.
fn abilities(a: &vinny_plugin::About) -> Vec<String> {
    let mut all = vec![];
    if a.changes_sent_messages { all.push("Reads and changes messages you send".to_string()); }
    if a.reads_new_messages { all.push("Reads new messages in all your chats".to_string()); }
    if !a.commands.is_empty() { all.push(format!("Adds {}", a.commands.iter().map(|(n, _)| format!("/{n}")).collect::<Vec<_>>().join(", "))); }
    if !a.message_buttons.is_empty() { all.push(format!("Adds to a message's menu, and reads a message you use it on: {}", a.message_buttons.join(", "))); }
    if all.is_empty() { all.push("Does nothing with your messages".to_string()); }
    all
}

unsafe fn plugin(n: u64, r: &Row, asked: bool) -> ui::Div {
    let a = &r.about;
    let mut card = card(if r.wrong.is_some() { RED } else { OUTLINE });
    let mut top = ui::div();
    ui::style(&mut top).flex_row().center().space_between().gap(8.0);
    heading(&mut top, keep(&a.name));
    ui::add_div(&mut top, ui::switch(keep(&format!("vinny-mine-{}", r.id)), r.on && r.wrong.is_none(), SWITCH + n));
    ui::add_div(&mut card, top);
    if !a.description.is_empty() { ui::add_text(&mut card, keep(&a.description)); }
    let by = if a.by.is_empty() { String::new() } else { format!(" by {}", a.by) };
    note(&mut card, keep(&format!("Version {}{by}", a.version)));
    for line in abilities(a) { note(&mut card, keep(&format!("•  {line}"))); }
    if let Some(why) = &r.wrong {
        let mut line = ui::div();
        ui::style(&mut line).text_color(RED);
        ui::add_text(&mut line, transient(&format!("Stopped: {why}. Switch it on to try again.")));
        ui::add_div(&mut card, line);
    }
    row(&mut card, |b| if asked {
        ui::add_text(b, "Remove it, and what it saved?");
        ui::add_button(b, ui::danger(ui::button(keep(&format!("vinny-mine-yes-{}", r.id)), "Remove", REMOVE_YES + n)));
        ui::add_button(b, ui::secondary(ui::button(keep(&format!("vinny-mine-no-{}", r.id)), "Keep it", KEEP_IT)));
    } else {
        ui::add_button(b, ui::secondary(ui::button(keep(&format!("vinny-mine-remove-{}", r.id)), "Remove", REMOVE + n)));
    });
    card
}

// ------------------------------------------------------------------ the guide

const GUIDE_TEXT: &str = include_str!("../../../docs/Vinny Plugin Guide.md");

#[derive(Debug, PartialEq)]
enum Block { Title(u8, &'static str), Words(&'static str), Point(&'static str), Code(&'static str), Starter }

/// The little of Markdown the guide uses.
fn blocks() -> &'static [Block] {
    static BLOCKS: std::sync::OnceLock<Vec<Block>> = std::sync::OnceLock::new();
    BLOCKS.get_or_init(|| {
        // Words in `marks` are drawn as plain words: a line has one look.
        let plain = |s: &str| keep(&s.replace('`', ""));
        let (mut all, mut rest) = (vec![], GUIDE_TEXT);
        while let Some((line, after)) = rest.split_once('\n') {
            rest = after;
            if line.starts_with("```") {
                let (code, after) = rest.split_once("\n```\n").unwrap_or((rest, ""));
                all.push(Block::Code(code));
                rest = after;
            } else if line == "<!-- starter-button -->" { all.push(Block::Starter);
            } else if let Some(t) = line.strip_prefix("### ") { all.push(Block::Title(3, plain(t)));
            } else if let Some(t) = line.strip_prefix("## ") { all.push(Block::Title(2, plain(t)));
            } else if let Some(t) = line.strip_prefix("# ") { all.push(Block::Title(1, plain(t)));
            } else if let Some(t) = line.strip_prefix("- ") { all.push(Block::Point(plain(t)));
            } else if !line.is_empty() { all.push(Block::Words(plain(line))); }
        }
        all
    })
}

fn codes() -> impl Iterator<Item = &'static str> { blocks().iter().filter_map(|b| if let Block::Code(c) = b { Some(*c) } else { None }) }

unsafe fn guide() -> Element {
    let back = |id| ui::secondary(ui::button(id, "Back to My Plugins", GUIDE_BACK));
    let mut page = ui::column(12.0);
    row(&mut page, |r| ui::add_button(r, back("vinny-mine-back")));
    let mut code = 0;
    for block in blocks() {
        match block {
            Block::Title(1, t) => row(&mut page, |r| { ui::style(r).gap(16.0); ui::add_div(r, logo()); title_sized(r, t, 24.0); }),
            Block::Title(2, t) => { let mut space = ui::div(); ui::style(&mut space).padding_top(12.0); title_sized(&mut space, t, 20.0); ui::add_div(&mut page, space); }
            Block::Title(_, t) => heading(&mut page, t),
            Block::Words(t) => ui::add_text(&mut page, t),
            Block::Point(t) => {
                let mut line = ui::div();
                ui::style(&mut line).flex_row().gap(8.0);
                ui::add_text(&mut line, "•");
                let mut words = ui::div();
                ui::style(&mut words).width_fraction(1.0);
                ui::add_text(&mut words, t);
                ui::add_div(&mut line, words);
                ui::add_div(&mut page, line);
            }
            Block::Code(c) => {
                let mut card = ui::column(8.0);
                ui::style(&mut card).padding(12.0).radius(8.0).border(1.0, OUTLINE).background(CODE);
                let mut lines = ui::column(2.0);
                ui::style(&mut lines).mono().text_size(14.0);
                // An empty line has no height of its own.
                for line in c.lines() { ui::add_text(&mut lines, if line.is_empty() { " " } else { line }); }
                ui::add_div(&mut card, lines);
                row(&mut card, |r| ui::add_button(r, ui::secondary(ui::button(keep(&format!("vinny-mine-copy-{code}")), "Copy", COPY + code))));
                ui::add_div(&mut page, card);
                code += 1;
            }
            Block::Starter => row(&mut page, |r| ui::add_button(r, ui::button("vinny-mine-starter", "Make a starter plugin", STARTER))),
        }
    }
    row(&mut page, |r| ui::add_button(r, back("vinny-mine-back-below")));
    ui::finish(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guide_is_read_whole() {
        assert!((5..COPIES as usize).contains(&codes().count()));
        assert_eq!(blocks()[0], Block::Title(1, "Vinny Plugin Guide"));
        assert_eq!(blocks().iter().filter(|b| **b == Block::Starter).count(), 1);
        for b in blocks() {
            let (Block::Title(_, t) | Block::Words(t) | Block::Point(t)) = b else { continue };
            assert!(!t.contains("```") && !t.contains("**") && !t.contains("](") && !t.starts_with(['#', '<', '|']), "the page can't draw this: {t}");
        }
        // The guide shows the starter as it is.
        assert!(codes().any(|c| c.trim() == include_str!("../../plugin/starter/lib.rs").trim()));
    }

    #[test]
    fn its_actions_are_its_own() {
        for a in AGREE..END {
            assert_eq!((popup_for(a), opens(a), rule_op(a)), (None, None, None), "{a:#x}");
            assert!(!filter(a) && !themes_action(a) && !updater_action(a) && !backup_action(a) && !patch_action(a), "{a:#x}");
        }
        assert!(PLUGIN_SWITCH + native::plugins().len() as u64 + 1 <= AGREE && COPY + COPIES <= SWITCH && END <= PICK_GROUP);
        assert!(vinny::plugins::all().len() as u64 <= AGREE - PLUGIN_SWITCH);
        assert!(!action(AGREE - 1) && !action(END));
    }
}
