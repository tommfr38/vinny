# Port Rows: message row, Up arrow, hover toolbar (stable 2.0.101652)

> The build before today's. "Not yet seen live" below was true on 2026-12-17; today's addresses: [[Research/Port 989 Rows]].

Agent port-rows, 2026-12-17. Static reading of the new build only. Rules and tags: [[Research/Port 2.0.101652]]. Offsets are from vmaddr 0x100000000. How each hook was first found (687742, stale offsets): [[Research/Edit Last Message]], [[Research/Hover Toolbar]], [[Handoff Plugins]].

## 1. Up arrow (`edit_last.rs`): ported, tests pass, not yet seen live

**The predicate wasn't inlined.** It is `+0xbaef620`, the same leaf as before (172 bytes; 160 on 687742), with the same conditions in the same order.

| what | address | guard | in the module |
|---|---|---|---|
| "may you edit this message?" | `+0xbaef620` | `(0xbaef620, 0xbaef6cc, 0x3e6a9921cdfb7853)` | replaced |
| finder (Up) | `+0xbaf082c` | `(0xbaf082c, 0xbaf0a98, 0xb312021f1411d8a7)` | checked |
| `s/old/new` walk | `+0xbae9f00` | `(0xbae9f00, 0xbae9fdc, 0xc1fe06b19a4db04f)` | checked |

Contract, all [V] in the new code:
- **Arguments:** `x0` = the message's data (`Arc + 0x10`: `ldr x25,[x24,#-0x10]!; add x0,x25,#0x10` at `+0xbaf0a10`), `x1` = your user id (`store+0x31a8`). The first thing it does is compare `[[x0+0x1d0]+0x38]` (the author's id) with x1.
- **Message id at `x0+0x1e8`:** the finder returns `[Arc+0x1f8]` as the id to edit (`+0xbaf0a7c`), and `s///` returns `[x0+0x1e8]` as its id (`+0xbacc074`, stored at `+0xbacc7b0`).
- **Result:** x0, 0 = no; the yes path is `(u32 at x0+0x40) ^ 1`. Every caller tests bit 0 only (`tbz`/`tbnz w0,#0`). On 687742 `s///` compared with 0.
- **A no moves on to the next older message:** finder `+0xbaf0a28` goes back to the loop at `+0xbaf09dc`, which takes the back slice from its end, then the front slice from its end (newest first). The `s///` walk does the same at `+0xbae9f50` and `+0xbae9f9c`.
- **Callers:** three `bl`, no data references: `+0xbaf0a1c` (finder), `+0xbae9f48` and `+0xbae9f94` (`s///`; its test closure is now inlined into its walk, so the guard covers the whole walk).
- **Registers:** none of the three call sites keeps a value in x1-x17 or v0-v7 across the call (they use x19-x28, and the finder rewrites x8-x10). A Rust replacement is safe.
- **Hookable:** the first 16 bytes are `ldr; ldr; cmp; b.ne +0xbaef6b4`, as before. The branch leaves the patched bytes, and no branch in the function targets them.
- **Lock:** still called under Discord's cache read guard (`+0xabf02b0`: guard `+0xb103fe0`, drop `+0xabf3acc`), so the lookup must not block.

The path from the key: EditLastMessage → `+0x50cdc80` / `+0x51199e8` (two copies of the pane handler) → `+0x5236790` (pane_edit.rs:420) → `+0xabff03c` (ops-chat chat_host.rs:833) → `+0xabf02b0` → finder. The re-pick while editing (`+0x5237db4`, pane_edit.rs:488/501) uses the same finder. The command recall pick is `+0xbae9e6c` (not hooked, as before).

**Find it again:** `--lines chat_host.rs` → the function at ops-chat line 833 → its only `bl` → the third `bl` there is the finder → the only `bl` in its backwards loop followed by `tbz w0,#0` is the predicate.

**lldb checks** (S = slide; test channels only):
1. `br s -a 0x10baef620+S`, Up in an empty bar whose newest message is yours: `[x0+0x1e8]` = that message's id, x1 = your id, LR = `+0xbaf0a20`.
2. Hook on, newest own message a kept delete: Up opens the next older one; log "edit_last: passed over a kept delete".
3. `s/a/b` with the same setup edits the older one.

## 2. Message row (`message_row.rs`): the row's draw is ported (earlier versions: section 4)

`ROW = (0x54f94ec, 0x54f9ea0, 0x28d52826e68447d1)`. In the repo. Tested in a scratch copy synced from the repo on 2026-12-17 (247 passed, 0 failed, 2 ignored), and `points::hookable` says Ok on the real binary. Not yet seen live.

**The row's draw is `+0x54f94ec`** (2484 bytes, `row_view.rs:354/356/396/411`; Development `+0x3b96354`, old `+0x3bdb734`). All [V] unless marked:
- `x0` = the row view (kept in x20), `x1` = window, `x2` = its Context (x21: `[x2]` is passed as the App, `[x2+8]` is copied as the entity id into a weak handle at `+0x54f9ad8`), `x8` = the result. The first 16 bytes are four `stp`.
- The whole draw is synchronous, so `drawing()` is right for everything the row draws: ROW → `+0x50294f8` → renderer `+0x56416e8` (a pointer at `row+0x150`) → `+0x562c1cc` → `+0x5616d1c` → body builder `+0x55fb4b0`.
- Callers: `+0x53a6e20` and `+0x55793b8`. The second skips the draw when `[row+0x180]` is set and calls `+0x50542b8` instead: [G] a frozen or leaving row, which would not be red.

**The message id is still at `row+0x88`**, proved from the message itself to the row:
1. A view data constructor, `+0x4f914dc` (the preview row's), reads the message's own id (`[message+0x1e8]`, the offset section 1 re-proved) and stores it at view data `+0x7e0` (`+0x4f91618`), next to the `Arc<Message>` at `+0x7c8`.
2. The list keeps `Arc<view data>`, so the same field is Arc `+0x7f0`. That the list's items are the same type as the preview's rests on the layout (the 0x7f0 size, the option at Arc `+0x7c0` with -1 = none, the renderer's `Arc<Message>` at `+0x7c8`); the constructor the list itself uses was not found. If this were wrong, rows would not be matched and nothing would turn red; no memory is at risk, as the hook only reads the u64 at `row+0x88`. `+0x50e4d88` puts that Arc at the list item's `+0x40` (`+0x50e520c`).
3. `+0x54fda44` loads `[[item+0x40]+0x7f0]` and passes it as x1 to the props builder `+0x5546c00`.
4. `+0x5546c00` → `+0x54eafbc` stores x1 at its result's `+0x30` (`+0x54eb098`), copied to props `+0x88` (`+0x5546d7c`). The row starts with its props; the draw clones them from x0 (`+0x55798d8`).

**The colours (what `theme.rs::swap` needs):** the body builder copies the theme's whole table (`0xbc4` bytes, 753 colours) at `+0x55fb570`, inside the row's draw. Its source is the tagged reference at `T+0x40`, T = the message list's shared draw data. `+0x51514a4` fills that from the global theme (`+0x95460f4`), reference `theme+0x10/+0x18` (`+0x51515b4..+0x51515fc` → `sp+0xb0` → `sp+0x340` → T). Tag 0 = a static record (no refcount), 1 = Arc with the table at `+0x70`, others = Arc with it at `+0x10` [V].
- So a red row needs the tag to be 0 and the pointer to be the record `theme.rs` knows. Port UI found that a normal theme is exactly that (tag 0, record+0x60, the shape `theme.rs` asks for). With theme overrides the tag can differ, and then the draw reads a table Vinny doesn't swap: **nothing breaks, the row just isn't red.** Check 3 below confirms it live.

**`INTO_ANY` (research only, `VINNY_ROW_MAP`)** = `(0x9f19de4, 0x9f19ff4, 0x5e776132c19d2b1a)`: x0 = pointer to the Div, 0x88 bytes are moved out of it [V]. The probe had no hash check before, so on this build it would have patched an unrelated function; it now has one.

### Earlier versions
Redesigned and ported: section 4. The old way is gone [V]: 687742's hook knew the message's box by the ids inside it (`+0x78` / `+0x318`), and the new body element (`Lowered`, made only by `+0x560f028`) keeps no message id.

### What it needs from others
- `theme.rs` (colour, swap): does nothing while its addresses are 0, so without port-ui's theme a deleted row just isn't red.
- `settings_page::notify_entity` (redraw a row when it is deleted or cleared): returns false while the notify address is 0; the log then says "Discord refused a row redraw". It also reads the App's entity table at `+0x570/+0x578`, measured on 687742: **port-ui's to re-prove.**
- `map_box` (research only) now also checks `ui::enabled()`.

### lldb checks
1. `b` at image`+0x54f94ec` with **two consecutive messages by one author** on screen: the u64 at `x0+0x88` must differ between the two rows (a channel or author id would be equal), and be about 2^60. `[x2]` is the App; the low half of `[x2+8]` is odd.
2. Draw the same message twice: the same value at `x0+0x88`.
3. `b` at image`+0x55fb554`: x8 (the tag) is 0. Then at image`+0x55fb570`: x1 = the theme record's address + `colour_table.0` in `builds.rs`.
4. On screen, MessageLogger alone: a deleted message turns red, the next row doesn't, and scrolling away and back keeps both. Then MessageLogger off: no red.
5. Earlier versions: section 4's checks.

### Find again
`row_view.rs` in the strings; the function that names its lines 354/356/396/411 is the draw. The id: from the props builder (the callee of the draw's maker, `row_view.rs:1048`) to the store at `+0x88`.


## 3. Hover toolbar (`hover_bar.rs`): ported, not yet seen live

In the repo. Tested in a scratch copy synced from the repo on 2026-12-17 (247 passed, 0 failed, 2 ignored); all 36 guards recomputed from the source against the real binary; `points::hookable` says Ok for the five hooked functions.

Same design as before ([[Research/Hover Toolbar]]). Every fact was read again in the new code. Two things changed shape: the button function and the deliver.

### What maps to what
| Old | New | Evidence |
|---|---|---|
| bar `0x45529b0` | `+0x6ac6928` (972 B) | [V] x0 = props, x1 = theme, w2 = scale byte, returns the wrapper box. Only reached from the row renderer: `+0x51a9ee4` → `+0x6ac7070` → `+0x6b99150` (pushes and pops a scale scope) → bar |
| other bar (`props+0x4c`) `0x4552228` | `+0x6ac6684` | [V] only `delete`, variant 52; built when the byte is 1 |
| react adder `0x4525000` | `+0x6af60f8` | [V] (pill, &flag, &env) -> pill; one caller, the bar |
| button `0x452900c` + `0x4528c74` | `+0x6b04a9c` (1508 B) | [V] **the small wrapper was inlined into every adder.** Now called directly: (env, id, len, icon, &spec, kind, danger, enabled) -> box. Spec = label 24 B, id, len, icon u16 `+0x28`, danger `+0x2a`, kind `+0x2b`, enabled `+0x2c`; read in react, edit and delete (delete: danger 1, kind 0xf). The function itself only reads the label from it |
| deliver `0x3d37de8` | **three functions**, below | [V] |
| downcast `0x458c244` | `+0x6d2dd30` | [V] (&Rc<dyn Any>) -> data or null. TypeId is now `050c33526547b38f_e880ce47af55a9b0` |
| child `0x540aedc` | `+0x85c44e8` | [V] (box, box) -> box |
| new `0x5b84694` | `+0x8ea9cec` (`+0x62d9264` is a jump to it) | [V] () -> box |
| style `0x41b4358` | `+0x8688f00` | [V] (&mut box) -> &mut style. Discord's own `absolute()` (`+0x86975c8`) calls it and sets `+0x275 = 1`, as Vinny does |
| attach `0x45326f0`, bounds factory `0x4527b50` | `+0x6b2b764`, `+0x6b00fb8` | [V] |

- **Props: unchanged** (0x70 bytes) [V], read both where they are built (`+0x51aad08..+0x51aae48`) and in the bar: id `+0x38`, extras ptr/len `+0x20/+0x28`, quick reactions ptr/len `+0x8/+0x10` (0xf0-byte items), flags `+0x31..+0x35`, `+0x44..+0x46`, `+0x49`, `+0x4c`, `+0x61`, publish `+0x69` (`cmp w8, #2` skips), open kind `+0x6a`. The bar only reads them.
- At "none" every part leaves itself out [V]: each adder is `ldrb; cbz` back to the pill, the extras loop ends at once on an empty slice, the quick reactions skip every item when `+0x31` is 0, the divider isn't built and the optional child does nothing with null.
- **The message group is 159 now (was 150)** [V]. Variant 50 (click) has its kind at `+0x18`, variant 57 (bounds) at `+0x28`, both with the id at `+0x10`, as before.
- Icon numbers moved (Add Reaction 0x20c, Edit 0x1ec, Delete 0x288, "..." 0x1a7). **Clock is still 0x88** (port-menus, [V]); the bar numbers icons as the menus do (Pencil and Trash match).
- **Kinds** [V]: Discord's are 0..0xf in all adders and extras. In the button the kind is only compared with 8 and the env's open kind, and copied into variants 50 and 57. So 0xC0 and up stays Vinny's.

### The deliver: why three hooks
Discord's handler must never see a kind of 0xC0 or more. The TypeId is tested in one place in the whole program: of everything that loads or builds it, 14 are `type_id` functions and the only other one is the downcast `+0x6d2dd30`. (All of `__text` was scanned for ADRP + ADD or load, ADR, literal loads and `movz/movk`; the 16 bytes sit in the file once, at `+0xe241d10`.) Its only caller is the abort wrapper `+0x6aa4cdc`, and that has six callers, in three handlers [V]:

| Handler | Hooked | Covers | Arguments |
|---|---|---|---|
| chat crate | `+0x562a830` | its direct call (`+0x562a880`) and its scoped half (`+0x562c048` → `+0x562c0ac` → `+0x562c130`), whose only way in it is | (window, app, &handler, &message) |
| quests crate, its own copy | `+0x92db78` | the same two halves | the same |
| flagged message view | `+0x6b05fb8` | itself | (closure, &message, window, app) |

The flagged view also has a by-value twin, `+0x6b12d18`. It is not hooked: the handler is kept in an `Rc<dyn Fn>` (`+0x6ae5aec` allocates it with two counts), and a by-value call is impossible through an `Rc`. The toolbar is only built by the chat's row renderer, so in practice only the first hook should ever catch something; the other two make it true by construction.

### lldb checks (MessageLogger on, every other plugin off)
1. `b` at image`+0x6ac6928`, hover a message: `x0+0x38` = the id the row draw had at `row+0x88` for that row; `x0+0x4c` = 0; `x0+0x69` = 2 in an ordinary channel; the backtrace has `+0x6b99188` and `+0x51aae4c`.
2. `b` at image`+0x6b04a9c`, hover a message with the clock: one stop with `x5 >= 0xc0`, `w3 = 0x88`, `w6 = 0`, `w7 = 1`.
3. `b` at image`+0x562a830`, then hover and click Discord's Edit: `x3` points at the message; `[[x3]+0x10]` is 159, the next word `0x8000000000000032` for the click (`...39` for bounds).
4. **The one that matters:** `b` at image`+0x6aa4cdc`, hover and click the clock. It must never stop with a message whose kind byte (`+0x18` for variant 50, `+0x28` for 57, from the data) is 0xC0 or more.
5. On screen: the list in [[Research/Hover Toolbar]], "Hook recipe", steps 1 to 8. New here: check the empty bar on a kept delete with no plugin button (step 6), as the box now passes through `+0x6b19638` before it is added to the row.

### Not proved without Discord running
- [G] That an empty, absolutely placed box still takes no room and catches no mouse (it did on 687742).
- [G] That the chat's handler is the one the toolbar's messages reach. Either way they are caught; if not, the click works through another of the three.

### Find again
`hover-bar` in the strings names the wrapper `+0x6ac71a4`; its callers are the bar and the other bar, and the one that names `rule` is the bar. The adders are its callees in order. For the deliver: the 16 bytes a bar message's vtable `type_id` returns (vtable from the attach function), then the only function that builds them with `movk`, then every caller of its caller. **If that gives anything but these three handlers, stop: a route would be open.**

## 4. Earlier versions (Inline Edits, `message_row.rs`): ported, not yet seen live

Vinny replaces `+0x506ca8c (column, &args) -> column`, the function that adds an ordinary message's text to the column that already holds its name. A message with earlier versions gets one line for each added first, then Discord's function runs. So they sit under the name, above the text, in the text's column, oldest first. Guards: 45 ranges (20 called, 25 relied on), all match; `points::hookable` is Ok.

**Not the first sketch:** that was an `around` on the body builder `+0x55fb4b0`, wrapping its result in a column. Its result holds the whole row (avatar, name, text), so anything wrapped around it lands above the name, which the owner had already turned down. What it returns was therefore not measured further: nothing needs it.

**Corrects earlier notes:** the 0xe18-byte struct `+0x875335c` builds is the *environment* (theme, locale, labels), not the rich text. And the content function `+0x5041290` draws only **system** messages (join, boost, call: its element ids are `system-icon-`, `boost-message-`, `system-time-`).

### From the row to the text [V]
Row draw → body builder `+0x55fb4b0` → runtime table (slot `+0x20`) → `+0x51acd08` → row renderer `+0x51a9ee4`. There `[x27] == 2` means an ordinary message → `+0x51a7954` (only caller `+0x51aa300`); anything else is a system message → `+0x5041290`. Then `+0x50f1110` (called twice, both in `+0x51a7954`) → **`+0x506ca8c`** (only caller `+0x50f1274`) → `+0x6aef48c` → `+0x6aee6bc` (`markup/src/chat/tree.rs`), the text.

- The result type is one `leyline` box: a pointer to an `Rc`, moved in and out in x0. Nothing goes through x8, nothing is on the stack. `+0x506ca8c` reads x0 and x1 only.
- **The column is a flex column in cozy and compact** [V]: made by the row renderer with `+0x86974fc` + `+0x8697694` (display and direction, style `+0x277` / `+0x278`). The six adders in between (`+0x506d98c`, `+0x506da20`, `+0x506db30`, `+0x506dbf0`, `+0x506dc88`, `+0x506fdc4`) only set padding and margin. The second call site makes its own box, also a flex column. What is added between name and text is absolute (`+0x506ca10`, `+0x506d0a4`) or what takes the text's place (`+0x506f67c`, see the byte below).
- **args** (x1, on the caller's stack, 0x48 bytes): `+0` → a byte, 1 = the text is drawn; `+0x8` → the message, its id at `+0x1f8` (Discord formats the same field into `message-edited-{id}`); `+0x20` the env; `+0x30` → f32 hang; `+0x38` the leading box or 0; `+0x40` Discord's "(edited)" mark or 0.
- The byte is 0 when the renderer's args hold a replacement for the text (`+0xd0`, a closure whose box `+0x506f67c` adds), or when there is no text, no leading box and no mark. An edited message has the mark, so 0 there means a replacement: no lines then. [G] The replacement is the inline editor; Vencord's old versions go away while editing too.
- **Compact mode:** time and name are the leading box, on the text's first line. It is only made when `props+0x60` is set, the block that also makes `compact-avatar`. Vinny then takes it out of the args (0 = none) and puts it on its own line first, built as Discord builds it at `+0x51a8394` when something else comes before the text. Vencord's old versions also come between the name and the text there.

### What a line is made of [V]
All of it by Discord's own functions, as Discord makes its own text (`+0x6aedc1c`) and mark (`+0x6bfbbe8`): text 16 px on 22 px lines, the env's weight (`env+0x234`), min-width 0 so a long text wraps; "(edited)" 10 px on 22 px, flex none, 4 px left margin, the label from `env+0x118`, so in Discord's language: the env builder `+0x875335c` formats `MESSAGE_EDITED` with `({})` and stores it there (`+0x8753580`). Sizes are multiplied by the zoom and the chat font scale as theirs are (`+0x52a4c28`, `+0x52a4c08`, `+0x9d24dd4`). Colours as on 687742: `text-default` at 80 %, red 460 at 80 % once deleted, the mark in `text-muted`.

- Text goes in with `+0x73b7e94 (box, &SharedString)`: it moves the 24 bytes into a 32-byte child entry (tag 1). A child box goes in with `+0x85c44e8` (tag 0). Both end in the same push, `+0x8da3c3c`, so nothing unset is ever read or written.
- Each line of a text goes into a box of its own in the text's flex column, as Discord's paragraphs do, so nothing depends on how the kit draws a line break or several texts side by side.
- The earlier text is plain (no Markdown), as on 687742.

### Every way into it, and every other way message text is drawn
`+0x506ca8c` has one caller, so the question is who reaches the row renderer.

| Route | What happens |
|---|---|
| Ordinary messages in the chat, cozy and compact | earlier versions shown |
| `+0x513d260`, the row renderer's second way in (three entries of the table at `0x18a00e48`; who calls them was not found) | same function, so shown if that message has any |
| `+0x560b8fc` → the body builder (slot `+0x38` of the row kit `0x18a3ec30`; who reads that kit was not found) | the same |
| Search results and pins: `message-preview/src/preview_row_view.rs`, a row view of its own behind a runtime table | [G] ends in the same row renderer, so shown. If not, unchanged. They aren't told to redraw when a new edit arrives; they follow at their next draw |
| Reply bar above a message (`+0x6ac0cfc`) | never reaches it: current text only, as in Vencord |
| Forwarded messages (`+0x51acf2c` → `+0x506eeec`) | never reaches it: unchanged |
| System messages (`+0x5041290`) | never reaches it; they can't be edited |
| Embeds (`+0x5690d9c`, `+0x567f574`), polls (`+0x570db90`), components (`+0x36f2688`), AutoMod alerts (`+0x6b3269c`), text file previews (`+0x6b409f0`) | never reach it: unchanged |
| Flagged message view (`+0x6ac4eb0`) | its own renderer: unchanged |

### lldb checks (MessageLogger on, every other plugin off)
`+0x506ca8c` is hooked, so break on its caller's call instead, image`+0x50f1274` (the probe line works there as it is an instruction, without `ret=`):
1. `0x50f1274:text:12:x1+0x8>0x1f8,x1+0x38,x1+0x40`: the first value is the id the row draw has at `row+0x88`; `x1+0x38` is 0 in cozy and not 0 in compact; `x1+0x40` is not 0 for an edited message only.
2. The log says once "MessageLogger: N earlier version(s) drawn above a message's text" (a count only).

On screen:
1. Edit a message twice: two old lines under the name, oldest first, each with "(edited)", dimmer than the text. The message above and below are unchanged.
2. Delete it: the same lines in dim red.
3. An old text longer than the chat is wide wraps, and "(edited)" stays at its right.
4. An old text of several lines, one of them empty, keeps its lines.
5. Open the inline editor on it: the lines go, and come back on Escape.
6. Compact mode: time and name on a line, old versions, then the text, all at the same left edge.
7. Zoom and chat font size: the old text stays as big as the new.
8. MessageLogger off: no lines, and compact mode looks as before.

### Not proved without Discord running
- [G] How the lines look: that the kit wraps a long text in a flex row as it does in Discord's own text column, and that the mark sits level with the last line.
- [G] That the replacement for the text (byte 0) is the inline editor. If it is something else, the lines are left out there too.
- [G] That search results and pins end in this function.
- What the second call to `+0x50f1110` (`+0x51a86c4`, its own inner flex column) is for. The lines go into that column, above the text, the same way.

### Find again
`message-edited-{id}` in the strings names the function that finishes the "(edited)" mark (`+0x4f63540`); its only caller is the ordinary message path. From there take the function called twice with the column in x1 and an args struct in x0; the hook is its callee that loads a byte through `[x1]`, returns x0 unchanged when it is 0, and otherwise calls `markup/src/chat/tree.rs`. Re-prove the args from that caller before taking any hash.
