# Decisions

## D1: Build on Sunbird first, own loader later (proposed)
Sunbird already handles injection, inline hooking, per-build locators, a QuickJS plugin runtime, DevTools, and safe mode ([[Research/Sunbird]]). Rebuilding all of that first would cost months, and keeping up with every Discord build is a full-time job.
→ Phase 1 ships Vinny as a TypeScript SDK + plugin pack running on Sunbird. The SDK hides the host, so a later `vinny-core` can replace Sunbird without changing any plugins.
**Started 2026-12-12** (owner said "start vinny").

## D2: TypeScript plugins, compiled in, no native plugins (proposed)
This mirrors Vencord's safety stance. Native code can read tokens and messages, so Vinny won't load it.

## D3: Themes are JSON tokens, not CSS
Phoenix renders through GPUI, so there is no DOM to style.

## Open questions
- Is Sunbird open source, and what are its plugin rules? (blocks D1)
- What exactly does `phoenix.discord` expose? (Phase 0 dump)
- Windows support: Sunbird has a Windows path too ("installing any Windows Discord build"). Does that need checking before we commit?

## D4: One Sunbird plugin that holds all of Vinny's plugins
Vinny ships as a single `vinny.js` with its own on/off switch per plugin, instead of N separate Sunbird plugins. That keeps Vinny one product with one update, the way Vencord works.

## D5: Don't duplicate Sunbird's catalog
Sunbird already ships about 70 WASM plugins (message-logger, silent-typing, translate, ...). Vinny should focus on plugins and features it doesn't have.

## D6: 100% Rust (owner requirement, 2026-12-12)
Vinny is written entirely in Rust. On Sunbird that means one **WebAssembly component** built against Sunbird's `sunbird:plugin@0.1.0` WIT, the same way Sunbird's own catalog is built. This replaced the first TypeScript version. If Vinny gets its own loader later (Phase 3), that's Rust too (a cdylib injected the way Sunbird does it).
- Supersedes D2 ("TypeScript plugins"). The safety stance still holds: plugins are compiled in, with no native plugins.
- The build tooling is Rust too (`cargo xtask`), not Node.

## D7: Vinny has its own menu (owner request, 2026-12-12)
Sunbird's settings for Vinny show one button, **Open Vinny** (with the logo). It opens a full Vinny page (`ui.open-page`) with Plugins, Themes and About tabs. Ctrl+Alt+V also opens it. There is **no donation page** (owner request).

## D8: Branding from `icons/`
The owner's art has a black background. `cargo xtask icons` removes it (alpha from brightness, un-premultiplied, so edges stay clean and the logo's eyes become cut-outs). Sunbird icons take SVG, so the PNGs are embedded in SVG `<image>` tags. *Unverified whether Phoenix's SVG renderer draws embedded PNGs; if not, the header still says "Vinny" in text.*

## D9: "All of Vencord": port what the API allows, track the rest
Vencord has 168 plugins. Each is tracked in [[Vencord Parity]]: ported, in Sunbird's catalog, queued, blocked (needs a hook Phoenix doesn't expose), or N/A (web/browser/DevTools/Electron). Vinny doesn't re-port what Sunbird's catalog already ships unless there's a reason to.
- Where Vencord uses a modal Phoenix can't draw, Vinny adapts: ServerInfo is `/serverinfo`, FriendInvites commands were hyphenated under Sunbird (since 2026-12-27 they have Vencord's names, `/create friend invite`).

## D10: Test the real component, not just the logic
`crates/harness` runs `vinny.wasm` in wasmtime behind a fake Sunbird. It caught two real integration issues during development. It can't prove what Sunbird's real host does (which routes are named what, whether SVG images draw); only Discord can.

## D11: Vinny = Vencord's features + Sunbird as the loader (owner, 2026-12-12)
Sunbird stays the loader. But Vinny must **not lean on Sunbird's own features**: every Vencord plugin that Sunbird's catalog happens to provide is re-implemented inside Vinny. Goal: be ready on day one when Phoenix is publicly released.
- (An own injector, `vinny-launcher` + `vinny-loader`, was built and verified by mistake, then removed. It's in git history at commit "Loader runs vinny.wasm…" if it's ever needed.)

## D12: Vinny hooks Phoenix itself; Sunbird only alongside (owner, 2026-12-12)
Supersedes D11's "Sunbird stays the loader". Vinny can't rely on anyone else: once Phoenix is public, Sunbird may not exist. So Vinny has its **own** launcher, loader and hook engine, running **alongside** Sunbird for now (the launcher inserts Sunbird's `libphoenix.dylib` and `libvinny_loader.dylib`; `VINNY_WITHOUT_SUNBIRD=1` runs Vinny alone).
- `crates/launcher` + `crates/loader` restored from git (commit 4bfda79).
- `crates/hook` (`vinny-hook`): Mach-O reader with LC_FUNCTION_STARTS, string→function locator (ADRP+ADD loads and `&str` pointers in data, e.g. Rust panic locations), arm64 inline hooks (patched page copy remapped over the original, so code never becomes non-executable), hook-point table (`points.rs`).
- Stages: (1) engine ✅ (2) narrow each hook point to one function and hook it read-only, verify in Phoenix (3) move Vinny's `Host` onto own hooks one feature at a time, unblocking 🔒 plugins (4) drop Sunbird.

## D13: Vinny is not a Sunbird plugin (owner, 2026-12-12)
"Alongside Sunbird" means both can be loaded in the same Discord process, never Vinny running inside Sunbird. `cargo xtask install` no longer copies `vinny.wasm` into Sunbird's plugins folder (and removes an old copy); it installs Vinny's own launcher + loader + `vinny.wasm` into `~/Library/Application Support/Vinny`. Until each feature is rebuilt on Vinny's own hooks, it's off, not borrowed from Sunbird. Order: (1) stop being a Sunbird plugin ✅ (2) own plugin interface `vinny:host` (3) gateway events from the own `gateway.apply` hook (4) requests, menu, UI, each on own hook points.

## D14: Vinny runs natively, not as WebAssembly (2026-12-12)
Step 2 ("own plugin interface") done by removing the interface: Vinny's core and plugins are compiled straight into `vinny-loader` and run on a "vinny" thread with a native `Host` (`crates/loader/src/native.rs`). No WIT, no wasm, no Sunbird glue: `sunbird.rs`, `wit/vinny.wit` and the fake-Sunbird harness are gone (`wit/sunbird.wit` stays only as a reference). Host calls without an own hook yet fail with "not on Vinny's own hooks yet", so those plugins stay off. Settings: `~/Library/Application Support/Vinny/storage.json`, edited with `vinny plugins | enable | disable` (applied live).

## D15: The log can't hold personal data (2026-12-12)
Every log line passes through `crates/loader/src/scrub.rs` before it's written: emails, phone numbers (also spaced), long digit runs (Discord IDs), token-like strings, URL queries, and the home folder path / macOS user name are replaced. Plugin messages (which can name people) never go to the log file, only stderr. Inspect mode shows only text that is part of Discord's own binary; anything from memory (your data) is logged as its length only. loader.log is 0600 and capped at 512 KB.

## D16: Vinny's settings pages ride on a hidden Discord page (2026-12-12)
Only a few settings pages go through a renderer Vinny can intercept. So a Vinny row switches Discord to the staff-only "Phoenix Dev" page (24) and Vinny replaces its content. Sunbird's pages appear to work the same way. Cost: the title needs its own override.

## D17: Choices made on the Plugins page wait for a restart (owner, 2026-12-12)
Like Vencord: a switch is saved at once but applied when Discord restarts, and the page shows "Restart required!". Changes made with the `vinny` command still apply live.

## D18: Vanilla Phoenix, no Sunbird (owner, 2026-12-13)
Vinny is tested and run on stable Phoenix alone (687742 then, 2.0.101652 from 2026-12-17: [[Research/Port 2.0.101652]], 2.0.101989 from 2026-12-22: [[Research/Port 2.0.101989]], 2.0.102170 since 2026-12-25: [[Research/Port 2.0.102170]]). Sunbird is no longer loaded, so every hook that used to chain in front of Sunbird's now hooks Discord's own function. Addresses live per build in `builds.rs` (stable and "Development 2026-12-12"), and as reviewed JSON tables in `builds/`. A build Vinny doesn't know runs with its pages off. Release order: signed tables → signed updates → string finders → installer last.

## D19: Some plugins apply their settings live (2026-12-13)
An exception to D17. Plugins listed in `LIVE` (`native.rs`: SilentTyping, CustomRPC, GameActivityToggle, since 2026-12-17 ClearURLs, TextReplace, SendTimestamps, and 17 more by 2026-12-24) apply switches, text and choices the moment they change, with no restart banner. They have to cope with being restarted at any time (`Runtime::set_option` restarts them). The rest still wait for a restart. The last three follow Vencord: there they need no restart, while Unindent and FakeNitro change Discord's code there and do, so in Vinny those two wait as well.

## D20: Change Discord's code only after checking what is there (2026-12-13)
When Vinny changes an instruction instead of hooking a function (first case: CustomRPC's Streaming, `mov w4, #4` → `#6` in Phoenix's activity check), it finds the place by strings and data, checks the exact instruction and the data it guards, and does nothing if either differs (`vinny_hook::inline::patch_word` refuses if the instruction isn't the expected one). A failed check is logged ("rpc: Streaming off: …"), never guessed around.

## D21: A fix can't depend on an unrelated plugin (owner, 2026-12-15)
Keeping your own deleted messages first needed your account id, which Vinny only learned from CustomRPC's Rich Presence handshake. The owner: "why is it dependent on customrpc". Replaced by hooking Discord's own message drop (`own_delete.rs`), which needs no account. Rule: if a feature only works while something unrelated is switched on, it isn't done. Ignore Self still needed your account from CustomRPC after that; fixed 2026-12-16 (D25): Vinny reads your account from READY itself (`account.rs`) and the Rich Presence source is gone.

## D22: Plugins say what to add to a menu and what to take out (2026-12-16)
One `MenuPlan` per menu opening: the items to add (`menu_item_visible`, `on_menu_item`) and Discord's element ids to take out (`menu_hidden`, plus `QUICK_REACTIONS` for the reaction row). Taken-out items are moved out of Discord's Vec first and then dropped with Discord's own item drop, so a bad drop can only leak, never free twice. The plugins answer within 60 ms or the menu opens as Discord built it.

## D23: Menu logs hold counts, never element ids (2026-12-16)
Part of D15. A DM menu's element ids include the username (`row-mute--<name>`), so Vinny logs how many items and separators a menu had and where Mark As Read was, never the ids or labels.

## D24: Vencord 1:1, and the owner's working rules (owner, 2026-12-14 to 2026-12-16)
Features match Vencord's look, names, order and placement exactly; any difference is written down. How Claude works on Vinny (no corners cut, research first, seen on screen, working solo) is in [[Master Prompt]].

## D25: Every plugin works on its own (owner, 2026-12-16)
The owner: "EVERY MOD WORKS SEPARATELY. THEY DONT LIKE EACH OTHER." Two rules:
- **No plugin needs another one switched on.** Anything several plugins need (your account, Discord's menus, the gateway) belongs to Vinny itself, not to a plugin. Your account now comes from READY (`account.rs`), not from CustomRPC.
- **A switched-off plugin leaves Discord as it was.** Its changes to Discord's code come off with it: CustomRPC's Streaming patch is applied only while CustomRPC runs (`rpc::streaming`). Passive hooks (menus, gateway, message rows) stay in place but do nothing for a plugin that is off.
Checked 2026-12-16 across every plugin: those were the only two couplings (CustomRPC → Ignore Self, CustomRPC's patch while off). Check this again for every new feature, with every other plugin switched off. Never leave a break of this rule as an "open item": fix it.
Found and fixed 2026-12-16 (night): MessageLogger's saved delete ids (`deleted-messages.json`) were loaded at hook install even with MessageLogger off, so rows could turn red with the plugin off. They now load only while it runs (`message_row::follow`) and every look goes when it stops. A plugin switched off live also gets `Plugin::undo()` (its effects to put Discord back); a settings restart doesn't call it.

## D26: Hover-toolbar buttons are a Vinny API, like menu items (2026-12-16)
Plugins declare toolbar buttons (`Ctx::hover_button(tag, label, icon)`), say per message whether one shows (`hover_button_visible`) and handle its click (`on_hover_button`). A button is Discord's own toolbar button (look, tooltip, hover, keyboard) with a kind byte Vinny keeps for itself (0xC0 and up), and its messages are caught before Discord's handler, so Discord never sees that kind. The loader never waits on the plugin thread while drawing longer than 5 ms: answers are cached per message and refreshed when its look changes or a plugin starts or stops. Toolbar parts are taken out by handing Discord a copy of its props with those parts off, never by writing Discord's own memory.

## D27: Two flags for a kept delete (2026-12-16)
`deleted` (MessageLogger kept it; Vencord's `m.deleted`) and `plain` (its highlight toggled off). Up arrow follows `deleted` only, as Vencord's patch; the red and the toolbar follow `deleted && !plain`, as Vencord's `.messagelogger-deleted` class.

## D28: A message is never lost or changed by accident (2026-12-17)
The send and edit hooks ask the plugins before Discord's own function runs, and only for a text the user is sending. Any doubt (unknown build, an answer later than 250 ms, a panic in Vinny) sends what was typed. A plugin that drops a message leaves the box, the reply and the files as they were. With no plugin for sends on, the hook makes one check and calls Discord's function.

## D29: Plugins ask Discord's own cache, they don't keep a copy (2026-12-17)
READY comes nearly without servers, channels and emoji on 2.0.101652. FakeNitro therefore asks Discord's cache at the moment of sending (which emoji, which server it belongs to, your Nitro, your permissions here: `emoji_facts.rs`), with Discord's own lock held and every offset guarded. If something can't be read, the text stays as it is. No account event (which carries your e-mail and phone) goes to FakeNitro any more.

## D30: Settings from an older Vinny are converted when read and saved in today's form (2026-12-17)
`Plugin::upgrade` converts them in memory at every start. Saving any setting of that plugin writes the converted ones with it and takes the old key away, so nothing is converted twice.

## D31: DeepL and Kagi stay untested with a real key (owner, 2026-12-23)
"nobody will use it so thats why". They were seen with a stand-in server and the services' real refusals ([[Research/Translate DeepL and Kagi]]).

## D32: Hidden channels are shown without names (owner, 2026-12-24)
"port it. nameless." Discord no longer sends the names of channels you can't view, so they show as "No Access", as in Vencord today ([[Research/Show Hidden Channels]]).

## D33: Small on/off changes share one host call (2026-12-24)
A plugin that only switches something of Discord's on or off is a module with `set(on)` and `install`, reached through `Host::tweak(id)` and the `TWEAKS` list, not a host call of its own ([[Research/Easy Ports]]).

## D34: Fifteen plugins, then the release work (owner, 2026-12-28)
No more open-ended plugin batches: the 15 most important, then the official Discord Phoenix, mods by anybody (added 2026-12-29), Linux, Windows, release ([[Roadmap]]). The 15 were done on 2026-12-29.

## D35: usrbg and decor aren't ported (owner, 2026-12-29)
usrbg was taken out again, and decor's owner said no. Vinny gets a simpler alternative of its own for each, later.

## D36: Vinny goes into Discord's own Phoenix (2027-01-01)
`vinny patch` names Vinny's library in Phoenix's executable and signs the app again; `vinny unpatch` puts Discord's untouched build back ([[Research/Official Phoenix]]). This ends the rule that Discord's app is never changed: only the downloaded Phoenix is (owner's choice), never `/Applications/Discord.app`, and only after a checked copy is kept. Vinny doesn't hide from Discord's integrity labels.

## D37: Plugins by anybody are closed-in WebAssembly files (2027-01-01)
Written in Rust with Vinny's kit, run by an interpreter with nothing to call ([[Research/My Plugins]]). Native libraries would have Discord's full rights, login included. No internet for them, for now (owner). Nobody reviews them: each person adds plugins for themselves (owner), after a warning they accept once.

## D38: An unknown Discord gets a whole new Vinny, not a table (2027-01-01)
155 loader files hold addresses of one Discord build, so a downloaded table alone can't make Vinny work on the next one. When Vinny doesn't know the Discord it runs in, it says so and installs its own next signed release, even with "install by itself" off. Only turning off both update switches stops that.

## D39: Without a Developer ID, a certificate made on the Mac (2027-01-01)
It keeps Discord signed in across patches ([[Research/Official Phoenix]]). Its key stays in Vinny's folder, which only its macOS account can open. Nothing trusts the certificate.

## D40: Backups leave out My Plugins (2027-01-01)
Somebody else's backup would bring code along without the warning. The backup page says so.

## D41: macOS counts as done (owner, 2027-01-01)
The tests still missing don't hold up the next step: a call with somebody else, the camera, a real screen share, another Mac, and an update from a GitHub release. None of them has been run, so a bug there would be new. Next is Linux ([[Roadmap]]).
