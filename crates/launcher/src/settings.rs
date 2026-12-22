//! Terminal menu and scriptable settings share the same validation and storage.
use serde_json::Value;
use std::{
    fs,
    io::{self, Write},
    path::Path,
};
use vinny::core::{OptKind, Runtime};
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
    let p = rt.plugins().find(|p| p.name == name).unwrap();
    let support = status(name, p.running);
    match args {
        ["settings", _] => {
            println!(
                "{name} · {} · {support}\n{}",
                if on { "on" } else { "off" },
                p.description
            );
            if p.options.is_empty() {
                println!("No settings.");
            }
            for o in &p.options {
                if let OptKind::Action = o.kind {
                    println!("  {}   {} (a button in Vinny's settings in Discord)", o.key, o.title);
                    continue;
                }
                let current = p.config.get(o.key).unwrap();
                println!(
                    "  {} = {}   {} (default {})",
                    o.key,
                    current,
                    o.title,
                    o.default_value()
                );
                if let OptKind::Select { options, .. } = &o.kind {
                    for (key, title) in *options {
                        println!("    {key}  {title}");
                    }
                }
            }
            return Ok(());
        }
        [verb @ ("enable" | "disable"), _] => saved["enabled"][name] = (*verb == "enable").into(),
        ["set", _, key, _] | ["reset", _, key] => {
            let opt = p
                .options
                .iter()
                .find(|o| o.key == *key)
                .ok_or_else(|| format!("unknown option {key} (see `vinny settings {name}`)"))?;
            if let ["set", _, _, raw] = args {
                saved["options"][name][*key] = parse(&opt.kind, raw)?;
            } else if let Some(map) = saved["options"][name].as_object_mut() {
                map.remove(*key);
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
