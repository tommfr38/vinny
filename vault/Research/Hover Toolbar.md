# Message hover toolbar (stable 687742)

> [!warning] Offsets here are from stable **687742**, which is gone. For 2.0.101652 see [[Research/Port Rows]]. How it works and how to find it again still hold.

Research by a subagent, 2026-12-16: static reading of the binary, plus the integrator's live lldb results (marked [L]). Offsets are from __TEXT vmaddr 0x100000000. Hash guards are `(start, end, FNV)` from `vinny-locate --hash`. Confidence: **[V]** read in the code, **[L]** seen live, **[G]** guess. Read [[Research/Message Menu]] and [[Research/Context Menus and Clearing]] first.

Goal (MessageLogger, as Vencord): on a message drawn as deleted, none of Discord's hover-bar buttons, separators or quick reactions, only the plugins' buttons (no bar at all if there are none). On any message, the plugins' buttons (Vencord's `messagePopoverButton`) after the quick reactions and their divider, before Add Reaction, with Discord's own look and tooltip. A click reaches Vinny with the message id.

**Wired in and seen on screen (2026-12-16 night)**: `crates/loader/src/hover_bar.rs`, installed from `lib.rs` next to `message_row::install`. The integrator added panic guards (Vinny's part never unwinds into Discord's draw; a failure falls back to Discord's bar, or drops the one message in the deliver). Results: [[Log/2026-12-16]] and "Seen on screen" below.

## What draws the bar
- **Source:** `discord-desktop-chat-timeline-view/src/hover_bar.rs` (path string `0xf7b585a`). Ids: `react`, `edit`, `reply`, `hover-bar:reply`, `forward`, `thread`, `view-…`, `official`, `publish`, `delete`, `more`, `quick-emoji-{}-{}`, `rule`, `hover-bar`, `msg-bar-{}`, `bar-{}-{}`, `bar-{}-{}-text`. **[V]**
- **Builder `0x45529b0 (x0 = &props, x1 = theme table, w2 = scale byte) -> box`.** Called once per draw, from `0x3c15e60` in the desktop row renderer `0x3c13f38`, only while the row is hovered (`[sp+0xbc]` bit 0 and other flags; else the no-bar branch `0x3c15e8c`) **[V]**. It runs inside the row draw `0x3bdb734`, whose `around` hook Vinny already has: backtrace `0x3c15e64 ← 0x3d1ae34 ← … ← 0x3bdb9cc` **[L]**. About 2 calls a second while a row is hovered (59 in 30 s) **[L]**, so the hook must stay cheap. The caller always does `child(row, bar)` (`0x6e238` = `mov x0,x20; b 0x540aedc`) **[V]**, so a replacement must return a real box.
- **`props`** (on the caller's stack at `sp+0x600`; built at `0x3c15d18..0x3c15e1c`; dropped by `0x3b0816c` after the call; **0x70 bytes**, last field the byte at +0x6a) **[V]**:
  - quick reactions: a Vec at +0x0 cap / +0x8 ptr / +0x10 len, 0xf0-byte items **[V]**
  - extras: a Vec of 1-byte kinds at +0x18 cap / +0x20 ptr / +0x28 len (copy id, copy link, configure, mark unread, bookmark, pin, thread, reply-self; shown by `0x4508374`) **[V]**. When Discord shows them: [G] (Shift held).
  - **+0x38 message id** **[L]** (the hovered message's id: the same id Discord's edit path used for that message). +0x40: a float, the bar's top offset (−25.0 live) **[V]**/**[L]**.
  - buttons, each byte 0 = left out **[V]**: +0x31 quick reactions and the `rule` divider (both), +0x32 thread, +0x33 view thread, +0x34 delete, +0x35 "...", +0x44 react, +0x45 edit, +0x46 reply, +0x49 forward, +0x61 official (+0x65 picks set/unset). **+0x69 publish: 2 = left out**, 0/1 = "Publish"/"Published" (`0x4526224`: `cmp w8,#2; b.eq skip`).
  - +0x4c set: a different bar `0x4552228` is built instead (it has `delete`, `confirm-ok`, `dialog-confirm`; a delete confirmation [G]). It was never hit live **[L]**.
  - +0x4a, +0x68, +0x6a: the tail's state (keep the bar shown while something is open). **+0x6a = the kind of the button whose popover is open, 0xff = none** **[L]** (live: +0x68 = 1, +0x69 = 2, +0x6a = 0xff on own messages).
- **Order inside** **[V]**: pill `0x4552c68(theme, byte)` (new box, background, radius) → extras `0x4508374` → quick reactions `0x4507bd4` → divider (`rule` box, added by `0x47cebe8` if non-null) → react `0x4525000` → edit `0x4525094` → reply `0x4525154` → forward `0x4525214` → thread `0x45252c0` → view thread `0x4525360` → official `0x4525410` → publish `0x4526224` → delete `0x452551c` → **"..." `0x45255d8`** → `0x452e4a4` (style) → `0x4508c14(pill, id)` (the bar's own hover message, variant 58) → id `msg-bar-{id}` (`0x540adf8`) → tail: `0x452e740`/`0x452e7b0`, then **the wrapper `0x4552d18`** (via `0x458b9a0` = `ldr s0,[props+0x40]; b 0x4552d18`).
- **Wrapper `0x4552d18`** (x0 = pill, s0 = top): a new box with id `hover-bar` and a11y label "Message Actions" (`MESSAGE_UTILITIES_A11Y_LABEL`), positioned absolute (`+0x275 = 1`), top = s0 × scale, then `child(wrapper, pill)`. It returns the wrapper. **[V]** This is the box `0x45529b0` returns. (An earlier version of this note called it the "..." button: wrong.)
- **On screen** (own message, server channel) **[L]**: [3 quick reactions] | divider | [Add Reaction, Edit, Forward, "..."]. Live flags: +0x31 = 1, +0x35 = 1, +0x44/+0x45/+0x49 set.

## Buttons
Each adder (`0x45268b8` etc. pass `&flag` and `ctx`) **[V]**: if the flag is 0 (2 for publish) return the pill. Otherwise translate the label (`0x62ce8d4`), build the button, then `pill = 0x540aedc(pill, button)`.

| Button | Adder | Flag | Id | Icon | Kind |
|---|---|---|---|---|---|
| Add Reaction | `0x4525000` | +0x44 | `react` | 0x205 | 0 |
| Edit | `0x4525094` | +0x45 | `edit` | 0x1e5 (= menu Pencil) | 1 |
| Reply | `0x4525154` | +0x46 | `reply` | 0x16 | 2 |
| Forward | `0x4525214` | +0x49 | `forward` | 0x18 | 5 |
| Thread | `0x45252c0` | +0x32 | `thread` | 0x274 | 3 |
| View thread | `0x4525360` | +0x33 | `view-…` | 0x271 | 4 |
| Mark/Unmark official | `0x4525410` | +0x61 | `official` | 0x250/0x24f | 6 |
| Publish | `0x4526224` | +0x69 ≠ 2 | `publish` | 8 | 7 |
| Delete | `0x452551c` | +0x34 | `delete` | 0x281 (= menu Trash) | 0xf (danger) |
| "..." | `0x45255d8` | +0x35 | `more` | 0x1a0 | 8 |

All **[V]**. The bar numbers icons as the menus do (Pencil 0x1e5 and Trash 0x281 match), so **Clock = 0x88** for a history button.

- **`0x452900c (ctx, id, id_len, icon, &label, kind) -> box`** (80 B): `env = *ctx`. It rebuilds the spec `{label SharedString 24 B (moved in), id, icon u16 @+0x28, 0 @+0x2a (danger), kind @+0x2b, 1 @+0x2c}` and calls `0x4528c74(env, id, len, icon, &spec, kind, w6 = 0, w7 = 1)`. **[V]**
- **`0x4528c74`** (920 B) **[V]**:
  - colours from the theme (`env[1]`: +0x6b0/+0x6b4/+0x694/+0x68c; danger w6 → +0x3f4; kind 8 with props+0x4b → +0x6ac/+0x698); size 28, icon 20, padding 6.
  - **w7 = enabled**: `builder+0x102 = !w7` (a disabled button). Only with w7 = 1 does it attach the messages, the selected state and the factory.
  - `bar-{id}-{button id}` / `bar-{id}-{button id}-text`: formatted from `&msgid` and the button's id string. **The kind is never formatted.**
  - selected = `*env[3] == kind` (`0x452e82c`).
  - It returns a wrapper box W (id, tooltip from the label via `0x4504a58` + `0x540aefc`) holding the IconButton box.
- **`env`** (on `0x45529b0`'s stack, `ctx = &env`): `{&props, theme, &message id, &open kind (props+0x6a copy)}` **[V]** and **[L]** (at `0x4525000`: `[env] = props`, `[env+8] = theme`, `[[env+0x10]] = id`, `[[env+0x18]] = 0xff`).

## The messages a button sends
Everything a bar box sends is a `discord_desktop_app_api::ui::message_row::MessagesMsg` (`Rc<dyn Any>`, data 0x88 bytes). Rc data: `+0x0 = 150` (the bar's group), `+0x8 = variant` (0x8000_0000_0000_00NN), `+0x10 = message id`. They reach **`0x3d37de8 (x0 = &handler, x1 = &Rc<dyn Any>, x2 = window, x3 = app)`**, which downcasts with `0x450cd38` → `0x458c244` (TypeId `0x31d190384f093f06_8e67e76c08fc06cf`) and aborts on any other type, then tail-calls the handler. **[V]**; the deliver getting the bar's messages: **[L]**.

- **Variant 50 (0x32) = the click.** `{150, …32, id, kind @+0x18}`, made by `0x4528c74` → `0x45326f0` and kept by the IconButton (`0x5b0f10c`, "icon-button-zoom") at **box data +0x90**, the same slot as the panel's click setter `0x41b5414`. The IconButton also binds it to the keys "Enter" and " " (`0x58e058c`). **[V]** One mouse click on Edit gave exactly one variant 50 (kind 1), dispatched from `0x59fbd2c` (mouse up) **[L]**.
- **Variant 57 (0x39) = the button's bounds, on every layout.** The factory closure `0x4527b50` (`Rc<dyn Fn>` vtable `0x113a57750`, set by `0x450785c` at `(*(box data+0x70))+0x1e0`) gets 16 bytes of f32 bounds and makes `{150, …39, id, bounds 16 B @+0x18, kind @+0x28}` **[V]**. It runs on layout/prepaint for every button, in order **[L]** (e.g. x 712, y 841, 28 × 28), from the effect flush `0x6af5e8c`. **It is not a click.**
- **Variant 58 (0x3a)** = the pill's hover in/out: `0x4508c14` sets a closure (`0x4527c58`, captures only the id) that makes `{150, …3a, id, bool}` **[V]**. Live: +0x28 = 1 on hover **[L]**. It carries no kind.
- **Which messages carry a button's kind** **[V]**: scanning `0x4400000..0x4700000` for every `150` + `0x8000…` variant construction finds, besides 50 and 57, variants 0x31, 0x1a, 0xd, 9, 0x21, 0x1d, 0x1e (quick reactions, emoji and others). None of them is made by `0x452900c`/`0x4528c74`. The only things that touch `kind` in a button's path are: `cmp kind, #8` (twice), `cmp kind, *env[3]`, `kind == 8` passed as a bool to `0x4526a94`, and copies into variants 50 and 57. No `match` on kind runs outside Discord's handler behind the deliver.
- **The vtable is not a type test** **[L]**: the deliver also got MessagesMsg with vtable `0x1139c2e28`. That is a duplicate vtable with its own drop and type_id (`0x3b157a8`, `0x3c55abc`) **[V]**. Test the type with Discord's own downcast `0x458c244(&Rc<dyn Any>) -> data or null` (it calls the type_id slot with x8 = result, then compares the TypeId).
- **"..." path** **[L]**/**[V]**: the "..." click (kind 8) is handled by the messages view. That emits an event; a gpui subscription (`0x398a174`, effect flush) runs `0x3cde814` → `discord_desktop_workspace::message_menu::MessageMenu` (`0x3c570f4`/`0x3c57670`) → "Message Actions" `0x3c1f3dc` → menu host → the menu builder `0x3c1da38`. `MessageMenu` opens the menu. It is not part of the bar and builds no bar buttons. `0x3c1d780`/`0x3b76464` are not the bar's path **[L]**.

## Vencord
`src/plugins/_api/messagePopover.ts` inserts `_buildPopoverElements(Button, message)` right after the quick-reaction fragment, before `showReactButton ? ReactButton : null`. `messageLogger.css` on `.messagelogger-deleted` hides every toolbar `[role="button"]` except `[aria-label="Clear history"]`, and every separator. MessageLogger's button is "Clear history" with `HistoryIcon`, shown when the message is deleted, was edited, or has deleted attachments. **[V]** (GitHub). In Phoenix the same place is after the divider (`0x47cebe8`), before the react adder.

## Approach (hover_bar.rs)
1. **Replace `0x45529b0`** (`inline::install`):
   - read `id = props+0x38`, `hide = message_row::drawn_deleted(id)` and `buttons = native::hover_buttons(subject)` (kind Message, message id; channel left None);
   - not hidden and no buttons: call the original (the common path; `hover_buttons` returns at once while no plugin has a button);
   - hidden and no buttons: don't call the original; return an empty box placed absolutely (panel's `new` + `style.absolute()`), so no bar shows **[G]: an absolute, zero-size, empty box takes no room and catches no mouse**;
   - otherwise: put the plan (id, buttons) in a thread-local. If hidden, call the original with a **bitwise copy** of the 0x70-byte props where every flag above is "none" (+0x69 = 2, extras len 0, +0x4c = 0). Discord only borrows the props, the copy owns nothing and is never dropped, and Discord's own props are never written. So Discord builds none of its buttons, the divider or the quick reactions; nothing of Discord's is made, so nothing needs freeing.
2. **Replace the react adder `0x4525000`** (its only caller is `0x45268b8`): if the thread-local plan is for this bar (`[[ctx]+0x10]` = the plan's id), add each plugin button to the pill, then call the original. Vinny's buttons land after the quick reactions and divider, before Add Reaction, as in Vencord. On a hidden message they are the only children.
3. **Each plugin button** = Discord's `0x452900c(ctx, id, len, icon, &label, kind)`: the same look, hover, tooltip ("Clear history"), keyboard and size.
   - `label` = a static SharedString (tag 24), moved in; it has nothing to free.
   - `id` = `vinny-hover-{tag:08x}`, made once per tag and kept (Discord may keep the pointer).
   - `kind` = a reserved byte **0xC0 + slot** (one slot per plugin tag, 63 at most, so 0xC0..0xFE). Discord's kinds are ≤ 0xf and 0xff means none **[V]**, so a reserved kind never equals `*env[3]` and never equals 8.
4. **Replace the deliver `0x3d37de8`**:
   - `data = 0x458c244(msg)` (Discord's TypeId test); if null, it is not a MessagesMsg, so call the original (which aborts as it always did);
   - if `data[0] == 150` and the variant is 50 (kind @+0x18) or 57 (kind @+0x28), and kind ≥ 0xC0 and ≠ 0xff, it is Vinny's: variant 50 → `native::hover_click(tag, subject)`, variant 57 → dropped. Either way, return without calling Discord's handler;
   - everything else → the original.
   So **Discord's code never sees a reserved kind**. The message stays borrowed; Discord's caller drops it.
   - Why this and not panel's own message type: Discord's button only looks enabled with w7 = 1, and that always attaches both messages to the inner IconButton box, which W doesn't expose without box-children layout surgery. Catching Discord's own type before the handler needs no Vinny allocation and frees nothing of Discord's.

Every mod works separately: with MessageLogger (or any button plugin) off, `drawn_deleted` is false and `hover_buttons` is empty, so the bar is Discord's own.

## Hash guards (all in hover_bar.rs)
Called or replaced:
- bar `(0x45529b0, 0x4552c68, 0x8b8f30506244d902)`
- react `(0x4525000, 0x4525094, 0xb225764b8bc74396)`
- button `(0x452900c, 0x452905c, 0x9a66c73db0506407)`
- icon_button `(0x4528c74, 0x452900c, 0xbe7876808d22e99e)`
- factory `(0x4527b50, 0x4527bb0, 0x857ff23d2be15c84)`
- attach `(0x45326f0, 0x4532778, 0x300ea97a98714f35)`
- deliver `(0x3d37de8, 0x3d37e3c, 0xc99c59593c2346ff)`
- child `(0x540aedc, 0x540aefc, 0xdbe7d09b51494751)`
- new `(0x5b84694, 0x5b84774, 0xa3abf9808ef390ec)`
- style `(0x41b4358, 0x41b43f0, 0x1e421d6e5653348b)`
- downcast `(0x458c244, 0x458c2ac, 0x52532ddac39f04b4)`

Relied on:
- the row renderer / props layout `(0x3c13f38, 0x3c1669c, 0x23ea5d1e51a9c218)`
- extras `(0x4508374, 0x4508714, 0x6777e7f7dcac1ccb)`
- quick reactions `(0x4507bd4, 0x4508188, 0xca96e24e8adf1222)`
- edit `(0x4525094, 0x4525154, 0x79bef31b4a406fe6)`
- reply `(0x4525154, 0x4525214, 0x1b61a845721ab866)`
- forward `(0x4525214, 0x45252c0, 0xb419f04652d9aed9)`
- thread `(0x45252c0, 0x4525360, 0x7cfab8b475613fe3)`
- view thread `(0x4525360, 0x4525410, 0x208456774947b2b2)`
- official `(0x4525410, 0x452551c, 0xa73d640ab830e58e)`
- publish `(0x4526224, 0x452632c, 0x4f32aaf764f65467)`
- delete `(0x452551c, 0x45255d8, 0x67d87173c6e1b1f0)`
- "..." `(0x45255d8, 0x4525670, 0xe8bddce73c65ccf1)`
- factory setter `(0x450785c, 0x45078e0, 0xb1d99ee5cde2f427)`
- the bar's hover message `(0x4508c14, 0x4508c88, 0x4d863b34da75e07f)` and its closure `(0x4527c58, 0x4527ca8, 0x7f538bd47b1a9311)`

Other addresses in this note (not used by hover_bar.rs): pill `0x4552c68`, wrapper `0x4552d18`, IconButton `0x5b0f10c`, the other bar `0x4552228`, MessagesMsg vtable `0x113a57840` (drop `0x451cf00`, size 0x88, type_id `0x453adfc`).

## Wiring (done)
In `crates/loader/src/lib.rs`: `mod hover_bar;` and, next to `message_row::install` (it needs neither `builds::choose` nor `ui::enabled`):
```rust
match hover_bar::install(&m, slide) {
    Ok(()) => log("hooked the message hover toolbar: plugin buttons, and deleted messages without Discord's"),
    Err(e) => log(&format!("hover toolbar off: {e}")),
}
```
`install` checks every guard first, then `points::hookable` on the three replaced functions. It installs the deliver first, then the react adder, then the bar; each replacement passes everything else through. On any mismatch nothing is hooked and Discord is untouched.

## Hook recipe: what to confirm live, in order
Already confirmed **[L]**:
- `0x45529b0` runs on hover with `props+0x38` = id;
- one click sends one variant 50;
- 57 is the bounds, sent on every layout;
- the env layout;
- `0x4552228` is not hit.

After wiring, with MessageLogger on and every other plugin off:
1. Hover an ordinary message with no history: Discord's bar exactly as before (the original path).
2. Hover a message with edit history: [3 quick reactions] | divider | [Clock "Clear history", Add Reaction, Edit, Forward, "..."]. Hover the clock: Discord's tooltip "Clear history" and its hover background.
3. Click the clock: one `hover toolbar: a plugin button was clicked` line, MessageLogger clears the history, and Discord does not abort. lldb, if in doubt: `b +0x450cd38` (Discord's downcast-or-abort, reached only through the original deliver) must not hit for a message whose kind byte is ≥ 0xC0.
4. Tab to the clock and press Enter: the same click (variant 50 through the keys).
5. A drawn-deleted message: only [Clock]. No quick reactions, no divider, no "..." and no empty pill gaps. Turn the deleted highlight off ("plain"): Discord's full bar comes back.
6. A drawn-deleted message with MessageLogger's button not offered (no plugin buttons): no bar at all.
7. MessageLogger off: Discord's bar everywhere. Click Edit, "..." and React: they work as before (the deliver passes them on; "..." still opens the menu through MessageMenu).
8. Leave a row hovered for a minute: no stutter. The bar hook runs about twice a second.

lldb checks if something looks wrong:
- `b +0x4525000` → `[[x2]+0x10]` must equal the plan's id.
- `b +0x452900c` → x5 is the reserved kind, w3 = 0x88.
- `b +0x458c244` returns non-null for the bar's messages.

## Seen on screen (integrator, 2026-12-16 night)
Recipe steps 1, 2, 3, 5, 6 (research launch with `VINNY_ROW_FAKE_EDITS`) and 8 (mouse sweeps) passed, with the owner's five plugins and with MessageLogger alone, in #test-channel and in the alt DM. Step 4: Shift+Tab from the message box reaches the bars (Tab alone stays in the message box); a kept delete's bar takes focus only on the clock; Enter on the clock cleared the history like a click. Step 7: with MessageLogger off (restart) Discord's bar was seen unchanged; the clicks on Discord's Edit, "..." and Add Reaction were made with MessageLogger on (pid 21685), on an ordinary message and on a row with the clock, and all worked (the deliver passes Discord's kinds through either way; the picker opened in the same place on both rows).
- Two bars can be up at once (one keyboard-focused, one hovered). The shape log line is written once per shape per process, so that can't grow the log each frame. Shift held: the edited message's bar grows Discord's extras (Copy ID, Link, Mark Unread, Bookmark, Pin, Thread, Reply) with the clock still before Add Reaction; the kept delete still shows only the clock; `+0x4552228` not hit and `props+0x4c` stays 0 [L]. The Vencord client next to Vinny shows the same single button on the same kept delete (HistoryIcon there, Discord's clock here).

## What can go wrong
- The hidden bar's spacing: Discord's pill keeps its padding with one child; that should look like Vencord's single-button bar [G].
- An announcement channel with the publish state set: +0x69 is set to 2 in the copy, not 0 (0 would show "Publish") **[V]**.
- More than 63 plugin button tags: the rest aren't shown (logged once).
- `0x4552228` (+0x4c, never seen live) has no Add Reaction, so the plugins' buttons are not added there on non-hidden messages. Hidden messages force the normal bar (+0x4c = 0 in the copy). [G] on what +0x4c is.
- The first hover of a message may wait up to 5 ms for the plugins' answer (`native::hover_buttons`); a later answer redraws the row (integrator's code).
- If Discord's handler ever needed variant 57 for every button (e.g. to place a popover), dropping it for Vinny's buttons only affects Vinny's buttons, which open no popover.

## Open questions
- `+0x4c` (the other bar, `0x4552228`): when Discord sets it [G: delete confirmation]. It was never hit while hovering or clicking.
- Shift shows a longer bar (seen on screen 2026-12-16 night, `props+0x4c` stays 0 [L]); that its extra buttons come from the extras Vec (`props+0x18`) is still [G] (`props+0x28` wasn't read during Shift). Either way the kept delete showed only the clock with Shift held.
