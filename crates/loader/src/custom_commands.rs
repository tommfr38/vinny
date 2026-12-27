//! CustomCommands: `/tags create|list|delete`, and a slash command for each tag (Vencord's
//! `customCommands`). `commands.rs` lists them and hands their runs here.
//!
//! The tags are kept in `plugin-data/CustomCommands.json`. Nothing of them is logged.
//!
//! `/tags create` opens the popup of `tag_dialog.rs`, which also lists the tags in the settings.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use serde_json::Value;
use vinny::core::{Outcome, Param, ParamKind};

/// The handles (and tags) of this plugin's commands start here; the runtime's never reach it.
pub(crate) const FIRST: u32 = 0xc000_0000;
const CREATE: u32 = FIRST;
const LIST: u32 = FIRST + 1;
const DELETE: u32 = FIRST + 2;
const TAGS: u32 = FIRST + 3;
const EPHEMERAL: &str = "ephemeral";

struct State { on: bool, tags: Vec<(String, String)> }
static STATE: Mutex<State> = Mutex::new(State { on: false, tags: Vec::new() });

fn state() -> MutexGuard<'static, State> { STATE.lock().unwrap_or_else(|e| e.into_inner()) }

fn file() -> Option<PathBuf> {
    if cfg!(test) { return None; }
    Some(crate::data_dir()?.join("plugin-data/CustomCommands.json"))
}

fn load() -> Vec<(String, String)> {
    file().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(tags: &[(String, String)]) -> bool {
    let Some(path) = file() else { return cfg!(test) };
    let Ok(json) = serde_json::to_vec(tags) else { return false };
    let new = path.with_extension("new");
    let done = path.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok())
        && std::fs::write(&new, json).is_ok() && std::fs::rename(&new, &path).is_ok();
    if !done { crate::log("custom commands: the tags couldn't be saved"); }
    done
}

/// The plugin starts or stops.
pub fn set(on: bool) {
    let mut s = state();
    s.on = on;
    if on { s.tags = load(); }
    list_commands(&s);
}

/// The tags, also while the plugin is off (its settings list them).
pub(crate) fn tags() -> Vec<(String, String)> {
    let s = state();
    if s.on { s.tags.clone() } else { load() }
}

/// Saves a tag, over the one of the same name; `old` (the name it was edited from) goes.
pub(crate) fn put(old: &str, name: &str, message: &str) -> bool {
    change(|tags| {
        if !old.is_empty() && old != name { tags.retain(|t| t.0 != old); }
        match tags.iter_mut().find(|t| t.0 == name) {
            Some(t) => t.1 = message.to_string(),
            None => tags.push((name.to_string(), message.to_string())),
        }
    })
}

pub(crate) fn remove(name: &str) -> bool { change(|tags| tags.retain(|t| t.0 != name)) }

fn change(with: impl FnOnce(&mut Vec<(String, String)>)) -> bool {
    let mut s = state();
    let mut tags = if s.on { s.tags.clone() } else { load() };
    with(&mut tags);
    if !save(&tags) { return false; }
    s.tags = tags;
    list_commands(&s);
    true
}

/// `/tags create` was just sent: the popup is wanted (taken once).
pub(crate) fn wants_dialog() -> bool { WANTED.swap(false, Ordering::Relaxed) }
static WANTED: AtomicBool = AtomicBool::new(false);

/// The `{{name=default}}`s of a message, each name once, in order.
pub(crate) fn arguments(message: &str) -> Vec<(String, Option<String>)> {
    let mut found: Vec<(String, Option<String>)> = vec![];
    for (_, _, name, default) in places(message) {
        if !found.iter().any(|a| a.0 == name) { found.push((name, default)); }
    }
    found
}

/// Each `{{…}}`: where it starts and ends, its name (lowercase) and its default.
fn places(message: &str) -> Vec<(usize, usize, String, Option<String>)> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(open) = message[from..].find("{{").map(|i| from + i) {
        let inside = open + 2;
        // At least one character, and on one line, as the pattern `{{(.+?)}}` has it.
        let Some(first) = message[inside..].chars().next() else { break };
        let Some(close) = message[inside + first.len_utf8()..].find("}}").map(|i| inside + first.len_utf8() + i) else { break };
        let value = &message[inside..close];
        if value.contains('\n') { from = open + 1; continue; }
        let mut parts = value.split('=').map(str::trim);
        let name = parts.next().unwrap_or_default().to_lowercase();
        let default = parts.next().map(str::to_string);
        if !name.is_empty() { out.push((open, close + 2, name, default)); }
        from = close + 2;
    }
    out
}

/// The tag's message with what was given (else the default, else the `{{…}}` as it is), and
/// `\n` as a line break.
fn filled(message: &str, given: impl Fn(&str) -> Option<String>) -> String {
    let (mut out, mut done) = (String::new(), 0);
    for (start, end, name, default) in places(message) {
        out.push_str(&message[done..start]);
        out.push_str(&given(&name).or(default).unwrap_or_else(|| message[start..end].to_string()));
        done = end;
    }
    out.push_str(&message[done..]);
    out.replace("\\n", "\n")
}

/// Lists this plugin's commands anew: none while it is off.
fn list_commands(s: &State) {
    crate::commands::remove_from(FIRST);
    if !s.on { return; }
    let add = |handle: u32, name: &str, description: &str, params: &[(&str, &str, bool)]| {
        let keep = crate::commands::keep;
        let params: Vec<Param> = params.iter().map(|(n, d, required)| Param { name: keep(n), description: keep(d), kind: ParamKind::Text, required: *required }).collect();
        crate::commands::add(handle, handle, name, description, &params);
    };
    add(CREATE, "tags create", "Create a new tag", &[]);
    add(LIST, "tags list", "List all your tags", &[]);
    add(DELETE, "tags delete", "Remove a tag by name", &[("tag-name", "The name of the tag", true)]);
    for (i, (name, message)) in (0u32..).zip(&s.tags) {
        let args = arguments(message);
        let mut params: Vec<_> = args.iter().map(|(n, d)| (n.as_str(), n.as_str(), d.is_none())).collect();
        params.push((EPHEMERAL, "Whether the response should only be visible to you", false));
        add(TAGS + i, name, name, &params);
    }
}

fn listed(tags: &[(String, String)]) -> String {
    let lines: Vec<String> = tags.iter().map(|(name, message)| {
        let short: String = message.chars().take(72).collect();
        format!("`{name}`: {}{}", short.replace("\\n", " "), if message.chars().count() > 72 { "..." } else { "" })
    }).collect();
    if lines.is_empty() { "Woops! There are no tags yet, use `/tags create` to create one!".into() } else { lines.join("\n") }
}

/// Runs the command `tag` with `args` (name to value). With `commit` false nothing changes:
/// Discord asks what a text does more than once before it is sent.
pub(crate) fn run(tag: u32, args: &str, commit: bool) -> Option<Outcome> {
    let args: Value = serde_json::from_str(args).ok()?;
    let given = |name: &str| args[name].as_str().map(str::to_string);
    let mut s = state();
    if !s.on { return None; }
    Some(match tag {
        LIST => Outcome::Reply(listed(&s.tags)),
        CREATE => {
            if commit { WANTED.store(true, Ordering::Relaxed); }
            Outcome::None
        }
        DELETE => {
            let name = given("tag-name").unwrap_or_default();
            let Some(at) = s.tags.iter().position(|t| t.0 == name) else { return Some(Outcome::Reply(format!("A Tag with the name **{name}** does not exist!"))) };
            if !commit { return Some(Outcome::None); }
            let mut tags = s.tags.clone();
            tags.remove(at);
            if !save(&tags) { return Some(Outcome::Reply("That didn't work.".into())); }
            s.tags = tags;
            list_commands(&s);
            Outcome::Reply(format!("Successfully deleted the tag **{name}**!"))
        }
        _ => {
            let (_, message) = s.tags.get(tag.checked_sub(TAGS)? as usize)?;
            let text = filled(message, given);
            // shortcut: the command bar has text options only, so this one is typed as "true".
            if given(EPHEMERAL).is_some_and(|v| v.eq_ignore_ascii_case("true")) { Outcome::Reply(text) } else { Outcome::Send(text) }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_and_their_values() {
        let message = r"Hi {{User}}, {{mood = great}}!\n{{user}} {{}}";
        assert_eq!(arguments(message)[..2], [("user".to_string(), None), ("mood".to_string(), Some("great".to_string()))]);
        let given = |n: &str| (n == "user").then(|| "Al".to_string());
        assert_eq!(filled("Hi {{User}}, {{mood = great}}!\\n{{other}}", given), "Hi Al, great!\n{{other}}");
    }

    #[test]
    fn a_tag_is_made_listed_run_and_deleted() {
        set(true);
        assert_eq!(run(CREATE, "{}", false), Some(Outcome::None));
        assert!(!wants_dialog(), "asking changes nothing");
        run(CREATE, "{}", true);
        assert!(wants_dialog() && !wants_dialog());
        assert!(put("", "zz0", "old"));
        assert!(put("zz0", "zztag", "yo {{who}}"));
        assert_eq!(run(LIST, "{}", true), Some(Outcome::Reply("`zztag`: yo {{who}}".into())));
        assert_eq!(run(TAGS, r#"{"who":"you"}"#, true), Some(Outcome::Send("yo you".into())));
        assert_eq!(run(TAGS, r#"{"who":"you","ephemeral":"True"}"#, true), Some(Outcome::Reply("yo you".into())));
        run(DELETE, r#"{"tag-name":"zztag"}"#, true);
        assert!(state().tags.is_empty());
        set(false);
        assert_eq!(run(LIST, "{}", true), None);
    }
}
