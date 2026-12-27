# Message Click Actions: the clicks (stable 2.0.101989)

Which message a click was on, for `crates/loader/src/message_click.rs`. Plan: [[Message Click Actions]]. **[V]** read in the frozen build, **[G]** guess. Nothing here was seen live yet: see the last section. Offsets are from the image base; `(start, end, hash)` are the guards.

## Where Vinny listens
- [V] The chat's row view draws itself with `+0x39491c4` (`message_row.rs`'s hook) → `+0x3ac53f0` → row kit `+0x3d740d4` → the message renderer `(0x67317a0, 0x6733d34, 0x12885f66abbc1e8d)`, all in one call.
- [V] The renderer returns a column: an optional divider first (kit slot `+0x188`, added at `+0x6731ebc`), then the message's own box (added at `+0x67334f8`), then what kit slot `+0x1a8` gives. So a listener on the whole row would also catch the day and "New" dividers. The message's box doesn't hold them.
- [V] The message's box gets its hover handler from `(0x66a69f8, 0x66a6aa0, 0x38c5830785775911)`: `(box, &closure) -> box`, called once in the whole binary, at `+0x67331e4`. The closure is 0x60 bytes with the **message id at `+0x58`** (`ldr x24,[x22]` at `+0x6733168`, `str x24,[sp,#0xf58]` at `+0x67331a8`, `x22` = view data `+0x7f8`). `+0x65e22d4` puts it in the `Interactivity` at `+0x4c0` (`hover_listener`).
- Vinny probes that function and adds two listeners to the same box: box and id come from one call, so they can't belong to different messages. The id must also be the id of the chat row being drawn (`row + 0x88`), else no listener.
- [V] Every path through the renderer passes there (one `ret`; no branch from before `+0x6733008` jumps past it): grouped messages and system messages too.
- No box is added and no style changes, so the layout is untouched.

## gpui's mouse events
- [V] `Interactivity`: listener lists `(cap, ptr, len)` of 16-byte `Box<dyn Fn>`: mouse down `+0x198` (Discord's own right-click listener for this box is pushed there by `+0x65e1c70`), mouse up `+0x1b0`. Turned into window listeners by `(0xab33400, 0xab355cc, 0xe46488e123f9f3ef)`. `Vec::push` is `(0xdc0fcf8, 0xdc0fd74, 0x344e7e61cdeed240)`, as `ui.rs` uses.
- [V] A listener is called `(data, &event, phase, &hitbox, window, app)`; phase 1 = capture, 0 = bubble (`+0x66ae1e8`: Discord's own on the same box). Bubble runs in reverse paint order: what is inside the message first, the message's box after it.
- [V] Event: x `+0`, y `+4` (f32), click count `+8`, button `+0x10` (2 left, 3 right), Shift `+0x13` (text selection extends with it, `+0x9eab0ec`). Ctrl `+0x11` [G: gpui's order, which Shift's place fits].
- [V] `stop_propagation` = byte `app + 0x5f0` set to 0. Dispatch: `(0xaa09bd4, 0xaa0a664, 0xb8cab3c3b9f72ece)` in the build of then; in 2.0.102170 it is `(0xaa0b31c, 0xaa0c0a8, 0xbda4fecc49bdab6d)` [V].
- [V] Hovered: `(0xa9ede7c, 0xa9edf3c, 0x863983e2a81cd66e)`, `(&hitbox, window) -> bool`; something that blocks the mouse on top makes it false.
- [G] macOS: gpui turns Ctrl+left click into a right click, so Ctrl never arrives with a left one. With "require a modifier" on, Shift is the one that works. A web page on a Mac gets no click for Ctrl+click either.

## What else handles a click
- [V] A Discord UI (leyline) box with a click handler: `(0x9c0b980, 0x9c0bd10, 0x2fae1e2ae1350a7a)` takes the release in capture and, in bubble, **stops it** (`+0x9c0bba0`) and then calls the handler. Its press side `(0x9c0b600, 0x9c0b980, 0xccaa95c1fd785e69)` doesn't stop a left press.
- [V] Boxes inside text (`mana-gpui/src/inline_box.rs`) with a click handler: release `(0x9ea231c, 0x9ea2574, 0xb76f69501904d6db)` stops it (`+0x9ea24a0`).
- [G] Links, mentions, spoilers, pictures, avatars, names, reactions, the quoted line of a reply and the hover toolbar's buttons are built from those two. Which part uses which was not traced one by one.
- [V] gpui's own `on_click` and three other leyline press handlers (`+0x9bd98c0`, `+0x9bdc500`, `+0x9bb1d8c`) do **not** stop the release. So Vinny also leaves a click alone when the cursor is AppKit's pointing hand (`[NSCursor currentCursor]`, which Discord's binary asks for too).
- [V] Selecting text (`mana-gpui/src/components/selectable.rs`): press `(0x9eaad40, 0x9eab41c, 0x50b4b2a98a71340b)`, release `(0x9eaac40, 0x9eaad40, 0x71c4b828bf7f2c30)`. Neither stops the event, so clicks on text arrive. The word is selected on the second *press*, before Vinny acts. Nothing has to be stopped or cleared: after a reply the word stays selected, as in Vencord.

## What counts as a click
Left press and release on the same message, row view and window, at most 5 px apart (more = selecting text). Every press clears the one before in capture, also if something then keeps the press to itself. Facts are read only if the count is 2 or more, or Backspace is held.

| Click on | Happens |
|---|---|
| text, empty space, header, a grouped message, a system message | counts, for that message |
| day or "New" divider | nothing |
| link, picture, button, reaction, toolbar… | that thing's own action only |
| the open edit box | nothing: `decide` refuses your message while it is edited; with Backspace held the hook refuses |
| pins, search, inbox | nothing: they aren't drawn by the chat's row view [G: `preview_row_view.rs`] |

## Backspace
Key code 51 only, from an AppKit local monitor (key down and up) that exists only while a plugin deletes with it. Ends on key up, when Discord's window stops being the key window and when the app is deactivated. At the click `CGEventSourceKeyState` is asked as well, and believed once it has said "down" during a press [G: it needs no permission; if macOS refused, the key presses alone would count].

## Differences from Vencord
- Links, pictures, buttons etc.: in Vencord such a click also reaches the message unless stopped, so Backspace + click on a picture deletes. Here the picture opens.
- Backspace + click in a message open for editing: Vencord deletes, Vinny doesn't.
- Dragging more than 5 px with Backspace held: Vencord may delete (a drag inside one element is still a click), Vinny doesn't.
- Pins, search and the inbox: Vencord's handler runs wherever its message component is used [G]; Vinny only acts in the chat.

## To confirm live
1. Double click on plain text and on empty space of a message; a first and a grouped message; a system message.
2. Double click on the "15 December" divider: nothing.
3. Backspace held + click on a link, picture, reaction, avatar, toolbar button, spoiler: only their own action.
4. Hold Backspace, switch app, release there, come back, click: nothing.
5. Plugin switched on with a chat open: works without scrolling. Off: nothing.
6. Pins and search: nothing.
