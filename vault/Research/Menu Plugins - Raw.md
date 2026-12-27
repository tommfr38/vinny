# Menu Plugins - Raw (ViewRaw)

Vencord's ViewRaw for Discord Phoenix stable 2.0.101989. Code: `raw_data.rs` (reading and JSON), `raw_dialog.rs` (window, button, menus), `view_raw.rs` (settings). Plan: [[Menu Plugins]].

Offsets are from vmaddr 0x100000000. [V] was read in the frozen build's code, [G] is a guess. Seen on screen on 2026-12-25; what wasn't is at the end.

## What Discord writes itself

Vinny knows no record's fields. Discord's own serializers write each type.

| Type | Function | Result |
|---|---|---|
| Message | `0xb9e119c` (see [[MessageLogger History]]) | `String` through x8 [V] |
| Channel, thread, group DM | `0xb9e10cc (out, &Channel)`; -1 in word 0 is an error | the same [V] |
| User | `0xe6b1e44 (&user, &mut Serializer)` | 0, or a boxed error [V] |
| Profile | `0xe6714b8 (&profile, &mut Serializer)` | the same [V] |
| Server | `0xcacd974 (&record)` makes the disk copy (0x270 bytes, x8), `0xca87a38` writes it, `0xcb0f9e0` drops it | the same [V] |
| Role | the entry of the server's `roles` with its id | [V] |

A `Serializer` is a pointer to a pointer to a `Vec<u8>`; the formatter has no size [V]. The Vec starts empty and grows in Discord's allocator, so it is freed with Discord's `0x498b0d0`.

### Where the records are (in the locked cache)

- Channels `+0x3af0`, users `+0x3a90` (id at record `+0x28`), servers as in `emoji_facts.rs` (record = entry + 8) [V].
- Profiles `+0xb040`: keys at `+0x78` (pointer, count; 0x18 each: user, has a server 0/1 or 2 for none here, server) and records at `+0xd0` (0x4a8 each, first word 2 when empty), the same place in both [V].
- Roles: a pointer at the server's record `+0x2e0`, a hash table 0x10 bytes in, entries of 0x98 that start with the role's id [V].

### What is missing

- **Server**: emoji and stickers. Discord's disk copy always leaves both lists empty (`0xcace1e0` [V]), which would say the server has none. Vinny leaves the two keys out. The shape is Discord's disk shape (`properties`, `roles`, `member_count`, `joined_at_ms`), not the web client's `Guild` object.
- **User**: this client's record writes no email or phone at all [V].
- A profile is there only once Discord has loaded it. The one of that server is shown, else the user's own.
- Key names are Discord's (`snake_case`), where Vencord shows its JavaScript objects (`camelCase`).

"Strip Sensitive Data" takes out `email`, `phone`, `store_country`, `personal_connection_id` and their camelCase spellings, from a user and from the `author` or `user` inside a message or profile.

## The cache's lock

Discord ends itself if a thread takes the lock twice. Vinny reads only on a thread of its own, started by the click. So no lock can be held by that thread, whatever Discord's UI thread is doing [V, by construction]. The window opens afterwards from the main queue, once gpui is idle.

## The window

Drawn by the root's draw, like Vinny's other popups. Text is one list that Vinny scrolls: only lines in view are drawn. Lines break to the card's width, counted in cells: every glyph of `gg sans mono` is 0.6 em wide [V, in the font]. Letters from other fonts are counted as 0, 1 or 2 cells, so selecting those is less exact.

- `font_family` is at `+0x60` of the style (`Debug` at `0xaa33270` [V]).
- Colours are Discord's theme names (`background-code`, `text-code-property`, ...) [V]; which name goes with which part of the JSON is [G].
- The width of "xl" is [G]: 960, with Discord's "lg" at 800.

Server and channel settings cover the window. They are drawn by the same LayerHost as the user settings (`0x70408c4`). [V] for channel settings (their titles are in it); server settings were seen on screen. While ViewRaw is on, its draw (`settings_page.rs`, `layer`) puts the window over them.

## The toolbar's button

Discord's buttons report only left clicks (variant 62). Variant 71 reports where a button is (`{id, bounds, kind}`, on every layout), and variant 72 whether the mouse is on the bar (`0x66b299c`: id, bool) [V]. An AppKit monitor takes a right click, or Control-click, that lands on ViewRaw's button while its bar has the mouse. The bounds are in window coordinates (seen on screen).

## The menus

- "Copy ... ID" has an element id (`copy-id`) only in the message menu. In the others it is known by its icon, `Id` = 0x162 [V]. `Place::BeforeLastItem` looks for both.
- The three dots of a profile (`0x725b314`): x0 user, x1 has a server, x2 server [V].
- **Role on a profile**: `0xe07014 (role)` makes the only item, `0xe24670 (.., x2 = &Vec<MenuItem>)` opens the menu; both have one caller, `0xe572c0` [V].
- **Role mention**: `0x51d1ecc (has server, server, role, ..)` returns the items through x8, -1 for none [V].
- **Server settings, Roles**: `RolesPage::update` `0x59b5b80 (page, &event, cx)`. Event word 0 is 8; byte 8 is 0x25 for a right click (role id at 0x10) and 0x26 for a chosen item (its id, a SharedString, at 0x10). An id it doesn't know does nothing [V]. The menu's items are 0x4b0 bytes, made by `0x945c2cc`, and go through `0x5bf7818 (&Vec)`.
- Without the line on purpose: a server settings member, the audit log, banned users and profile actions (no other plugin has lines there), the role in a channel's permission overwrites (`0x56eddb0`), and the integration command window (`0x198519c`).

## Different from Vencord

- "Can't copy empty message." is a plain toast; Vinny's effects have no red one.
- When Discord doesn't have the data, a toast says so. No partial data is shown.
- Keyboard: Escape, arrows, Page Up/Down, Space, Command-A and Command-C.

## Seen on screen (2026-12-25)

- **Button:** left, right and Control-click, both `clickMethod` settings with their tooltip, the copied text and toast.
- **Window:** a message, user, server and role; colours, wrapping, scrolling, selecting and Command-C, both copy buttons (the JSON is valid and sorted), closing by Escape, the cross and a click outside.
- **Menus:** DM, group, server, channel, member in a server, a profile's three dots, a role in Server Settings, and a message with `messageContextMenu` on. The item stands right above Copy ID in each.
- **Over Server Settings:** no flicker, and no more processor load than without the window.
- **Off:** button and items go at once.
- **Not seen by Claude; seen by the owner (said 2026-12-27):** a role pill on a profile and a role mention, the windows of a channel, a group and a profile (only their menu items were seen), a thread, sorting and stripping switched off.

**The crash it had:** the window never opened, Discord aborted. `overlay::window_size` called `windowWithNumber:`, which AppKit doesn't have (it is `windowWithWindowNumber:`). A missing method throws an Objective-C exception, and `catch_unwind` can't catch a foreign exception: it aborts. The unit tests couldn't see it, so `macos_has_the_methods_called_on_it` now asks macOS for every method `overlay.rs` uses.
