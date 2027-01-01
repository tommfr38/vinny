# Vinny Plugin Guide

This guide takes you from nothing to your own plugin running in Discord. You don't need to have programmed before. Set aside about half an hour for the first one, most of which is installing things.

Plugins are written in Rust, a programming language. You write a small text file, a program called `cargo` turns it into a plugin file, and you add that file to Vinny.

## 1. Install Rust

Open the Terminal app: press Cmd+Space, type Terminal and press Enter. Copy this line, paste it there and press Enter. If it asks a question, press Enter again to take the standard choice.

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

This comes from rust-lang.org, the makers of Rust. When it is done, close the Terminal window and open a new one. Then check that it worked:

```sh
cargo --version
```

You should see the word cargo and a number. Now add the part that makes plugin files:

```sh
rustup target add wasm32-unknown-unknown
```

You only do this step once.

## 2. Make a starter plugin

Press this button. Vinny makes a folder called Vinny Plugins in your home folder, with a small plugin in it that already works.

<!-- starter-button -->

There are two folders in it. The one called my-first-plugin is yours. The one called vinny-plugin belongs to Vinny and is what your plugin talks to, so leave it where it is.

## 3. Build it

Building turns your text into a plugin file. In Terminal, go to your plugin's folder:

```sh
cd ~/"Vinny Plugins/my-first-plugin"
```

Then build it:

```sh
cargo build --release
```

It is done when you see the word Finished. Now show the plugin file in Finder:

```sh
open -R target/wasm32-unknown-unknown/release/my_first_plugin.wasm
```

Copy it to your Desktop so that it is easy to find.

## 4. Add it to Vinny

Go back to My Plugins, press Add a plugin and choose my_first_plugin.wasm. It shows up in your list, switched on.

Try it in a chat where it doesn't matter. Type hello!! and send it. It arrives as HELLO!! because this plugin writes a message in capitals when it ends with two exclamation marks.

## 5. What the code says

Your plugin is the file lib.rs, in the folder src. You can open it in any code editor. Visual Studio Code and Zed are free. Don't use TextEdit or Word, because they can change your quotation marks into ones Rust doesn't understand.

This is the whole plugin:

```rust
use vinny_plugin::*;

#[derive(Default)]
struct MyPlugin;

impl Plugin for MyPlugin {
    fn about() -> About {
        About::new("My First Plugin", "Writes your message in capitals when it ends with !!")
            .by("Your name")
            .changes_sent_messages()
    }

    fn before_send(&mut self, _vinny: &mut Vinny, text: &str) -> Sending {
        if text.ends_with("!!") {
            Sending::Change(text.to_uppercase())
        } else {
            Sending::AsIs
        }
    }
}

vinny_plugin!(MyPlugin);
```

- The first line brings in everything Vinny offers.
- `struct MyPlugin` is your plugin. The line above it says it starts out empty.
- `about` is what the My Plugins page shows: the name, what it does and who made it. It also says what the plugin wants to do. Vinny only calls it for things named here, so without `changes_sent_messages` the next part would never run.
- `before_send` runs each time you send a message. `text` is what you typed. You answer with what should happen to it.
- `Sending::Change` sends something else, and `Sending::AsIs` sends what you typed.
- The last line hands your plugin to Vinny. Every plugin needs it, once, at the end.

## 6. Make it yours

Change "My First Plugin" to a name of your own, and change what it does. Then save the file, build it again and add the new file to Vinny the same way.

Vinny knows a plugin by its name. When you add one with the same name, Vinny asks whether it should replace the old one. It keeps what the old one had saved. Adding one with a new name puts it next to the others.

## 7. Plugins to copy

Each of these is a whole lib.rs. Copy one over everything in yours, build it and add it.

### Swap words as you send

Add as many lines with `.replace` as you like.

```rust
use vinny_plugin::*;

#[derive(Default)]
struct Shortcuts;

impl Plugin for Shortcuts {
    fn about() -> About {
        About::new("Shortcuts", "Writes out my abbreviations")
            .by("Your name")
            .changes_sent_messages()
    }

    fn before_send(&mut self, _vinny: &mut Vinny, text: &str) -> Sending {
        let new = text
            .replace("omw", "on my way")
            .replace("brb", "be right back");
        Sending::Change(new)
    }
}

vinny_plugin!(Shortcuts);
```

### Stop a message you would regret

`Sending::Stop` sends nothing and shows you why. Your text stays in the box, so you can change it.

```rust
use vinny_plugin::*;

#[derive(Default)]
struct CalmDown;

impl Plugin for CalmDown {
    fn about() -> About {
        About::new("Calm Down", "Stops long messages that are all capitals")
            .by("Your name")
            .changes_sent_messages()
    }

    fn before_send(&mut self, _vinny: &mut Vinny, text: &str) -> Sending {
        let shouting = text.len() > 20 && text == text.to_uppercase() && text != text.to_lowercase();
        if shouting {
            Sending::Stop("You are shouting. Take a breath first.".into())
        } else {
            Sending::AsIs
        }
    }
}

vinny_plugin!(CalmDown);
```

### Your own slash commands

This one adds /roll, which only you see, and /cheer, which sends a message. What you type after the command arrives as `text`. A command can run more than once if you wait before sending, so don't count with it.

```rust
use vinny_plugin::*;

#[derive(Default)]
struct Dice;

impl Plugin for Dice {
    fn about() -> About {
        About::new("Dice", "Rolls a dice and cheers")
            .by("Your name")
            .command("roll", "Roll a dice. Type how many sides it has")
            .command("cheer", "Cheer for someone. Type their name")
    }

    fn on_command(&mut self, vinny: &mut Vinny, name: &str, text: &str) -> Answer {
        if name == "roll" {
            let sides = text.parse().unwrap_or(6);
            let number = vinny.random(sides);
            Answer::OnlyMe(format!("You rolled {number} out of {sides}"))
        } else {
            Answer::Send(format!("Go {text}! 🎉"))
        }
    }
}

vinny_plugin!(Dice);
```

### A button when you right-click a message

```rust
use vinny_plugin::*;

#[derive(Default)]
struct WordCount;

impl Plugin for WordCount {
    fn about() -> About {
        About::new("Word Count", "Counts the words in a message")
            .by("Your name")
            .message_button("Count words")
    }

    fn on_button(&mut self, vinny: &mut Vinny, _label: &str, message: &Message) {
        let words = message.text.split_whitespace().count();
        vinny.toast(&format!("{words} words"));
        vinny.copy(&words.to_string());
    }
}

vinny_plugin!(WordCount);
```

### Watch for a word, and remember things

This one shows a pop-up when somebody writes the word pizza, and keeps count, also after Discord restarts.

```rust
use vinny_plugin::*;

#[derive(Default)]
struct PizzaWatch;

impl Plugin for PizzaWatch {
    fn about() -> About {
        About::new("Pizza Watch", "Tells me when somebody mentions pizza")
            .by("Your name")
            .reads_new_messages()
    }

    fn on_message(&mut self, vinny: &mut Vinny, message: &Message) {
        if message.mine || !message.text.to_lowercase().contains("pizza") {
            return;
        }
        let before: u32 = vinny.load("count").unwrap_or_default().parse().unwrap_or(0);
        let count = before + 1;
        vinny.save("count", &count.to_string());
        vinny.toast(&format!("{} said pizza! That makes {count}.", message.author));
    }
}

vinny_plugin!(PizzaWatch);
```

## 8. Everything a plugin can do

What you name in `about`:

- `.by("…")` and `.version("…")` say who made it and which version it is.
- `.changes_sent_messages()` has Vinny call `before_send`.
- `.reads_new_messages()` has Vinny call `on_message`.
- `.command("name", "what it does")` adds a slash command, up to 5. Use small letters, numbers and dashes.
- `.message_button("label")` adds a line to a message's right-click menu, up to 5.

What you can use inside the other parts:

- `vinny.toast("…")` shows a pop-up, at most 5 in 10 seconds.
- `vinny.copy("…")` puts text on the clipboard. It works in commands and buttons only.
- `vinny.save("name", "…")`, `vinny.load("name")` and `vinny.forget("name")` remember text for you, up to 64 KB.
- `vinny.random(6)` gives a number from 1 to 6.
- `vinny.now_ms()` is the time, in milliseconds since 1970.

A message has `text`, `author`, `author_id`, `mine`, `id`, `channel_id` and `server_id`. In `on_button` the author's name is empty, and `mine` is always false.

## 9. What a plugin can't do

Vinny runs every plugin in a closed box. It can't open files, use the internet, see your Discord login or open web pages. Settings of its own and changing how Discord looks aren't possible either, for now.

What a command shows only to you, and your buttons in the menu, always carry your plugin's name.

A plugin that crashes or takes too long is stopped, and your message is sent as you typed it. The rest of Vinny keeps going.

You can use other people's Rust packages, called crates, as long as they don't need any of those things.

## 10. When something goes wrong

- Terminal says command not found: cargo. Close Terminal and open it again. If that doesn't help, do step 1 once more.
- Terminal says can't find crate for core or std. You missed the last line of step 1, the one that starts with rustup target.
- Terminal shows error and a line number. Rust tells you which line it doesn't understand, and often how to fix it. Look for a missing bracket or semicolon first, and start with the topmost error.
- Vinny says the file wasn't made with the plugin kit. The last line, vinny_plugin!(…), is missing or has another name than your struct.
- Vinny says the name looks like its own. Names with Vinny, Discord or Clyde in them, and the names of Vinny's own plugins, aren't allowed.
- Vinny says the plugin stopped. Its card shows why, with the line in your file. Fix it, build it and add it again.
- Nothing happens. Check that the plugin is on, and that the part called `about` lists what you use. This is the most common mistake.
- A command doesn't show up. Another plugin or Discord itself may already use that name.

## 11. Share it

Send people the .wasm file. They add it the same way you did, and it works on any computer that runs Vinny. Send your lib.rs along too, so they can see what it does before they trust it.

To start another plugin, copy the folder my-first-plugin, give the copy a new name and change `name` in its Cargo.toml file. The plugin file gets that name, with dashes turned into underscores.
