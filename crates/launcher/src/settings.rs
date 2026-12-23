//! Terminal menu and scriptable settings share the same validation and storage.
use serde_json::Value;
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
use vinny::core::{Opt, OptKind, Plugin, PluginInfo, Runtime};
use vinny_loader::native::{NativeHost, STORE_PLUGINS, load_store, save_store};

fn parse(kind: &OptKind, raw: &str) -> Result<Value, String> {
    match kind {
        OptKind::Bool(_) => match raw {
            "true" | "on" => Ok(true.into()),
            "false" | "off" => Ok(false.into()),
            _ => Err("expected on or off".into()),
        },
        OptKind::Number(_) => raw
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(Value::from)
            .ok_or("expected a finite number".into()),
        OptKind::Select { options, .. } if !options.iter().any(|(key, _)| *key == raw) => {
            Err(format!(
                "choose {}",
                options.iter().map(|o| o.0).collect::<Vec<_>>().join(", ")
            ))
        }
        // Vencord's rules, `[{"name","find","replace","onlyIfIncludes"}]`; nothing at all is no rules.
        OptKind::Rules => match serde_json::from_str::<Value>(raw) {
            _ if raw.trim().is_empty() => Ok(raw.into()),
            Ok(Value::Array(rules)) if rules.iter().all(Value::is_object) => Ok(raw.into()),
            _ => Err(r#"expected a JSON list of rules: [{"name":"","find":"","replace":"","onlyIfIncludes":""}]"#.into()),
        },
        OptKind::Action => Err("this is a button in Vinny's settings in Discord, it has no value to set".into()),
        _ => Ok(raw.into()),
    }
}

pub(super) fn status(name: &str, available: bool) -> &'static str {
    match (available, name) {
        (true, _) => "available",
        (false, "NewGuildSettings" | "ValidUser") => "needs Discord API",
        _ => "needs hooks",
    }
}

/// A setting's value as it is printed: the user's own key never is, only whether there is one.
fn printed(value: &Value, secret: bool) -> String {
    match value {
        _ if !secret => value.to_string(),
        Value::Null => "(not set)".into(),
        Value::String(s) if s.is_empty() => "(not set)".into(),
        _ => "(set)".into(),
    }
}

/// What `vinny settings NAME` says under the plugin's name.
fn listing(p: &PluginInfo, plugin: &dyn Plugin) -> String {
    if p.options.is_empty() {
        return "No settings.\n".into();
    }
    let mut out = String::new();
    for o in &p.options {
        if let OptKind::Action = o.kind {
            out += &format!("  {}   {} (a button in Vinny's settings in Discord)\n", o.key, o.title);
            continue;
        }
        let secret = plugin.option_secret(o.key);
        out += &format!(
            "  {} = {}   {} (default {})\n",
            o.key,
            printed(p.config.get(o.key).unwrap_or(&Value::Null), secret),
            o.title,
            printed(&o.default_value(), secret)
        );
        if let OptKind::Select { options, .. } = &o.kind {
            for (key, title) in *options {
                out += &format!("    {key}  {title}\n");
            }
        }
    }
    out
}

/// The option called `key`. What was typed isn't said back for a plugin that has a key of the
/// user's own: it can be that key, in the wrong place.
fn option<'a>(p: &'a PluginInfo, plugin: &dyn Plugin, key: &str) -> Result<&'a Opt, String> {
    let name = p.name;
    p.options.iter().find(|o| o.key == key).ok_or_else(|| {
        if p.options.iter().any(|o| plugin.option_secret(o.key)) {
            format!("unknown option (see `vinny settings {name}`)")
        } else {
            format!("unknown option {key} (see `vinny settings {name}`)")
        }
    })
}

pub(super) fn command(dir: &Path, args: &[&str]) -> Result<(), String> {
    let path = dir.join("storage.json");
    let editing = matches!(
        args.first(),
        Some(&("enable" | "disable" | "set" | "reset"))
    );
    // Serialize read-modify-write across concurrent launcher commands.
    let _lock = if editing {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let file = fs::File::create(dir.join("settings.lock")).map_err(|e| e.to_string())?;
        file.lock().map_err(|e| e.to_string())?;
        Some(file)
    } else {
        None
    };
    let (mut store, mut saved) = load_store(&path)?;
    let mut rt = Runtime::new(vinny::plugins::all());
    rt.load(&saved);
    let mut host = NativeHost::probe();
    if let ["plugins", query @ ..] = args {
        let q = query.join(" ").to_lowercase();
        let names: Vec<_> = rt
            .plugins()
            .filter(|p| {
                format!("{} {} {}", p.name, p.category.label(), p.description)
                    .to_lowercase()
                    .contains(&q)
            })
            .map(|p| (p.name, p.enabled, p.category))
            .collect();
        println!("{:<28} {:<12} {:<5} SUPPORT", "PLUGIN", "CATEGORY", "ON");
        let mut count = 0;
        for &(name, on, category) in &names {
            rt.set_enabled(&mut host, name, true);
            let available = rt.is_running(name);
            count += usize::from(available);
            println!(
                "{name:<28} {:<12} {:<5} {}",
                category.label(),
                if on { "on" } else { "off" },
                status(name, available)
            );
        }
        println!("{count} available out of {} matches", names.len());
        return Ok(());
    }
    let want = args
        .get(1)
        .ok_or("expected a plugin name (see `vinny plugins`)")?;
    let name = rt
        .plugins()
        .find(|p| p.name.eq_ignore_ascii_case(want))
        .ok_or_else(|| format!("unknown plugin {want}"))?
        .name;
    let on = rt.plugins().find(|p| p.name == name).unwrap().enabled;
    rt.set_enabled(&mut host, name, true);
    let p = &rt.plugins().find(|p| p.name == name).unwrap();
    let all = vinny::plugins::all();
    let plugin = all.iter().find(|p| p.name() == name).unwrap().as_ref();
    let support = status(name, p.running);
    match args {
        ["settings", _] => {
            println!(
                "{name} · {} · {support}\n{}",
                if on { "on" } else { "off" },
                p.description
            );
            print!("{}", listing(p, plugin));
            return Ok(());
        }
        [verb @ ("enable" | "disable"), _] => saved["enabled"][name] = (*verb == "enable").into(),
        ["set", _, key, _] | ["reset", _, key] => {
            let opt = option(p, plugin, key)?;
            let value = if let ["set", _, _, raw] = args {
                let value = parse(&opt.kind, raw)?;
                saved["options"][name][*key] = value.clone();
                value
            } else {
                if let Some(map) = saved["options"][name].as_object_mut() {
                    map.remove(*key);
                }
                opt.default_value()
            };
            // What follows a change (Vencord's `onChange`): nothing when it was that already.
            if p.config.get(key) != Some(&value) {
                for (other, value) in plugin.option_follows(key, &value) {
                    saved["options"][name][other] = value;
                }
            }
        }
        _ => return Err("invalid arguments (see `vinny menu`)".into()),
    }
    store.insert(STORE_PLUGINS.into(), saved.to_string());
    save_store(&path, &store).map_err(|e| format!("couldn't save settings: {e}"))?;
    println!(
        "{name} · {} · {support} · saved",
        if saved["enabled"][name].as_bool().unwrap_or(on) {
            "on"
        } else {
            "off"
        }
    );
    Ok(())
}

pub fn run(dir: &Path, args: &[String]) -> Result<(), String> {
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    if args != ["menu"] {
        return command(dir, &args);
    }
    println!("Vinny   /   Plugins");
    command(dir, &["plugins"])?;
    loop {
        print!(
            "\nplugins [search] | settings NAME | enable NAME | disable NAME | set NAME KEY VALUE | reset NAME KEY | quit\nvinny › "
        );
        io::stdout().flush().map_err(|e| e.to_string())?;
        let mut input = String::new();
        if io::stdin()
            .read_line(&mut input)
            .map_err(|e| e.to_string())?
            == 0
        {
            break;
        }
        let line = input.trim();
        if matches!(line, "q" | "quit" | "exit") {
            break;
        }
        if line.is_empty() {
            continue;
        }
        let mut rest = line;
        let mut words = vec![];
        while words.len() < 3 && !rest.is_empty() {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            words.push(&rest[..end]);
            rest = rest[end..].trim_start();
        }
        if !rest.is_empty() {
            words.push(rest);
        }
        if let Err(e) = command(dir, &words) {
            eprintln!("vinny: {e}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use vinny::core::Effect;
    use vinny_loader::native::Vinny;

    #[test]
    fn valid_settings_only() {
        assert!(parse(&OptKind::Number(1.), "inf").is_err());
        assert!(parse(&OptKind::Action, "on").is_err());
        assert_eq!(parse(&OptKind::Number(1.), "2.5").unwrap(), 2.5);
        assert!(parse(&OptKind::Bool(true), "maybe").is_err());
        assert_eq!(parse(&OptKind::Multiline(""), "a\nb").unwrap(), "a\nb");
        let rules = r#"[{"name":"","find":"a","replace":"b","onlyIfIncludes":""}]"#;
        assert_eq!(parse(&OptKind::Rules, rules).unwrap(), rules);
        assert_eq!(parse(&OptKind::Rules, "[]").unwrap(), "[]");
        assert_eq!(parse(&OptKind::Rules, "").unwrap(), "");
        for bad in ["a => b", "{}", "[1]", "[{]", "null"] { assert!(parse(&OptKind::Rules, bad).is_err(), "{bad}"); }
        let choices = OptKind::Select {
            options: &[("one", "One")],
            default: "one",
        };
        assert!(parse(&choices, "One").is_err());
        assert_eq!(parse(&choices, "one").unwrap(), "one");
    }

    /// A folder of its own for a test, gone with it.
    struct Folder(std::path::PathBuf);
    impl Folder {
        fn new(test: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("vinny-settings-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir(&dir).unwrap();
            Folder(dir)
        }
        fn run(&self, args: &[&str]) -> Result<(), String> { command(&self.0, args) }
        /// Translate's saved settings.
        fn translate(&self) -> Value { load_store(&self.0.join("storage.json")).unwrap().1["options"]["Translate"].clone() }
        fn languages(&self) -> [String; 4] {
            let saved = self.translate();
            ["receivedInput", "receivedOutput", "sentInput", "sentOutput"].map(|k| saved[k].as_str().unwrap_or("-").into())
        }
        /// What `vinny settings Translate` lists.
        fn listed(&self) -> String {
            let mut rt = Runtime::new(vinny::plugins::all());
            rt.load(&load_store(&self.0.join("storage.json")).unwrap().1);
            let all = vinny::plugins::all();
            listing(&rt.plugins().find(|p| p.name == "Translate").unwrap(), all.iter().find(|p| p.name() == "Translate").unwrap().as_ref())
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn choosing_a_service_puts_its_languages_back() {
        let f = Folder::new("service");
        for (service, from, to) in [("deepl", "", "en-us"), ("kagi", "auto", "en"), ("deepl-pro", "", "en-us"), ("google", "auto", "en")] {
            f.run(&["set", "Translate", "sentOutput", "de"]).unwrap();
            f.run(&["set", "Translate", "service", service]).unwrap();
            assert_eq!(f.translate()["service"], service);
            assert_eq!(f.languages(), [from, to, from, to], "{service}");
            // The one it has already: not a change, as in Vencord.
            f.run(&["set", "Translate", "sentOutput", "de"]).unwrap();
            f.run(&["set", "translate", "service", service]).unwrap();
            assert_eq!(f.languages(), [from, to, from, "de"], "{service} again");
        }
        f.run(&["set", "Translate", "service", "deepl"]).unwrap();
        f.run(&["reset", "Translate", "service"]).unwrap();
        assert_eq!(f.translate().get("service"), None);
        assert_eq!(f.languages(), ["auto", "en", "auto", "en"], "a reset is a change too");
        f.run(&["set", "Translate", "sentOutput", "de"]).unwrap();
        f.run(&["reset", "Translate", "service"]).unwrap();
        assert_eq!(f.languages()[3], "de", "it was the default already");
        let before = f.translate();
        assert!(f.run(&["set", "Translate", "service", "bing"]).is_err());
        assert_eq!(f.translate(), before, "a refused choice changes nothing");
        f.run(&["set", "Translate", "autoTranslate", "on"]).unwrap();
        assert_eq!(f.languages()[3], "de", "only the service brings its languages");
    }

    #[test]
    fn your_own_keys_are_never_printed() {
        let f = Folder::new("secret");
        let line = |key: &str| f.listed().lines().find(|l| l.trim_start().starts_with(key)).unwrap().to_string();
        const KEY: &str = "made-up-key:fx";
        fs::write(f.0.join("storage.json"), "{}").unwrap();
        for key in ["deeplApiKey", "kagiSession"] {
            assert!(line(key).contains(" = (not set) ") && line(key).ends_with("(default (not set))"));
            f.run(&["set", "Translate", key, KEY]).unwrap();
            assert_eq!(f.translate()[key], KEY, "saved as it is");
            assert!(line(key).contains(" = (set) ") && line(key).ends_with("(default (not set))"));
            assert!(!f.listed().contains("made-up"));
            f.run(&["reset", "Translate", key]).unwrap();
            assert!(line(key).contains(" = (not set) "));
            f.run(&["set", "Translate", key, KEY]).unwrap();
            f.run(&["set", "Translate", key, ""]).unwrap();
            assert!(line(key).contains(" = (not set) "), "emptied");
            // In the wrong place, or with too much or too little around it.
            for wrong in [&["set", "Translate", KEY, key][..], &["reset", "Translate", KEY], &["set", "Translate", key, KEY, KEY], &["settings", "Translate", KEY], &["set", "Translate", "service", KEY]] {
                assert!(!f.run(wrong).unwrap_err().contains("made-up"), "{wrong:?}");
            }
        }
        assert!(line("service").contains(r#" = "google" "#), "the others are");
        assert_eq!((printed(&Value::Null, true), printed(&5.into(), true), printed(&5.into(), false)), ("(not set)".into(), "(set)".into(), "5".into()));
        assert!(f.run(&["set", "BetterSessions", "stiky", "on"]).unwrap_err().contains("stiky"), "a typo is said back where there is no key");
    }

    #[test]
    fn live_snapshot_keeps_session_history_and_resets_defaults() {
        let dir = std::env::temp_dir().join(format!("vinny-settings-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("storage.json");
        fs::write(&path, r#"{"extra":"retained"}"#).unwrap();
        let edit = |args: &[&str]| command(&dir, args).unwrap();
        edit(&["enable", "bettersessions"]);
        edit(&["set", "BetterSessions", "sticky", "off"]);
        edit(&["set", "BetterSessions", "backgroundCheck", "on"]);
        edit(&["enable", "NewGuildSettings"]);
        let mut v = Vinny::boot(path.clone());
        assert!(!v.rt.is_running("NewGuildSettings"));
        assert!(v.gateway("SESSIONS_REPLACE", "[]", Some(1)).is_empty());
        edit(&["enable", "RelationshipNotifier"]);
        let reload = |v: &mut Vinny| v.rt.reload(&mut v.host, &load_store(&path).unwrap().1);
        reload(&mut v);
        let fx = v.gateway("SESSIONS_REPLACE", r#"[{"session_id":"abc"}]"#, Some(1));
        assert!(matches!(
            fx.as_slice(),
            [Effect::Notify { timeout: Some(_), .. }]
        ));
        edit(&["reset", "BetterSessions", "sticky"]);
        reload(&mut v);
        assert!(
            v.rt.plugins()
                .find(|p| p.name == "BetterSessions")
                .unwrap()
                .config
                .bool("sticky")
        );
        assert_eq!(load_store(&path).unwrap().0["extra"], "retained");
        let before = fs::read(&path).unwrap();
        assert!(command(&dir, &["set", "BetterSessions", "sticky", "invalid"]).is_err());
        assert_eq!(before, fs::read(&path).unwrap());
        for corrupt in [
            "{",
            r#"{"vinny.plugins":"not json"}"#,
            r#"{"vinny.plugins":"{\"options\":false}"}"#,
        ] {
            fs::write(&path, corrupt).unwrap();
            assert!(command(&dir, &["disable", "BetterSessions"]).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), corrupt);
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
