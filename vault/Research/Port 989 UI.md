# Port 989 UI: settings, builders, theme, message bar, account panel, typing, Streaming (2.0.101989)

From 2.0.101652. Read [[Research/Port 2.0.101989]] first; the old addresses and contracts are in [[Research/Port UI]].
Static reading only. **[V]** read in the new code, **[G]** guess. Offsets are from the executable's start.

Status: ported, read in the code, every guard and hook place tested against both kept binaries. **Nothing seen live yet**: the lldb checks are at the end.

**Open, first:**
- **`ui.rs` `add_icon_turned` draws its icon straight on 101989**: where an icon keeps its turn wasn't read (it grew to 0x58 bytes). Nothing calls that function today.
- **What clears a window's `refreshing` flag** is still not found [G], as on 101652.
- **The pool's third way in** (`+0x9cd4994`) isn't read to the end [G]; Vinny checks each new box for it.

## Icon numbers: nothing moved

| icon | 2.0.101652 | 2.0.101989 |
|---|---|---|
| Settings / PuzzlePiece / PaintbrushThick | 554 / 513 / 438 | 554 / 513 / 438 |
| Download / Refresh / Wrench | 166 / 531 / 703 | 166 / 531 / 703 |
| GameController / Slash | 318 / 573 | 318 / 573 |
| Clock / Trash / Eye (menus, hover bar) | 0x88 / 0x288 / 0x11f | 0x88 / 0x288 / 0x11f |

- The whole name list ("A Accessibility Achievements ...", new +0x10c8a157, old +0xe52c0be) is the same 713 names in the same order [V].
- Every `icons/*.svg` file Vinny names is still in the executable [V].

## Settings menu (complete, all [V])

| what | 652 | 989 | contract and evidence |
|---|---|---|---|
| sidebar builder | 0x2fab08 | 0x1b141c | find again: only caller of the row function |
| row -> element | 0x12ee6c | 0x21feac | called at 0x1b4154. Row 0xa8 bytes: kind u32 0, label 0x20, click 0x50/0x58, icon u16 0xa0, selected 0xa2, red 0xa3 |
| ctx for a row | 0x4d3b3f8 | 0x39f5330 | identical body, called at 0x1b3f98 for Log Out |
| push to the list | 0xd2bcff0 | 0xde6dc74 | 39/39 identical, grows with 0x265d7c as the sidebar does |
| Log Out id | - | 0x109b7b76 | |
| list from slot | - | 0x1b0 - 0x1540 | Vec cap/ptr/len at sp+0x1b0/8/c0, slot at sp+0x1540, re-read after the row call |
| guard | | (0x1b40cc, 0x1b41dc, 0x079a90d8f79c65a5) | the Log Out push site |

Divider kind 7, headings 2 and 3: the same. alloc 0x5063058 / free 0x50630c8 still end in malloc / free without a header.

## Settings page

State struct: page byte 0x614 -> **0x3e8**, transition flag 0x613 -> 0x662. View TypeId 7e662611725f66b5 / fd02213b7944c490.

| what | 652 | 989 | guard |
|---|---|---|---|
| content wrapper (id, &args) -> x8 | 0x1227f4 | 0x215584 | (0x215584, 0x215668, 0x39bfa3a8c7edf770) |
| section renderer | 0x2ea888 | 0x190394 | page 25 has its own arm at 0x1906f8 |
| title (page) -> str | 0x87421c0 | 0x90c84f4 | page 25 = "Phoenix Dev", so section_page stays 25 |
| set_page (state, page, &Context) | 0x2e7950 | 0x18d0a0 | (0x18d0a0, 0x18d28c, 0xaf816cb28fe3975e) |
| sidebar wrapper (closure x0, state x1, vtable x2, app x3) | 0x159630 | 0x23fb54 | (0x23fb54, 0x23fc8c, 0xca239fa8f0fd55b9); identical but for the TypeId |
| screen router | 0x2bc880 | 0x16445c | 142/155 same; reads page at +0x3e8, reaches the content wrapper by 0x2259d4 -> 0x1f23e4 -> 0x215584 |
| notify (app, id lo, id hi) | 0xa0eb220 | 0xa9e8e0c | (0xa9e8e0c, 0xa9e9438, 0x843e186f7f39e559); **table moved: app+0x570/0x578 -> 0x578/0x580** |
| layer (state, window, cx) -> x8 | 0x6135efc | 0x70408c4 | (0x70408c4, 0x704257c, 0x8083a92319035cfe); state byte +0x68 kept (stored at 0x7041178 and 0x7041478); two wrappers call it now (0x6f4dd00, 0x71b584c), each identical to the old one |
| scroll (state, .., x2 request, x3 row) | 0x60ce93c | 0x6fdb888 | (0x6fdb888, 0x6fdc428, 0x584eb4fa712191b8); both callers identical |
| next_frame | 0x97dd668 | 0xaa0c0f8 | (0xaa0c0f8, 0xaa0c138, 0xa3686a10d9ef1355); **now takes only the window** (current view id, then 0xa9493fc). The layer itself calls it at 0x704116c. A second argument is ignored |

## UI builders (all [V])

**Struct layouts moved.** `Interactivity` 0x4f0 -> 0x4f8 bytes with its fields reordered; a wrong
offset here would crash, so they are per build now (`ui::Layout`).

| field | 652 | 989 | read at |
|---|---|---|---|
| Interactivity: style box | 0x410 | 0x448 | constructor 0xab7ff14, style_mut |
| hitbox behaviour | 0x4e7 | 0x4ef | should_insert_hitbox 0xab32ce8 |
| element id | 0x390 | 0x3c8 | layout request 0xab2ffbc |
| group / group hover (its box) | 0x3b8 / 0x3d0 (0x3e8) | 0x3f0 / 0x408 (0x420) | compute_style 0xab35714 |
| hover style | 0x460 | 0x498 | compute_style |
| mouse-down listeners | 0x198 | 0x198 | constructor |
| Img source | 0x4f0 | 0x4f8 | img_new; Img 0x568 bytes |
| Svg transform | 0x4f0 | **unknown, 0** | grew to 0x58 bytes with its tag at +8; Svg 0x5a8 bytes. Only the unused `add_icon_turned` wanted it: icons there aren't turned |
| Button size / click / variant | 0x330 / 0x2c0 / 0x32c | 0x360 / 0x2e8 / 0x357 | click setter 0x33cd474; variant compared at 233 call sites of both builds: same values |
| Switch size / change / checked | 0x258 / 0x240 / 0x250 | 0x260 / 0x248 / 0x258 | switch_new, its user 0x1414a8 |
| Field size / placeholder | 0x310 / 0x1d8 | same | field_new identical |
| StyleRefinement | 0x280 | same | default writer 67/67 identical, refine 435/437 |

| function | 652 | 989 |
|---|---|---|
| div_new / style_mut / interactivity_mut | 0x9fe8108 / 0x9ffaaf4 / 0x9ffb30c | 0xab67214 / 0xab73f2c / 0xab74b48 |
| push / child_div / child_button | 0x9f55cfc / 0x9f59414 / 0x756e0d8 | 0xaae4288 / 0xaae6ab8 / 0x8020694 |
| into_any / text | 0x9f19de4 / 0x9f19c14 | 0xaa696f4 / 0xaa694f8 |
| button_new / row | 0x8aceefc / 0x13c09c | 0x95f5260 / 0x5f1da34 |
| switch_new / switch_into_div | 0x71f7bb0 / 0x126650 | 0x7c4cea0 / 0x115abc |
| listen / hovered | 0xcfa131c / 0xa0f0998 | 0xdc0fcf8 / 0xa9ede7c |
| input_new / field_new / field_into_any | 0x47e9e04 / 0x8d8f4d0 / 0x8f5d870 | 0x47c1408 / 0x980b8d4 / 0x99f1470 |
| field_text | 0x9512198 | 0xa102474 (id at +0xb0, lookup bl at +0x28, type id in x10, all as before) |
| text_replace | 0x95cae40 | 0xa232b4c |
| img_new / img_into_any | 0x9658d28 / 0x9b43ad0 | 0x9e25c00 / 0xa5b2b4c |
| svg_new / svg_path / svg_into_any | 0xa1240c4 / 0x93ff688 / 0x95f2520 | 0xab6778c / 0x9db04d0 / 0x9f9cc7c |
| style_default / downgrade | 0xa139030 / 0xa0d8db4 | 0xaa3e1a4 / 0xab29d18 |

- **Trap:** 0x696e8dc looks like switch_new (0.83 alike) but builds another widget (0x278 bytes). The right one is what 0x1414a8 calls before switch_into_div.
- Find again: rank all functions by shared pairs of masked instructions; each of these came out first.

## Theme (all [V])
- set_global 0x960fe84 -> **0x9fd13d0** (same but the global's map at app+0x4c0, was 0x4b8), 9 callers.
- Colour lookup 0x9d30020 -> **0xa733698** (10161/10161 identical, so the table is still (96, 3008)). **Trap:** 0xa7297e8 returns (found, colour).
- The setter 0x9fb3700 still passes {0, record, 0, record + 0x60}.

## Message bar (`composer.rs`, all [V])
- View 0x522bdec -> **0x3c98880** (still the one user of "composer-send-fg"; Window x3, Context x4).
- Lookup 0x502e554 -> **0x3acf434**, identical, still gets a pointer to the kind. Kinds 0..5 in order (0x10e56ec1).
- Loop guard (0x3c9bb14, 0x3c9bd4c, 0x97d11b93f02831b2): announcement flag from 0x3c1b70c, stored 0x27 into the props (sp+0xcd8 / +0xcff), tested before only kinds 1 and 3 are kept.

## Account panel (`panel.rs`)

Third `PanelBuild` "Stable 2.0.101989"; the two older ones stay. The frozen test picks the right build for both stable binaries. Guards are in the table in `panel.rs`.

| what | 101652 → 101989 | contract as read in the new code | find again |
|---|---|---|---|
| pair | `+0x6506a40` → `+0x72b24d0..0x72b3844` | (w0 bit 0: 1 deafen, x1, x2, x3) → box; both results go to `child` [V at `+0x72b1e1c`, `+0x72b1e44`] | only function using "user-panel-mute" and "user-panel-deafen" |
| new | `+0x8ea9cec` → `+0x9cec8a0..0x9cec99c` | () → box, 0x110 bytes, from the thread's pool (`+0x9b57798`) or fresh; +0xa0 (data+0x90) zeroed [V] | first box call in `pair` |
| unique | `+0x8eea2f8` → `+0x9d01204..0x9d012d0` | (&mut box) → box+0x10, copied first unless strong = weak = 1 [V]; `+0x9d40600` jumps to it | first call in every setter |
| style | `+0x6509398` → `+0x72ce4e0..0x72ce57c` | (&mut box) → [data+0x68]+0x10 [V] | many identical copies; this one is in the panel's crate |
| child | `+0x64f7528` → `+0x72b9834..0x72b98b4` | (box, child) → box, tag 0 [V] | called on `pair`'s result |
| icon | `+0x64f76a4` → `+0x72b9974..0x72b9a18` | same 28-byte `{6, size, 0, 0, icon, 1}`, tag 2 [V at `+0x72b28b0`] | takes that struct in `pair` |
| id | `+0x64f745c` → `+0x72b9778..0x72b9834` | (box, text, length) → box; now also clears bit 2 of data+0xfc [V] | takes "user-panel-mute" |
| hover | `+0x8da41c8` → `+0x9c46360..0x9c46368`, jumps to `+0x9827354..0x98274e8` | (data, &StyleRefinement) into data+0x78; the target is instruction for instruction the old one [V] | |
| text | `+0x8fed9d0` → `+0x9a5acc8..0x9a5ad70` | (box, &SharedString) → box, tag 1 [V] | |
| scaled | `+0x4f27a34` → `+0x4c4c464..0x4c4c490` | f32 × zoom; same thread local (`+0x1a9f1178`) as the ×20 in `pair` [V] | |
| click slot | data+0x90 → **data+0x90** | {rc, vtable}, old one dropped if not 0 [V in the setter `+0x72cd538..0x72cd644`] | setter called by `pair` with an `Rc` of 0x28 bytes |
| drop | `+0x8bcb9e0` → `+0x96b2f60..0x96b32e4` | gives one count of the slot's rc back [V at `+0x96b300c`] | called by `free` |
| free | `+0x8dc9234` → `+0x98403a4..0x984040c` | (&box) with its count at 0: drop, weak − 1, 0x110 bytes freed [V]; still used right after `subs #1` [V at `+0x9d01264`] | |
| deliver | `+0x5aa5c8c` → `+0x6edb154..0x6edb1f0` | (window, app, &handler, **&message**): 4th word [V from `+0x6f27c64`] | calls the cast `+0x72bb450` ("…user_panel_view::msg::UserPanelMsg") and has the second way out `+0x6edc474`. The identical `+0x2bad5c4` is the member list's |
| read | `+0xacc7854` → `+0xb814e4c..0xb81500c` | (&store, &Location) → {bool, status name} [V]. The bool is settings+0x200, tag +0x170 | same single caller, the presence builder |
| place | `+0x18e82678` → `+0x1a5674f8` | shown by `+0xbc86f78..0xbc86f8c` [V] | |
| write | `+0xafea9a0` → `+0xbd7d780..0xbd7d7f8` | (&store, number, on) → x8, first u32 −1 when done, ≤ 0x80 bytes [V at `+0x3eabdd4`] | called with 0x16 by the popout switch's closure `+0x3eabda0` |
| store | `+0xb103fe0` → `+0xbc73ac4..0xbc73ad4` | (&store, &Location), guard in x8 [V]; the cache moved from store+0x798 to **+0x7d8**. 4,060 direct callers, 2,141 more through the jump `+0x7c1a734`, which lands on it, so the hook sees both | the four instructions before `+0xc106ea4` |
| setting | 0x16; names `+0x191021e0` → `+0x1a8186f0`, lengths `+0x135d7c58` → `+0x161740c8` | entry 0x16 is "status.show_current_game", 24 long [V, lookup at `+0xe49567c`] | |

- **Read and write are the same field** [V]: `write` with 0x16 runs `+0xbdf8da8`, which sets settings+0x200 and fills the block at +0x170; `read` takes exactly those two (`+0xe4989e4`).
- **A box is now let go by one function**, `+0x9d405e8` → `+0x9d0077c`: with counts 1/1 it empties the box and puts it in the pool, else it takes one count off and calls `free` at 0. Vinny's own way (count − 1, `free` at 0) is still what Discord does elsewhere. That way back empties the slot [V at `+0x9d00834`]; it, its own copy of `drop` (`+0x9b150ec`) and the pool are guarded too.
- **Pool, second way in** (`+0x9d01040`): empties the slot [V]. **Third** (`+0x9cd4994`, after `+0x9cb5cb8` used the box up): not read to the end [G], as on 101652. The check on each new box stays for that.
- **Reading inside `pair` is allowed** [V]: the same wrapper (`+0x72aca3c`) reads the cache on its way (`+0x72abfec` → `+0x72ad4e0` → `+0x94c729c` → `+0x94c75d0` → store) just before it builds the panel.
- **Writing from the main thread is allowed** [V]: `+0x9116864` (was `+0x87945c4`) calls the setter straight from UI code.

## Streaming's type check (`rpc.rs`, all [V])
- Found by its string, as before: `+0xd9a3fd4` → `+0xe6294c4..0xe62ac94` (one instruction differs in 1,524). The list `[0, 2, 3, 5]`, then 0 and 1, is at `+0x1619ce08`.
- **The count to change: `+0xd9a4144` → `+0xe629634`** (`mov w4, #4`). `+0xe62b8f0` (was `+0xd9a63f8`) still walks the list by the count in x4.
- No code change, only the test's number. Find again: the only function using "secrets cannot match the party id".

## "You're typing" (`typing.rs`, all [V])

| what | 101652 → 101989 | guard |
|---|---|---|
| task | `+0xaf3a674` → `+0xbac5150` | after its first 16 bytes: `(0xbac5160, 0xbac5a40, 0x2d5913a339d32733)` |
| typing stopped (&store, channel) | `+0xb1bf1c0` → `+0xbd62b28` | `(0xbd62b28, 0xbd62c28, 0x6c1d3bc464e9e378)` |
| inner future's vtable, poll | `+0x18e9d2c0`, `+0xb558218` → **`+0x1a5a2bd8`**, `+0xc3f8cec` | the vtable's 4th word is compared |

- Task layout as before: boxed inner future at +0/+8, moved to +0x28/+0x30 (`+0xbac51b0`), channel +0x10, deadline +0x18, state +0x20 (`ldrb w8, [x0, #0x20]` still at +0x28 of the function). Poll: x0 = 1 waiting, x1 = the store, 0 = client gone.
- **Three equal vtables now share this poll** (`+0x1a5a2b98`, `+0x1a5a2bb8`, `+0x1a5a2bd8`). "Start typing" `+0xbd62fa0` makes its future with `+0xc405cb8`, which uses the third. With one of the others Vinny's cancel would never be used.
- Discord's record of your typing in the store moved: lock +0x2118 → +0x22e0, set +0x22e8, channel +0x22f0, state +0x2140 → +0x2308, its deadline +0x2310. Vinny reads none of these itself.
- Find again: the task by its strings (`ops.typing`); "start typing" is the only code using the task's vtable `+0x1a54b570`; "typing stopped" sets +0x22f8 and +0x2308 to 0 for one channel.

## Window refresh (`window_refresh.rs`, all [V] unless tagged)

| what | 101652 → 101989 | guard |
|---|---|---|
| `Window::refresh` (x0 = window) | `+0xa118178` → `+0xaa135e0` | `(0xaa135e0, 0xaa13634, 0x3138d70b6868bbe5)` |
| `set_dirty` (invalidator, 1) | `+0xa0dece8` → `+0xa9d5d28` | `(0xa9d5d28, 0xa9d5f00, 0xcff40b236921362c)` |
| cached prepaint | `+0xa11f874` → `+0xaa1c4c4` | `(0xaa1c4c4, 0xaa1fe9c, 0xfa2f2f160a849e8d)` |
| view prepaint | `+0xa119c68` → `+0xaa15104` | `(0xaa15104, 0xaa167cc, 0xda0e5bc00ee3484a)` |
| `dirty_views.contains` | `+0xa013c98` → `+0xa92c5dc` | `(0xa92c5dc, 0xa92c6e4, 0x2407d822007d6c58)` |
| `flush_effects` | `+0xa0e625c` → `+0xa9e3e30` | `(0xa9e3e30, 0xa9e62f0, 0x5afff5210584c1b9)` |
| `is_paint` | `+0xa0e0144` → `+0xa9dd81c` | `(0xa9dd81c, 0xa9dd85c, 0x504756c53f3cd051)` |
| notify | `+0xa0eb220` → `+0xa9e8e0c` | `(0xa9e8e0c, 0xa9e9438, 0x843e186f7f39e559)` |
| draw | `+0xa114580` → `+0xaa0db40` | `(0xaa0db40, 0xaa1305c, 0x796221cf7f476244)` |
| `draw_roots` | `+0xa0f7de8` → `+0xa9f67f4` | `(0xa9f67f4, 0xa9fbf1c, 0x86e5bf949e952c63)` |

- **Window fields that moved:** invalidator +0x37a8 → **+0x3980**, `refreshing` +0x4146 → **+0x43d0**, dirty views +0x3838 → +0x3ac0.
- **Unchanged:** invalidator's borrow +0x10, waker +0x38, phase +0x70, dirty +0x71; App's window slots +0x108/+0x110, 16 bytes each, odd version = occupied (walked at `+0xa9e556c`, which sets +0x43d0 and calls `set_dirty` for each).
- Phases: 1 at `+0xa9f6848`, 2 at `+0xa9f9550`, 3 at `+0xaa10588`, back to 0 at `+0xaa11dec`. Refresh still does nothing in 1 and 2, and still panics if the invalidator is borrowed mutably; Vinny still asks for 0 and 0.
- A cached view still renders again when `refreshing` is set: `+0xaa1df1c` reads it right after `dirty_views.contains` (`+0xaa1df10`), both jump to `+0xaa1cc98`.
- Find again: refresh is the 84-byte function that ends in a jump to `set_dirty`; `flush_effects` does the same in place for every window.

## lldb checks for the main session
Addresses are offsets from the executable's start.

| check | breakpoint | on screen | proof |
|---|---|---|---|
| panel store | `+0xbc73ac4` | any draw | `[x0]` is the same pointer each time on one account; Vinny's log says store #1 only |
| panel button | `+0x72b24d0` | app start | w0 = 0 then 1; a controller stands left of mute |
| panel click | `+0x6edb154` | click the controller | `[x3]` is Vinny's message; then `+0xbd7d780` is hit with w1 = 0x16 and the setting in Discord follows |
| own click | `+0x6edb154` | click mute | goes through to Discord, mute switches |
| typing | `+0xbd62b28` | SilentTyping on, type a letter, wait 2 s | hit once from Vinny; `[[x0]+0x2308]` is 0 after it; nobody sees you type |
| refresh | `+0xaa135e0` | delete a message with reactions (MessageLogger on) | `[[x0+0x3980]+0x70]` = 0 and `+0x10` = 0; the reactions turn gray at once |
| Streaming | read the word at `+0xe629634` | CustomRPC on, then off | 0x528000c4, then 0x52800084 |
