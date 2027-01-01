use super::*;

/// A module that answers every call with `answer`, with `body` run first and `extra` beside it.
fn module(body: &str, extra: &str, answer: &[u8]) -> Vec<u8> {
    let data: String = answer.iter().map(|b| format!("\\{b:02x}")).collect();
    wat::parse_str(format!(r#"(module {extra} (memory (export "memory") 10)
        (data (i32.const 1024) "{data}")
        (func (export "vinny_api") (result i32) i32.const 1)
        (func (export "vinny_room") (param i32) (result i32) i32.const 500000)
        (func (export "vinny_call") (result i64) {body} i64.const {}))"#, (1024u64 << 32) | answer.len() as u64)).unwrap()
}

fn about(name: &str) -> About { About::new(name, "Made up").by("Nobody") }

fn run(row: Row, guest: Guest) -> Running {
    let mut r = Running { slot: 0, row, guest: None, saved: BTreeMap::new(), toasts: VecDeque::new(), busy: (Instant::now(), Duration::ZERO) };
    r.begin(guest);
    r
}

fn row(about: About) -> Row { Row { id: id_of(&about.name), about, on: true, wrong: None, turn: 0 } }

fn one(r: Running) -> Community { Community { running: vec![RefCell::new(r)], ..Community::default() } }

fn clock() -> Clock<'static> { Clock::fixed(1, &|_| None) }

#[test]
fn a_plain_plugin_is_read() {
    let mut g = Guest::load(&module("", "", &wire::write(&wire::about(&about("Fine"))))).unwrap();
    assert_eq!(g.about().unwrap(), about("Fine"));
}

#[test]
fn what_isnt_a_plugin_is_refused() {
    let no = |bytes: &[u8]| Guest::load(bytes).err().expect("refused");
    assert!(no(b"").contains("isn't a plugin file"));
    assert!(no(b"#!/bin/sh\nrm").contains("isn't a plugin file"));
    assert!(no(b"\0asm\x01\0\0\0garbage").contains("broken"));
    assert!(no(&vec![0; FILE + 1]).contains("too big"));
    assert!(no(&wat::parse_str("(module)").unwrap()).contains("plugin kit"));
    // Whatever it asks for, and under whatever name.
    for import in [r#"(import "wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32)))"#, r#"(import "a" "b" (global i32))"#, r#"(import "a" "b" (table 1 funcref))"#] {
        assert!(no(&module("", import, b"")).contains("don't get"), "{import}");
    }
    assert!(no(&wat::parse_str(r#"(module (import "a" "b" (memory 1)))"#).unwrap()).contains("don't get"));
    // Rust's code is checked before it runs: this one gives a number where it promised none.
    let mut bad = module("", "", b"");
    let at = bad.windows(4).rposition(|w| w == [0x00, 0x41, 0x01, 0x0b]).unwrap();
    bad[at + 1] = 0x42;
    assert!(no(&bad).contains("broken"));
}

#[test]
fn a_plugin_that_never_ends_is_stopped_soon() {
    for body in ["(loop br 0)", "(loop (memory.fill (i32.const 0) (i32.const 1) (i32.const 131072)) br 0)", "(loop (drop (memory.grow (i32.const 1))) br 0)"] {
        let mut g = Guest::load(&module(body, "", b"")).unwrap();
        let t = Instant::now();
        assert_eq!(g.ask(FUEL, &vec![]).unwrap_err(), "it took too long", "{body}");
        println!("{body}: {:?}", t.elapsed());
        if !cfg!(debug_assertions) { assert!(t.elapsed() < Duration::from_millis(200), "{body}: {:?}", t.elapsed()); }
    }
    // Before anything is asked of it, too.
    let start = r#"(module (func $f (loop br 0)) (start $f))"#;
    assert!(Guest::load(&wat::parse_str(start).unwrap()).is_err());
}

#[test]
fn a_file_made_to_be_slow_is_refused_at_once() {
    // Each block takes and gives a thousand values.
    let (types, drops) = ("i32 ".repeat(1000), "drop ".repeat(1000));
    let m = wat::parse_str(format!("(module (type $t (func (param {types}) (result {types}))) (func {} {} {drops}))", "i32.const 0 ".repeat(1000), "block (type $t) end ".repeat(20_000))).unwrap();
    let t = Instant::now();
    assert!(Guest::load(&m).is_err());
    assert!(t.elapsed() < Duration::from_millis(100), "{:?}", t.elapsed());
}

#[test]
fn what_was_meant_for_one_that_is_gone_reaches_nobody() {
    let m = module("", "", &wire::write(&vec![("change".into(), "x".into())]));
    let mut r = run(row(about("A")), Guest::load(&m).unwrap());
    r.slot = 7;
    let c = one(r);
    assert_eq!(c.on_send_at(7 * PER_PLUGIN + SEND, "hi", &clock(), &Config::default()), Verdict::Replace("x".into()));
    for other in [0, 6, 8] { assert_eq!(c.on_send_at(other * PER_PLUGIN + SEND, "hi", &clock(), &Config::default()), Verdict::Keep); }
    assert!(SLOTS <= u16::MAX / PER_PLUGIN && MOST < SLOTS as usize / 2);
}

#[test]
fn a_plugin_has_no_more_memory_than_it_may() {
    assert!(Guest::load(&wat::parse_str(r#"(module (memory (export "memory") 60000))"#).unwrap()).is_err());
    assert!(Guest::load(&wat::parse_str("(module (table 10000000 funcref))").unwrap()).is_err());
    // Growing past it fails for the plugin and not for Vinny.
    let mut g = Guest::load(&module("(if (i32.ne (memory.grow (i32.const 2000)) (i32.const -1)) (then unreachable))", "", b"")).unwrap();
    assert_eq!(g.ask(FUEL, &vec![]), Ok(vec![]));
}

#[test]
fn a_crash_or_a_bad_answer_is_an_error() {
    let ask = |m: Vec<u8>| Guest::load(&m).unwrap().ask(FUEL, &vec![]).unwrap_err();
    assert!(ask(module("unreachable", "", b"")).contains("crashed"));
    assert!(ask(module("", "(func $r (call $r))", b"\xff\xff\xff\xff")).contains("can't read"));
    assert!(ask(module("(call $r)", "(func $r (call $r))", b"")).contains("crashed"), "endless recursion");
    // Answers from outside its memory, or too long.
    for at in ["0xffffffff00000010", "0x0000000000ffffff", "0xffffffffffffffff"] {
        assert!(ask(module(&format!("(return (i64.const {at}))"), "", b"")).contains("can't read"), "{at}");
    }
    // Room outside its memory for what Vinny hands it.
    let m = wat::parse_str(r#"(module (memory (export "memory") 1) (func (export "vinny_api") (result i32) i32.const 1)
        (func (export "vinny_room") (param i32) (result i32) i32.const -1) (func (export "vinny_call") (result i64) i64.const 0))"#).unwrap();
    assert!(Guest::load(&m).unwrap().ask(FUEL, &vec![("a".into(), "b".into())]).is_err());
}

#[test]
fn names_that_could_fool_you_are_refused() {
    let no = |a: About| check(&a).expect_err("refused");
    assert!(check(&about("Louder").command("loud", "Says it louder").message_button("Copy louder")).is_ok());
    for name in ["", "  ", "Vinny", "my plugins", "ViewRaw", "view raw", "Vinny Updater", "Discord", "Cly-de", "Vin\u{ad}ny", "Fine\u{3164}", "a\nb", "ab\u{202e}c", "A name that is much too long to fit on its card"] { no(about(name)); }
    no(about("A").by("The Vinny team"));
    for c in ["", "Loud", "a b", "shrug", "ban", "é"] { no(about("A").command(c, "x")); }
    no(about("A").command("a", ""));
    no(about("A").command("a", "x").command("a", "y"));
    no(about("A").message_button(" "));
    no((0..=EACH).fold(about("A"), |a, n| a.command(&format!("c{n}"), "x")));
    assert!(2 + 2 * EACH as u16 <= PER_PLUGIN);
    assert!(MOST < (u16::MAX / PER_PLUGIN) as usize);
}

#[test]
fn files_stay_in_their_folder() {
    for name in ["../../x", "/etc/passwd", "a/b", "."] {
        assert!(id_of(name).bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'), "{}", id_of(name));
    }
    assert_ne!(id_of("a b"), id_of("a-b"));
    assert_eq!(id_of(" Loud "), id_of("loud"));
}

#[test]
fn the_list_is_kept_and_a_broken_one_is_empty() {
    let mut b = Book { agreed: true, ..Book::default() };
    assert_eq!(take_in(&mut b, about("One").command("one", "x"), b"").unwrap(), "“One” is added and on.");
    assert_eq!(take_in(&mut b, about("one").version("2"), b"").unwrap(), "“one” is updated.");
    take_in(&mut b, about("Two").command("two", "x"), b"").unwrap();
    assert!(take_in(&mut b, about("Three").command("two", "x"), b"").unwrap_err().contains("Two already has"));
    b.rows[0].on = false;
    let (agreed, rows) = parse(&written(&b).to_string());
    assert!(agreed);
    assert_eq!(rows.iter().map(|r| (r.about.clone(), r.on)).collect::<Vec<_>>(), b.rows.iter().map(|r| (r.about.clone(), r.on)).collect::<Vec<_>>());
    for text in ["", "[]", "{", r#"{"plugins":[{"about":[["name","Vinny"]],"on":true},5]}"#] { assert!(matches!(parse(text), (false, r) if r.iter().all(|r| !r.on && r.wrong.is_some())), "{text}"); }
    // Replaced: it stays off if it was, and its file's words can't fill the page.
    assert_eq!(take_in(&mut b, about("One"), b"").unwrap(), "“One” is updated.");
    assert!(!b.rows[0].on);
}

#[test]
fn a_plugin_gets_only_what_it_may() {
    let says = |say: &[(&str, &str)]| module("", "", &wire::write(&say.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()));
    let r = || row(about("A"));
    let copy = says(&[("copy", "x")]);
    let mut p = run(r(), Guest::load(&copy).unwrap());
    assert!(p.ask(From::Arrived, vec![]).1.is_empty(), "no clipboard behind your back");
    assert_eq!(p.ask(From::Click, vec![]).1, [Effect::Copy("x".into())]);
    // Nothing else becomes anything.
    let mut p = run(r(), Guest::load(&says(&[("open", "https://example.com"), ("fetch", "x"), ("toast", "a")])).unwrap());
    for _ in 0..20 { assert!(p.ask(From::Click, vec![]).1.is_empty()); }
    assert_eq!(p.toasts.len(), 5);
    let many: Pairs = (0..15_000).map(|n| (format!("save:{n}"), String::new())).collect();
    let t = Instant::now();
    let p = run(r(), Guest::load(&module("", "(func)", &wire::write(&many))).unwrap());
    assert!(p.guest.is_none() && t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    // Too much saved stops it.
    let big = "x".repeat(SAVED);
    let p = run(r(), Guest::load(&says(&[("save:n", &big)])).unwrap());
    assert!(p.guest.is_none() && p.row.wrong.unwrap().contains("64 KB"));
}

#[test]
fn an_answer_that_is_no_message_changes_nothing() {
    let sends = |say: Pairs| one(run(row(about("A")), Guest::load(&module("", "", &wire::write(&say))).unwrap())).on_send_at(SEND, "hi", &clock(), &Config::default());
    let change = |t: &str| vec![("change".to_string(), t.to_string())];
    assert_eq!(sends(vec![]), Verdict::Keep);
    assert_eq!(sends(change("yo")), Verdict::Replace("yo".into()));
    assert_eq!(sends(change(" ")), Verdict::Keep);
    assert_eq!(sends(change(&"x".repeat(MESSAGE + 1))), Verdict::Keep);
    assert_eq!(sends(vec![("stop".into(), "no".into())]), Verdict::Drop);
    // A crash sends your message as you wrote it.
    let broken = {
        let mut r = run(row(about("A")), Guest::load(&module("", "", b"")).unwrap());
        r.guest = Some(Guest::load(&module("unreachable", "", b"")).unwrap());
        one(r)
    };
    assert_eq!(broken.on_send_at(SEND, "hi", &clock(), &Config::default()), Verdict::Keep);
    assert!(broken.running[0].borrow().row.wrong.is_some());
}

#[test]
fn a_message_says_who_wrote_it_and_nothing_private() {
    let m = message(&json!({"id": "1", "channel_id": "2", "content": "hi", "nonce": "n", "author": {"id": "7", "username": "amy", "global_name": null, "email": "secret"}}), Some(7)).unwrap();
    assert_eq!(wire::get(&m, "author"), Some("amy"));
    assert_eq!(wire::get(&m, "mine"), Some("yes"));
    assert!(m.iter().all(|(_, v)| v != "secret"));
    assert!(message(&json!({}), None).is_none());
}

/// The starter as the guide has you build it, then a plugin that uses everything.
/// Needs the WebAssembly part of Rust: `rustup target add wasm32-unknown-unknown`.
#[test]
#[ignore = "builds two plugins with cargo"]
fn the_starter_builds_and_works() {
    let home = std::env::temp_dir().join(format!("vinny-starter-{}", std::process::id()));
    let mine = starter(&home).unwrap();
    let build = || {
        let out = std::process::Command::new("cargo").args(["build", "--release", "--offline"]).current_dir(&mine).env_remove("CARGO_TARGET_DIR").output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        read_in(&mine.join("target/wasm32-unknown-unknown/release/my_first_plugin.wasm")).unwrap()
    };
    let load = |(a, bytes): (About, Vec<u8>)| { println!("{}: {} bytes", a.name, bytes.len()); one(run(row(a), Guest::load(&bytes).unwrap())) };
    let (cfg, c) = (Config::default(), clock());
    let p = load(build());
    assert_eq!(p.running[0].borrow().row.about.name, "My First Plugin");
    assert_eq!(p.on_send_at(SEND, "hello!!", &c, &cfg), Verdict::Replace("HELLO!!".into()));
    assert_eq!(p.on_send_at(SEND, "hello", &c, &cfg), Verdict::Keep);
    // Making the starter again leaves your work alone.
    std::fs::write(mine.join("src/lib.rs"), include_str!("../../plugin/starter/everything.rs")).unwrap();
    starter(&home).unwrap();
    let p = load(build());
    let Outcome::Reply(rolled) = p.on_command(COMMAND, &json!({"text": "6"}), Place::default(), &cfg) else { panic!() };
    assert_eq!(p.on_command(COMMAND, &json!({"text": "6"}), Place::default(), &cfg), Outcome::Reply(rolled), "asked again while sending: the same roll");
    assert_eq!(p.on_command(COMMAND + 1, &json!({"text": "hey"}), Place::default(), &cfg), Outcome::Send("**hey**".into()));
    assert_eq!(p.on_menu_item(BUTTON, &MenuSubject { kind: MenuKind::Message, message_id: Some(1), channel_id: None, guild_id: None, user_id: None, me: None, text: Some("a b c".into()) }, &cfg), [Effect::Copy("3 words".into())]);
    for _ in 0..3 { p.on_gateway(NEW, "MESSAGE_CREATE", &json!({"id": "1", "content": "hi", "author": {"id": "7", "username": "amy"}}), Some(7), &cfg); }
    assert_eq!(p.running[0].borrow().saved["seen"], "3");
    let t = Instant::now();
    for _ in 0..100 { p.on_send_at(SEND, "hello there", &c, &cfg); }
    println!("a message takes {:?}", t.elapsed() / 100);
    assert_eq!(p.on_send_at(SEND, "crash", &c, &cfg), Verdict::Keep);
    let wrong = p.running[0].borrow().row.wrong.clone().unwrap();
    assert!(wrong.contains("on purpose") && wrong.contains("lib.rs"), "{wrong}");
    // Every plugin in the guide builds and is one Vinny takes.
    let guide = include_str!("../../../docs/Vinny Plugin Guide.md");
    let names: Vec<String> = guide.split("```rust\n").skip(1).map(|c| {
        std::fs::write(mine.join("src/lib.rs"), c.split("```").next().unwrap()).unwrap();
        let p = load(build());
        let r = p.running[0].borrow();
        assert!(r.row.wrong.is_none());
        r.row.about.name.clone()
    }).collect();
    assert_eq!(names, ["My First Plugin", "Shortcuts", "Calm Down", "Dice", "Word Count", "Pizza Watch"]);
    std::fs::remove_dir_all(home).unwrap();
}
