# My Plugins

Plugins by anybody, built 2027-01-01 ([[../Decisions]] D37, [[../Roadmap]] step 3). Each is one WebAssembly file that the user adds on the page Settings → My Plugins. The guide for makers is `docs/Vinny Plugin Guide.md`, also shown on that page.

## How it works
- `crates/plugin` (`vinny-plugin`) is the kit authors build with: `About`, the `Plugin` trait, `vinny_plugin!`. No dependencies, so a first build takes a second and needs no download.
- `wire.rs` is how the two sides talk: a list of names with values. Unknown names are passed over, so old plugins keep working. `API` only goes up if that breaks.
- `crates/loader/src/my_plugins.rs` loads the files in `wasmi` and runs them all behind one built-in plugin that the Plugins page doesn't list. `my_plugins_page.rs` is the page and draws the guide.
- Files: `my-plugins.json` (the agreement and the list) and `my-plugins/` (each plugin and what it saved), in Vinny's folder. Backups leave them out on purpose ([[../Decisions]] D40).
- "Make a starter plugin" writes `~/Vinny Plugins` with the kit and a working plugin. It never writes over the user's own plugin there.

## What keeps a bad one in
- No imports at all: a file that asks for anything is refused. So no files, internet, login or opening of pages.
- 32 MB of memory; 30 million steps for a command or button (up to 50 ms), 5 million for each message. More than 1 second of work in 10 seconds stops it.
- wasmi's strict limits on files. Without them a made-up 1 MB file took 1.1 s to read, before steps count.
- A crash sends the message as typed, stops only that plugin, and its card says why.
- Pop-ups, private answers and menu buttons carry the plugin's name. Names that look like Vinny's, Discord's or Clyde's are refused, as are invisible letters.
- The clipboard only after a command or button. Replacing a plugin of the same name asks first.

A plugin that reads new messages and changes sent ones could hide something in a message you send. The warning and the card say what it may do; nothing more stops that.

## Seen in Discord (2.0.102170)
The warning, adding, a refused file, replacing, switching, removing; a changed, a stopped and a crashing message; a command that sends and one that only you see; the menu button with the clipboard; the pop-up for a new message; a restart that remembers it all. The starter was built with the guide's own commands, and a test builds every plugin in the guide.

Not seen: 64 plugins at once, two accounts, a plugin with Auto Translate on.

## The guide's logo
Made by the owner: `icons/vpg.png`. Its art isn't in the middle of the file, so `cargo xtask icons` crops it to the art and centers it (`icons/out/vpg-logo-288.png`).

## Later
- Settings for a plugin, and changing how Discord looks.
