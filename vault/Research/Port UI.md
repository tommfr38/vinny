# Port UI: settings menu, settings page, builders, theme (2.0.101652)

Static reading only. Offsets are from the executable's start (vmaddr 0x100000000).
**[V]** read in the new code, **[L]** seen live, **[G]** guess. "dev" is the
Development binary on disk (the first table in `builds.rs`).

Status: done, for 2.0.101652 ([[Port 2.0.101652]]). Newer builds: [[Port 989 UI]], then [[Port 2.0.102170]].

## Changes in the build that matter here

- Much less outlining than Development, and more inlining. Sizes differ for the
  same source, so size alone proves nothing. Panic locations (`file.rs:line:col`)
  pair functions between the builds best.
- `Interactivity` is 0x4f0 bytes (dev: 0x4e8). Div is still 136 bytes, children at
  +0x40, style box still at Interactivity+0x410.
- The empty `StyleRefinement` is written the same: emulating dev's inline defaults
  and the new +0xa139030 gave 238 written bytes in each and no differences.
- Allocation still ends in `malloc`/`free` with no header (+0x7df6024 → +0x7df69e0
  → `malloc`; +0x7df6058 → `free`), so boxes Vinny makes can be freed by Discord.

## menu

| what | new | contract, evidence | find again |
|---|---|---|---|
| row | 0x12ee6c | (id, len, &label, w3 icon, w4 selected, w5 red, x6 &ctx, x8 slot); writes 0xa8 bytes [V] | the only `bl` target at +0x2fde18, in the sidebar builder +0x2fab08, after "us-logout" is loaded |
| ctx | 0x4d3b3f8 | clones two u32, an Arc (-1: none), 16 bytes [V] | called just before row, at +0x2fdc54 |
| push | 0xd2bcff0 | (&mut Vec, &row): grows with +0x7c280c8 → +0x19fa78 (the grower the sidebar itself calls) if full, copies 0xa8 bytes to ptr + len*0xa8, len += 1 [V]. The sidebar's own push is inlined; this one belongs to another list of 0xa8-byte items, and does not look inside them | the 164-byte function with `mov w9, #0xa8` / `madd` and 2 callers; its twin is +0xdac8a30 |
| logout_id | 0xe22897b | "us-logout", 9 bytes [V] | string |
| list_from_slot | 0x1c8 - 0x1100 | Vec {cap sp+0x1c8, ptr +0x1d0, len +0x1d8}, slot sp+0x1100 [V] | the builder's own push |

Row: kind u32 at 0, label at 0x20, click (data, vtable) at 0x50/0x58, icon u16 at
0xa0, selected 0xa2, red 0xa3 [V]. Divider is kind 7 (+0x2fdc90) [V].

`settings_menu.rs` needs no change: +0xd2bcff0 has `push`'s exact contract. **Trap:**
+0x19fa78 only makes room. In `push`'s place it would compile, pass the guard and
lose every row.

## page

| what | new | contract, evidence | find again |
|---|---|---|---|
| content | 0x1227f4..0x1228d8 | (id, &args) -> x8 [V] | router +0x2bc880 → +0x135400 → +0xfbdf8 → here |
| renderer | 0x2ea888..0x2eba28 | reads the page at +0x614 [V] | section.rs lines |
| page_at | 0x614 | written by set_page, read by renderer and router [V] | `strb` in set_page |
| section_page | 25 | entry 25 of title's jump table is "Phoenix Dev"; the renderer has an arm for it (+0x2eb458) [V] | title's jump table |
| sidebar | 0x159630..0x159768 | x0 closure (handle at +8), x1 state, x2 vtable, x3 app [V] | |
| title | 0x87421c0..0x8742888 | page in x0 (`and #0xff`), SharedString in x8 [V] | |
| set_page | 0x2e7950..0x2e79b0 | (state, w1 page, &Context); writes 0x614, 0x613, 0x611, notifies [V] | |
| notify | 0xa0eb220..0xa0ebb04 | first 90 instructions as dev; table still app+0x570/+0x578 [V] | |
| layer | 0x6135efc..0x613771c | (state, window, cx) -> x8; state+0x68 written at +0x6136834 [V] | layer_host.rs:369 |
| scroll | 0x60ce93c..0x60cf36c | x2 request, x3 row, w4 [V] | settings_kit.rs:1397 |
| next_frame | 0x97dd668..0x97dd700 | (window, app) [V] | |

## ui

| what | new | evidence |
|---|---|---|
| div_new | 0x9fe8108..0x9fe8268 | [V] calls the Interactivity constructor +0xa006eac |
| style_mut | 0x9ffaaf4..0x9ffab30 | [V] |
| push | 0x9f55cfc..0x9f55f14 | [V] |
| child_div | 0x9f59414..0x9f5949c | [V] |
| child_button | 0x756e0d8 | [V] (&Div, &Button 0x330 bytes) -> Div; children at +0x40 |
| into_any | 0x9f19de4..0x9f19ff4 | [V] |
| interactivity_mut | 0x9ffb30c..0x9ffb348 | [V] |
| hovered | 0xa0f0998..0xa0f0a58 | [V] |
| text | 0x9f19c14..0x9f19de4 | [V] |
| button_new | 0x8aceefc..0x8acf008 | [V] every store at the same offset as dev; 0x330 bytes |
| row | 0x13c09c | [V] phoenix.rs:1275 and :1282; (&title, &description, &Button) -> Div |
| switch_into_div | 0x126650 | [V] forms.rs:49:5 copying 0x258 bytes (the Switch) |
| field_new | 0x8d8f4d0..0x8d8f5a0 | [V] every store at the same offset as dev |
| field_into_any | 0x8f5d870 | [V] copies 0x310 bytes, names `leyline::hosted::text_input::TextInput` |
| field_text | 0x9512198..0x95122d8 | [V] id at +0xb0, lookup `bl` at +0x28, type id in x10, high half compared first |
| img_new | 0x9658d28 | [V] (ptr, len, app) -> Img |
| svg_new | 0xa1240c4 | [V] |
| svg_path | 0x93ff688..0x93ff760 | [V] path at +0x508; Svg is 0x560 bytes |
| style_default | 0xa139030 | [V] 0x280 bytes in x8 |

Fields, each read from code that uses it:

- `hitbox_behavior` 0x4e7: setters +0x95f15b0 (1) and +0x95f1544 (2); read by
  should_insert_hitbox +0x9faeee4, passed on at +0xa0aa6ec [V].
- `group` 0x3b8: 0xff is none (should_insert_hitbox, and the drop at +0x9b1d568) [V].
- `group_hover` 0x3d0, its style box at 0x3e8: compute_style +0x9fb15c0 looks the
  name up, then lays [+0x3e8] over with +0xa138134 at +0x9fb19e4 [V].
- `hover_style` 0x460: the same function lays it over at +0x9fb19f0 when the hovered
  hitbox is this box's [V].
- `source` 0x4f0: img_new copies 0x4f0 bytes of Interactivity, then 32 bytes of
  source (tag: 0 file name, 2 built in; name at +8) [V].
- `svg_transform` 0x4f0: svg_new writes a u32 0 there (none). The path, at 0x508, is
  the next field. Svg's paint (+0xa13bba4) passes +0x4f0's address on, and +0xa0ac1f0
  reads tag +0, scale +4, translate +0xc, rotation +0x14 [V].
- `ui.rs`'s own constants hold: Button 0x330 bytes, on_click 0x2c0, variant 0x32c;
  Switch 0x258, on_change 0x240; Field 0x310, placeholder 0x1d8 (+0x569b4ac writes
  there what Discord passes as its "Search" placeholder); Svg and Img 0x560 [V].

More builders, read later:

| what | new | evidence |
|---|---|---|
| switch_new | 0x71f7bb0..0x71f7c78 | [V] (id, len, checked) -> Switch, 0x258 bytes; checked at 0x250, on_change at 0x240 starts empty |
| downgrade | 0xa0d8db4..0xa0d8dec | [V] copies the handle's four words to x8, adds one to the weak count at Arc+8 |

## theme

- `set_global` 0x960fe84..0x960ffbc [V]: (app, &theme); boxes 0xc0 bytes, inserts at
  app+0x4b8; 9 callers as in dev. Find again: the only function boxing 0xc0/8 and
  inserting at app+0x4b8 with 9 callers, next to the theme setters +0x942b5b8...
- Colour lookup 0x9d30020..0x9d39ee4 [V]: (table, name, len) -> &mut colour, or null
  (`mov x19, #0` / `csel` at the end).
- **Trap:** 0x9d26170 is the same 751-name match but returns (found, colour) in w0/w1.
  Vinny would take that flag for an address. Find again: the right one ends in
  `mov x0, x19`, the wrong one in `ldr w1, [x19]` / `mov w0, #1`.

- `colour_table` (96, 3008) [V]: the theme setters (+0x942b714) take record+0x60; the
  lookup has 751 names after the first, at 4..0xbbc with none missing, so the last
  offset + 4 is 0xbc0. Records are 0xc28 bytes apart in `__data` (+0x1927f800), so
  writable. With no overrides +0x957761c copies the second reference unchanged
  (tag 0, record+0x60), which is the shape `theme.rs` asks for.

## ui, the rest

| what | new | evidence |
|---|---|---|
| img_into_any | 0x9b43ad0 | [V] boxes vtable +0x18d4d2e8, whose element has Img's real drop (+0x9aee158). **Trap:** +0x95f0174 is the same for `Stateful<Img>` (its drop +0x9aeaa30 is a 4-byte jump to Img's) |
| svg_into_any | 0x95f2520 | [V] drawable 0x5c8 bytes (dev 0x5c0; Img's is 0x5f0) |
| listen | 0xcfa131c | [V] (&mut Vec, data, vtable): grows with the 16-byte, align-8 grower (+0x7c1cf78 → +0x19faa8), writes both words, len += 1. gpui's own is inlined; this is another crate's push of a `Box<dyn ..>` with the same contract. The list at Interactivity+0x198 starts {0, 8, 0} in the constructor (+0xa006eac) |
| input_new | 0x47e9e04 | [V] (app, window) -> Entity in x8; reserves an entity, runs TextInput's constructor +0x954421c (through +0x9544208, single-line), inserts 0xe8 bytes. 12 other crates hold the same code |
| text_replace | 0x95cae40 | [V] (state, &Option<Range> utf-16, text, len, _, &Context); turns the range into bytes with +0x9525940. **Trap:** +0x952996c takes a start and an end; +0x95cb43c also marks the text |

Headings: the sidebar's heading builder +0x311f4c writes kind 2 for template tag 0 and
kind 3 for tag 1, label at word 1. "Billing" (+0x18635080) has tag 0, so it is still
kind 2; "Other" is kind 3 [V]. The layer's result is a 32-byte element (+0x85ac214) [V].

`MOUSE_DOWN` 0x198 in `ui.rs` holds [V]: 366 inlined pushes use {cap 0x198, ptr 0x1a0,
len 0x1a8}, and their closures (+0x2a11cc) check what dev's +0x40aaf70 does: bubble
phase, the event's button at +0x10, mouse on the box, then app+0x5e8 = 0.

Checked offline against the 2.0.101652 binary with the repo's own code: all 35 guards
match, every hooked function is hookable, every address is a function's start, and the
Development binary still picks its own table. `cargo test --release --workspace` passes
with no warnings (in a copy of the repo).

## Scrolling and hiding boxes (`ui::scrolling`, a plugin's popup)

Read on both 2.0.101652 and Development, the same on each. 687742's executable is gone, so
its `element_id` is 0 and its popup neither scrolls nor has a height limit.

| what | value | evidence | find again |
|---|---|---|---|
| style field names | overflow 0x270 (x) and 0x271 (y), max_size 0x208 (width) and 0x210 (height), display 0x277, flex_wrap 0x276, mouse_cursor 0x27d | gpui's own `Debug` for `StyleRefinement` loads each field beside its name [V] | the function naming "StyleRefinement" (new +0xa139154, dev +0x68a8bf0) |
| Overflow | 0 Visible, 1 Clip, 2 Hidden, 3 Scroll; unset 0xff | the enum's name table [V]; Discord's scroll helper writes 3 at +0x271 (new +0x6709cf4, dev +0x43d5a08) [V] | the `Debug` of overflow's x |
| Display | 0 Block, 1 Flex, 2 Grid, 3 None; unset 0xff | the same; "hidden" writes 3 (new +0x8fcccd0, dev +0x5c62604) [V] | the `Debug` of display |
| max height of all the room | `{2, 1.0f32}` at 0x210 | Discord writes exactly that in 10 places (dev: 8) [V] | `mov #2; movk #0x3f80, lsl 48; str [,#0x210]` |
| `element_id` | Interactivity+0x390, 0x28 bytes, 0xff none | the box's layout request clones [+0x390] and turns it into the global id (new +0x9fac990, dev +0x6865e24) [V] | 4th entry of the box's element table, which `into_any` hands over |
| a name as id | 2, then the string at +8 | the clone's case 2 (new +0x9ff9494, dev +0x68a0a7c) [V] | called right after the load of +0x390 |
| who scrolls | overflow x or y is 3 **and** the box has element state (an id) | then it takes its offset from the state, into Interactivity+0x438 [V] | the three functions reading [+0x410] then +0x270, +0x271 against 3 (new +0xa09db54, dev +0x66e01fc) |
| `hitbox_behavior` 1 and 2 | 1 ends the hit test; 2 only ends what counts as hovered, the wheel still goes through | the hit test (new +0xa0f1240, dev +0x6757e80) tests 2, stores the count, tests 1, stops [V] | the first call in the window's mouse dispatch, beside window+0x4050 (dev +0x3f58) |

- An edge counts as min <= p < max in the hit test [V], so a box without a size is never hit.
- gpui skips a `display: none` box's children, but still sets up the box's own keys, so hidden
  is not the same as gone ([G]: gpui's public source, not read in the binary). Vinny hides
  nothing with it: `panel.rs` lets its boxes go instead.
- The wheel goes through Discord's own text boxes [L]. Not shown for every widget in the code:
  hosted boxes copy the value from their data (+0x8f1812c from +0xb3, +0x8e7eb70). If the wheel
  is ever dead over one, look there.
- The popup: the shade's padding is the margin, the card's max height is all of what is left,
  and under the title row comes a row (min height 0) holding the scrolling box and an empty
  strut as tall as the tallest tab. Seen on 2.0.101652 [L]: fits the window,
  title and X fixed, scrolls to the end, only the dark area closes it. `TALLEST_TAB` is measured.
- A press on the shade closes it. The card has behaviour 1, so the shade isn't hit under it.

## Message bar (`composer.rs`)
- **View** +0x522bdec: the one function using "composer-send-fg". Window in x3, Context in x4 (`[x4]` App, `[x4+8]` entity id, two u32) [V: passed on as (window, app) to +0x89db1f4 at +0x522bea4; id read at +0x522f3bc]. The id's low half is the version (+0xa136888 compares it, the high half is the index) [V], so `view_drawn`'s odd check holds.
- **Lookup** +0x502e554, the only `bl` before `bics wzr, wN, w1` in the view. **Now (state, &kind)**: the loop writes the kind to a stack byte (+0x522f0f4) and passes its address; the function reads it with `ldrb [x1]` (+0x502e570) [V]. 687742 passed the kind itself. Vinny read the address's low byte: 0 for every kind (six buttons) or never 0 (no button). Result as before: draw function in x0, low byte of w1 = kind, 0xff none [V at +0x522f104].
- **Order** still 0, 1, 2, 3, 4, 5 (bytes at +0xe5747d1) [V]; a divider goes in before the sixth.
- **Draw function** (view, &props, window, context) -> 32-byte Option<AnyElement> in x8, first word 0 = none [V at +0x522f118..+0x522f130].
- **Announcement channels**: +0x518fce4 (announcement_slots.rs) is true when the channel's type is 5. The loop then draws every kind but keeps only 1 and 3 (+0x522f144..+0x522f154), so a button on kind 0 alone would be dropped. The flag is also in the props at +0x27 (+0x522f074) [V]. Vinny's button goes with kind 1 there.
- Guard: the loop, `(0x522f050, 0x522f288, 0xcacb1849d9df8dab)`, for the props offset only. By pointer or by value is read from the call itself. Find again: the loop is around the lookup's call; the flag is the byte tested before `orr w8, wK, #2; cmp w8, #3`.
- Development builds its bar another way: no lookup found, so no button there, as before.

## Icon numbers (`Build.icons` in `builds.rs`)
| icon | Development, 687742 | 2.0.101652 |
|---|---|---|
| Settings / PuzzlePiece / PaintbrushThick | 547 / 506 / 431 | 554 / 513 / 438 |
| Download / Refresh / Wrench | 166 / 524 / 696 | 166 / 531 / 703 |
| GameController / Slash | 311 / 566 | 318 / 573 |

- The number is the place in the space-separated, sorted list "A Accessibility Achievements ..." (new +0xe52c0be, 713 names; dev +0xf947345, 706). Seven new names, all `Experimental*`, before Eye. Agrees with "Port Menus" [V].
- Checked in Discord's own code: matching functions of the two builds (+0x65b7d84 and dev +0x42f68c0; +0x5640f2c and dev +0x3e3c81c) use 162 and 162, 280 and 287, 311 and 318, 524 and 531, 547 and 554 [V].
- The file list at +0x18d75020 carries other numbers (GameController 317): those are file numbers, not these.
- Find again: search for the text "Accessibility Achievements ", count from "A".

## Account panel (`panel.rs`, GameActivityToggle's button)

The panel moved to the crate `discord_desktop_user_panel_view`, same design: a tree of "hosted" boxes. A handle is a pointer to an `Rc` allocation {strong, weak, data at +0x10}.

| what | 2.0.101652 | contract, and where it was read | find again |
|---|---|---|---|
| pair | `+0x6506a40..0x6507fa8` | (w0: 0 mute, 1 deafen; x1, x2, x3) → box; the result goes to `child` [V] | the only function naming both "user-panel-mute" and "user-panel-deafen" |
| new | `+0x8ea9cec..0x8ea9e0c` | () → box, 0x110 bytes; first asks a per-thread pool (`+0x8c25614`) [V] | called first in the pair builder |
| unique | `+0x8eea2f8..0x8eea3c4` | (&mut box) → its data, copied first if shared [V]; `+0x8f3bb7c` is a jump to it | first call in every box setter |
| style | `+0x6509398..0x6509434` | (&mut box) → &mut StyleRefinement = [data+0x68]+0x10 [V] | called after `new` in the pair builder |
| child | `+0x64f7528..0x64f75bc` | (box, child) → box, child tag 0 [V] | called on the pair's result in `+0x65050e0` |
| icon | `+0x64f76a4..0x64f775c` | (box, &{kind u32 = 6, size f32, 16 bytes, icon u16, u16 = 1}) → box, tag 2 [V at `+0x6506e54`] | same crate, pushes tag 2 |
| id | `+0x64f745c..0x64f7528` | (box, text, length) → box [V] | takes "user-panel-mute" |
| hover | `+0x8da41c8..0x8da41d0` → `+0x8da827c..0x8da8410` | (data, &StyleRefinement), 0x280 bytes moved to data+0x78 [V] | guard both |
| text | `+0x8fed9d0..0x8feda8c` | (box, &SharedString) → box, tag 1; given translated strings as they are (`+0x6834ecc`) [V] | pushes tag 1 |
| scaled | `+0x4f27a34..0x4f27a60` | f32 → f32 × zoom [V] | called before `icon` |
| click | **no function any more**: inlined | {rc, vtable} at data **+0x90**, old one dropped if not 0 [V at `+0x6503e78..0x6503e94`]; 0 in a new box (`+0x8ea9d48`) and in two of the three ways a box goes back to the pool (`+0x8ee9a90`, `+0x8eea1e4`) [V], the third (`+0x8ee969c`) not read to the end [G]. Every box Vinny makes for the button (the button, its slash, its tooltip, the row) is checked as it is made. If one isn't 0, all of them are let go and that draw shows only Discord's own pair, so nobody else's message can be sent; the log then says once "a new box already had a click message, left alone" (should never appear). The box's drop gives one count back (`+0x8bcba8c..0x8bcbaac`) [V] | the setter `+0x6503e0c`; both it and the drop `+0x8bcb9e0..0x8bcbdf8` are guarded |
| free | `+0x8dc9234..0x8dc929c` | (&box), once the box's count (first word, not atomic) is 0: calls the drop above on box+0x10, takes one off the weak count, gives back 0x110 bytes [V] | the only function that calls the drop and then frees 0x110 bytes (42,300 callers); seen used after `subs #1` on the count in the way out of `+0x6709cf4` |
| deliver | `+0x5aa5c8c..0x5aa5d28` | **(window, app, &handler, &message)**: the message is now the **4th** word, was the 2nd [V from `+0x5b01b80`] | the only caller of the cast `+0x64f9300` ("…user_panel_view::msg::UserPanelMsg") that also has a second way out |
| read | `+0xacc7854..0xacc7a10` | (&store, **&Location in x1**) → {bool at +0, the status's name at +8} in x8 [V]; 444 bytes as on 687742 | the only 444-byte caller of `+0xd7ebe6c` |
| write | `+0xafea9a0..0xafea9d0` | (&store, number, on) → 0x80 bytes in x8, first u32 = −1 when done [V at `+0x429ad30..0x429ad48`]; 48 bytes as on 687742 | called with number 0x16 by the "sharing-popout-switch" closure `+0x429ad04` |
| store | `+0xb103fe0..0xb103ff0` | (&store, &Location), guard in x8; 3891 callers [V] | the four instructions before `+0xb7d06b4` |
| setting | 0x16; names `+0x191021e0`, lengths `+0x135d7c58` | entry 0x16 is "status.show_current_game" [V in `+0xd81bfb0`] | |
| icon names | `+0x12974b46`, `+0x12976bcc` | the numbers come from `builds.rs` | |

- **The cache lock checks its own order** (`+0xb77b784`, `+0xb514244`) and **panics**, naming the `Location` it was given, if this thread already holds a lock that would deadlock. So x1 must be a real `&Location`, and nothing may read the cache while a write guard is held.
- **Reading inside `pair` is allowed** [V]: `+0x64ef87c` takes the same read lock at `+0x64ef8e8` (through `+0x8a4af20`, which drops it at `+0x8a4b0ac`) just before it builds the panel at `+0x64ef978`; nothing in the panel builders takes or holds one.
- **Writing from the main thread is allowed** [V]: Discord's own `+0x87945c4` calls the setter straight from UI code.
- **The click's way** [V]: generic code copies {rc, vtable} from data+0x90 (`+0x9288ad0`), then the panel's only handler (`+0x5b7a204` → closure `+0x5b01b80`) → `deliver`. That the generic code never looks inside the message is [G]: it has no message type of its own to compare with. Checked live by clicking.
- **The store** is taken from `+0xb103fe0`, which every cache read goes through. "settings store seen (n)" must stay at 1 on one account. If it climbs, reads and writes may reach another client: stop and look.
- Discord's popout switch may also call `+0xaff06c0` after the setter (when its third captured byte is set). Vinny doesn't: the button changes the one setting, as Vencord's does.

`panel.rs` keeps one `PanelBuild` per build and takes the first whose code all matches. 2.0.101652's 19 ranges and three hook points pass on the kept binary (`cargo test -- --ignored the_frozen_build`).

## Streaming's type check (`rpc.rs`)
- The check is still `one_of("type", &[0, 2, 3, 5])` in `+0xd9a3fd4`, the list (u64s) at `+0x13600af0`, followed by 0 and 1, the next field's list [V]. `+0xd9a63f8` walks it by the count in x4 [V], so 6 adds only type 1.
- What changed: two arguments between `add x3` and `mov w2, #4` / `mov w4, #4` are now set in place, not in a call. The count is at `+0xd9a4144`; on Development, still the old shape, at `+0x9cbb2ec`. The search takes the pair two to five words after the `add`, and needs exactly one such list.
- Find again: the only function using "secrets cannot match the party id".

## "You're typing" (`typing.rs`)
- Layout as before [V at `+0xaf3a674`]: state byte at task+0x20, boxed inner future (data, vtable) at +0/+8, moved to +0x28/+0x30 before its first poll; channel +0x10, deadline +0x18. Inner poll: (x0: 1 = waiting, else ready; x1: the store, 0 = client gone).
- **Discord's record of your typing** in the store [V]: lock byte +0x2118, set +0x2120, channel +0x2128, state +0x2140 (0 none, 1 scheduled, 2 sent), its deadline +0x2148.
  - "Start typing" (`+0xb1bf638`) asks `+0xd1b92e0`, which starts nothing while the state is 1.
  - Only the task moves 1 to 2, and only after its inner future is ready.
- **So ending the task early left the state at 1**: with SilentTyping switched off in the middle of a message, typing stayed hidden until the message was sent, the box emptied or the channel changed. Development has the same gate (`+0x9923f3c`), so this is older than the port; 687742 can't be checked any more.
- **Now**: the inner future waits its 1.5 s, then Vinny calls Discord's own "typing stopped" `+0xb1bf1c0` (&store, channel), which sets the state to 0. The task sees nothing scheduled (`+0xaf3a894`), drops everything itself and ends without sending.
- Allowed on that thread [V]: "typing stopped" writes the cache and notifies; 39 other futures given to the same spawner (`+0xad6b95c`) do both.
- Guards: the task after its first 16 bytes `(0xaf3a684, 0xaf3af30, 0x6082c146b9db9afb)`, "typing stopped" `(0xb1bf1c0, 0xb1bf2c0, 0x4a9a8057093688aa)`, and the inner vtable `+0x18e9d2c0` with poll `+0xb558218`. On other builds the old way stays.
- Find again: the task by its strings (`ops.typing`); "start typing" is the only code using the task's vtable (`+0x18e67ee0`); "typing stopped" is the small function that sets +0x2130 and +0x2140 to 0 for one channel and is called by `ops/outbox.rs`.
