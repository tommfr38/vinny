# Pin DMs - Menus and keys

> Written before the live tests of 2026-12-24. What was seen on screen, and what wasn't: [[Pin DMs]].

Agent notes for [[Pin DMs]], 2026-12-24. Discord stable 2.0.101989, offsets from vmaddr `0x100000000`. Read from the frozen binary only; **nothing was run**. [V] read in the code, [G] guess.

## A. Keys

**The lead was wrong [V].** `+0x6fcaac0` and `+0x6fb1ff8` are the *server* walk (previous and next server), not the DM walk: the ids are looked up as "last channel of this server" (`+0xbdc3088`), and `+0x6fd7000` (Cmd+1 to 9) indexes the same list. Don't hook them. The rows are server-list entries of 0x40 bytes, folders included.

### Plain steps (Alt+Up/Down)
| Function | What it does |
|---|---|
| `+0x6fd3c50(x0 workspace, w1 step ±1, x2 window, x3 cx)` | the walk. Asks where you are: 1 = home, 2 = a server, 0 = the Favourites list |
| `+0x6fd41cc(x0 workspace, w1 step, x2 &place (0x118 bytes, moved), x3 window, x4 cx)` | the home part [V]. Builds the fixed rows, then adds the DMs |
| `+0x6fd1b90(x0 workspace, x1 app) -> (x0 ptr, x1 len)` | the DM ids in list order, a borrowed slice of u64. **The DM list itself draws from the same function** (callers `+0xfac428` to `+0xfad14c`) |
| `+0x713838c(x8 out Vec, x0 &fixed rows, x1 their end, x2 &ids, x3 how many)` | joins both to stops of 16 bytes: `{u8 0, u8 row}` or `{u8 1, .., u64 channel}`. One caller, `+0x6fd460c` |
| `+0x71382b4(x8 out, x0 stops, x1 len, x2 &current or 0, w3 step)` | finds the current stop and steps, with wrap (`+0xa8ab204`). Current not in the list: down goes to the first, up to the last |
| `+0x6fcb1dc(workspace, &place, window, cx)` | opens it |

- **The fixed rows are in the walk [V]**: Friends (0) and up to seven more (1 to 7, each only when shown), first and in the order of the list, as in Vencord (`[...getStaticPaths(), ...channelIds]`).

### Unread and mention steps (Alt+Shift+Up/Down, and with Ctrl)
`+0x6fcb48c(workspace, w1 mode, w2 step, window, cx)` (mode 0 unread, 1 mentions; at most one per 50 ms) -> `+0x6fd7cf8` (same arguments) -> `+0x94c1a88` -> `+0x9484338` -> `+0xa8ab068`, the candidates of one place [V]:
- place 1 (home): `+0xe16e450(x8, cache)` gives the DM ids as an owned `Vec<u64>`, newest message first; `+0xa8b1b44(x8 out, x0 &iterator)` turns each into 24 bytes with its counts.
- The iterator: `{buffer, next, capacity, end, cache}`, five words, moved in.
- The search starts after the current channel, goes on to the other places (home and servers), then wraps. No fixed rows here.
- `+0xe16e450` has 15 callers: don't touch it.

### What to hook for the order
Both hooks change only what the keys walk, not the list. `Pinned::keys(me, recent)` in `plugins/pin_dms.rs` already gives the right order (pins of open categories, then the rest).

1. **Plain steps: `inline::install` on `+0x713838c` [V].** Its ids (x2, x3) are only read during the call, so the replacement calls the original with a `Vec<u64>` of Vinny's own in their place. The fixed rows (x0, x1) go through as they are and stay first. It has one caller, so the DM list is not touched.
2. **Unread and mention steps: `inline::around` on `+0xa8b1b44` [V].** Its x0 is the iterator `{buffer, next, capacity, end, cache}`. In `before`, reorder the u64s between `next` (+8) and `end` (+0x18) in place, and lower `end` if there are fewer. Never change the buffer or the capacity: the function frees the buffer by its capacity. One caller, the home part of the walk (a second hit of the call scan lies outside the code section and is data).

Not to hook: `+0x6fd1b90` (the list draws from it), `+0xe16e450` (15 callers), `+0xa8ab068` (takes stack arguments, `around` would break it).

- A DM in a collapsed category is not in the walk. If it is the open one, a plain step down goes to the first stop and up to the last [V], as for any current channel that is not in the list.
- [G] `recent` is in the same order in both hooks (newest message first). With the pin order "last message" it matters, with the custom order it doesn't.

```rust
const STOPS: Range = (0x713838c, 0x7138514, 0xb1f1b51ff849da4d);
const COUNTS: Range = (0xa8b1b44, 0xa8b1cc8, 0x553418e2448f8d5b);
type Stops = unsafe extern "C-unwind" fn(*const u8, *const u8, *const u64, usize) -> [u64; 3]; // x8

/// Our order for `ids`, if it is a different one.
fn ordered(ids: &[u64]) -> Option<Vec<u64>> {
    let me = crate::gateway::screen_account()?;
    let keys = pinned().as_ref()?.keys(me, ids);
    (keys.len() <= ids.len() && keys != ids).then_some(keys)
}
unsafe extern "C-unwind" fn stops(from: *const u8, to: *const u8, ids: *const u64, n: usize) -> [u64; 3] {
    let ours = catch_unwind(|| if n == 0 { None } else { ordered(unsafe { from_raw_parts(ids, n) }) }).ok().flatten();
    let (p, n) = ours.as_ref().map_or((ids, n), |v| (v.as_ptr(), v.len()));
    unsafe { original(from, to, p, n) } // `ours` lives until here
}
extern "C" fn counts_before(_: u64, regs: *const [u64; 9]) { let _ = catch_unwind(|| unsafe {
    let it = (*regs)[0] as *mut u64;
    let (next, end) = (it.add(1).read(), it.add(3).read());
    let n = end.saturating_sub(next) / 8;
    if n == 0 || n > 100_000 { return; }
    let ids = from_raw_parts_mut(next as *mut u64, n as usize);
    if let Some(v) = ordered(ids) { ids[..v.len()].copy_from_slice(&v); it.add(3).write(next + v.len() as u64 * 8); }
}); }
```
The array of three words comes back through x8 in Rust as in Discord (larger than 16 bytes). `Pinned`'s lock must not be held while the original runs.

## B. Menus

### The two builders (both already hooked by `menus.rs`)
| Menu | Builder | Where ours goes |
|---|---|---|
| DM (the user menu) | `+0xf26454`, x3 = `{u64 has channel, u64 channel id, ..}` | right before the item whose element id is `close-dm` |
| Group DM | `+0x1f65aec`, x0 = channel id | right after the separator before "Leave Group" |

- **`close-dm` is an element id in the DM menu [V]** (same string as Vencord's). Discord itself splices items in front of that id for its overlay (`+0x1ea7970`, compare at `+0x1ea7ef8`). It is only there when the menu was opened for a DM; no such item, no "Pin DMs".
- **"Leave Group" has no element id [V].** Its constructor `+0x1e2677c` has one caller, the group DM builder. It is recognised as "Mark As Read" is there today: by its click handler, `+0x1e590a4` (slot 5 of the vtable `+0x19df9d18`). `menus.rs` runs before anything wraps the handler: the builder ends in `+0x72399c4` -> `+0x713bfc4`, which only moves and drops items.
- Order of the group DM menu [V]: Mark As Read, separator, mute (if not muted), an optional item, Discord's own Pin/Unpin, separator, Invites, Edit Group, separator, (more, separator), a mute status item, separator, mute (if muted), Leave Group, then in developer mode a separator and Copy Channel ID. "Start of the group" = go back from Leave Group to the nearest separator, insert after it. With a muted group DM ours therefore comes before the mute item [V], as Vencord's `unshift` does with its group.

**Where they are used.** The user menu's inner function `+0x713771c` is reached through 14 makers, the group DM menu through `+0x725fb14` (10 callers). Seen (the number of callers is [V], the names are [G], from the source paths near them): the DM list (`discord-desktop-private-channels/src/ui/sidebar/dms.rs`), the quick switcher, the friends list, server event cards; the rest not named. Since both builders are hooked themselves, all are covered.

### A submenu item
An item is 0x220 bytes. The first word is its kind: 2 action, 4 separator, 5 header, 6 and up a custom element, **0 or 1 a submenu**, -1 none [V, from the drop `+0x70e7904` and the constructors].
```
submenu:  +0x00  0 or 1      content: 1 = built only when needed, 0 = also built for the menu's fingerprint
          +0x08  Rc          the content closure {strong, weak, closure at +0x10}
          +0x10  vtable      {drop, size, align, call_once, call_mut, call}
          +0x18  2           click on the parent item itself: 2 = none (else 0/1, Rc +0x20, vtable +0x28)
          +0x30  Entry       0x1f0 bytes (an action has it at +0x20)
```
- **Content closure:** `call(x0 data, x1 &mut Workspace, x2 &Context, x8 out Vec<MenuItem>)`, called through slot +0x28 [V, `+0x6f43dd4`]. The Vec is `{capacity, pointer, length}`, empty = `{0, 8, 0}`, and becomes Discord's: its memory must come from Discord's allocator, which `PUSH` does.
- It can be called any number of times: **build new items on every call**, never hand out the same ones.
- It runs while the Workspace is being updated. It must not wait for the vinny thread (`native::menu_plan` waits up to 60 ms) and must not call gpui's update on the Workspace (it panics). So the children are computed with the plan and kept in the closure.
- Examples in Discord [V]: "Add to Group", `+0x1e25a78`: content kind 1, click 2; **this is the shape to copy**. The mute item, `+0x7118138`: content kind 0 with a click handler.
- The user menu goes through a normaliser (`+0x7133fb4`) after our hook, which wraps content and handlers in new `Rc`s and handles kinds 0 and 1 [V].

**Ownership.** Discord drops the submenu with `+0x70e7904`: the entry at +0x30, then the content `Rc` (drop slot of our vtable, then its dealloc with our vtable's size and align), then the click unless it is 2. So: the `Rc` from Discord's `ALLOC`, everything in the closure from Vinny's allocator and freed by our drop slot, and the item forgotten after the push.

**Colours.** Byte Entry+0x1ee, written by `+0x71ff8f8`: 0 normal, 2 danger (31 of the 36 calls with a fixed value; Delete Message), **1 brand**: Discord sets it on "Invite to Voice" / "Invite to Channel" (`+0x2cc640c`) and "Invite to Server" (`+0x2ccb0bc`) [V that it's these, G that it looks like brand]. 4 is used once, in the call tile's menu; not looked into.

**Separators** are items with the first word 4 and nothing else; the drop does nothing for them [V].

**Labels that aren't fixed** (category names): make a `SharedString` with Discord's `+0xab8832c(x8 out, x0 text, x1 length)`, already in `translation_row.rs` as `STRING`. It owns its text, `Entry::new` takes it over and Discord frees it: nothing leaks. `menus.rs` today only takes `&'static str`.

**Element ids** are optional (Leave Group has none). Leave children without one: `element_id` keeps one string per tag for good, and names must not end up in ids.

## C. Opening a menu of our own

**The easy way in is `+0x713756c` [V]:**
```
+0x713756c(x0 &mut Workspace, s0 x, s1 y, x1 key text, x2 key length, x3 &Vec<MenuItem> (moved), x4 &options (moved), x5 &mut Context<Workspace>)
```
No result, no stack arguments. It makes the key a `SharedString`, tidies the items (`+0x7238eb0`, puts a placeholder if empty), wraps them as a fixed list and calls the opener `+0x7258794`, which has 40 callers and opens every context menu read here.
- Discord's own example: `+0x1f52de4` (key of 21 bytes) fills the options as below.
- The opener makes the menu entity and shows it as a popover of the Workspace under that key; one open under the same key is closed first (`+0x6fa9704`) [V]. So the Workspace owns the menu, and a click outside, Escape and a click on an item close it as they do Discord's [G].
- **Options, 0x48 bytes [V]:** +0x00 u32 0 (1 = width as f32 at +4), +0x08 u32 0, +0x10 u32 0, +0x25 u8 0xff, +0x28 u8 0xff (no title; else a `SharedString`), +0x40 u16 0. The rest isn't written by Discord.

**What Discord does on a right click [V]** (channel row, `+0x2c9c694(data, event, phase, hitbox, window, app)`): goes on only if the phase is 0, the event's button (+0x10) is 3 and the hitbox is hovered (`+0xa9ede7c(hitbox, window)`); takes the position with `+0x9f37104(x8 out, event, window)` (x and y as f32 at +0 and +4 of the out value, 0x18 bytes; when the event's word at +8 isn't 0 it takes the window's mouse position instead, window+0x42e0); then `+0x2cade5c` writes 0 to app+0x5f0 (the event goes no further) and updates the Workspace.

**From a header Vinny draws:**
1. Add a mouse-down listener to the header's div as `ui::on_press` does (it doesn't look at the button: ours must check for 3; the existing left-click use must check for 2, or a right click also collapses the category).
2. In it: phase 0, button 3, hovered; position by `+0x9f37104`; `question::root_of(window, app)` for the Workspace's entity id (private now, make it `pub(crate)`).
3. `question::UPDATE` (`+0xa9e7b14`) on that entity with a closure of ours; its slot +0x20 is called as `(data, &mut Workspace, any vtable, app)`.
4. In the closure: build the Context `{app, weak handle (0x20 bytes, from +0xab29d18(x8, x0 &entity))}`, the items and the options, call `+0x713756c`, then free the weak handle with `+0x1569914(context + 0x10)`.
5. Before use, compare the type id: slot +0x18 of the any-vtable writes it through x8 (two words; in Rust declare the result as `[u64; 3]`, as `drive_upload.rs` does); Discord compares with `4ae0e8f979a64bb4`, `eaf9cb88df5d46f9`. A window whose root isn't the Workspace must be left alone.

The items are read from `PINNED` at the click, on the UI thread, so nothing waits.

## D. Code to add

### `crates/vinny/src/core.rs`
```rust
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum MenuColour { #[default] Normal, Danger, Brand }
#[derive(Clone, Copy, Debug)]
pub enum MenuPlace { After(&'static str), Before(&'static str), StartOfLeaveGroup }  // replaces MenuStyle::after

/// A line of a submenu, or of a menu Vinny opens itself.
#[derive(Clone, Debug)]
pub enum MenuLine { Separator, Item { label: String, colour: MenuColour, choice: String } }

// MenuItem gets:  pub children: Vec<MenuLine>      (empty: a plain item)
// MenuSubject gets: pub choice: Option<String>     (which line was clicked)
// Plugin gets:
fn menu_lines(&self, _tag: u16, _target: &MenuSubject, _cfg: &Config) -> Vec<MenuLine> { Vec::new() }
```
`menu_plan` fills `children` from `menu_lines` when it collects the visible items. `choice` for PinDMs: `add`, `pin:<category id>`, `unpin`, `up`, `down`; for the header `edit:<id>`, `cat-up:<id>`, `cat-down:<id>`, `delete:<id>`. Don't derive a `Debug` that prints labels into the log: they are the user's words.

### `crates/loader/src/menus.rs`
```rust
/// An owned label; Discord frees it.
unsafe fn label(f: &Fns, text: &str) -> [u64; 3];                                   // STRING
/// An action with any label and colour; `action` becomes a call of it.
unsafe fn line(f: &Fns, l: &MenuLine, tag: u32, s: &MenuSubject) -> Option<Item>;   // Separator: first word 4
unsafe fn submenu(f: &Fns, i: &MenuItem, s: &MenuSubject) -> Option<Item>;
/// Before the item with this element id.
fn place_before(ptr: u64, len: usize, id: &str) -> Option<usize>;
/// After the separator before the item with this click handler.
fn start_of_group(ptr: u64, len: usize, handler: u64) -> Option<usize>;
/// Opens a menu of Vinny's at a point of the window. UI thread, in a listener.
pub(crate) unsafe fn open(window: u64, app: u64, at: (f32, f32), key: &'static str, tag: u32, lines: Vec<MenuLine>, s: MenuSubject);
```
```rust
#[repr(C)] struct Lines { tag: u32, subject: MenuSubject, lines: Vec<MenuLine> }
#[repr(C)] struct RcLines { strong: u64, weak: u64, lines: Lines }

unsafe fn submenu(f: &Fns, i: &MenuItem, s: &MenuSubject) -> Option<Item> {
    let rc = alloc(size_of::<RcLines>(), align_of::<RcLines>()) as *mut RcLines;
    if rc.is_null() { return None; }
    rc.write(RcLines { strong: 1, weak: 1, lines: Lines { tag: i.tag, subject: s.clone(), lines: i.children.clone() } });
    let mut item = Item([0; ITEM / 8]);
    item.0[0] = 1;                              // content built when needed
    item.0[1] = rc as u64;
    item.0[2] = &LINES as *const VTable as u64;
    item.0[3] = 2;                              // no click on the parent
    item.0[6..6 + ENTRY / 8].copy_from_slice(&entry.0);   // entry made as in `action`
    Some(item)
}
/// The content closure. x8 = the Vec: a [u64; 3] result.
unsafe extern "C-unwind" fn content(data: *const Lines, _workspace: u64, _cx: u64) -> [u64; 3] {
    let mut out = [0u64, 8, 0];
    let _ = catch_unwind(AssertUnwindSafe(|| for l in &(*data).lines {
        let Some(item) = line(f, l, (*data).tag, &(*data).subject) else { continue };
        push(&mut out, &item);
        forget(item);
    }));
    out
}
static LINES: VTable = VTable([drop_lines, size_of::<Lines>(), align_of::<Lines>(), content, content, content]);
```
- `call_once` of an `Rc<dyn Fn>` is never used, so the same function can stand there (as `CLICK` does today).
- `Click` gets `choice: Option<Box<str>>`, freed by `drop_click` like `text`.
- Placing: push, then `last_to(out, at, 1, len + 1)`. `last_to` does nothing if `at` is already the end.
- `start_of_group`: `(0..at_leave).rev().find(|&i| kind_of(i) == Some(SEPARATOR)).map_or(0, |i| i + 1)`.
- `item_id` and `handler_call` already work for all of this. `log_first` and `shape` log counts only; keep it so.
- `install`: check the new ranges below; if one fails, only the submenu, or only the own menu, stays off, with a line in the log.

## E. Hooks and guards

| Address range | FNV hash | How | Stack arguments |
|---|---|---|---|
| `0x713838c..0x7138514` plain steps' stops | `b1f1b51ff849da4d` | **new**, `inline::install` | none |
| `0xa8b1b44..0xa8b1cc8` unread counts | `553418e2448f8d5b` | **new**, `inline::around` (before only) | none |
| `0xf26454..0xf283dc` DM menu | `1c9fc6fcbf42f757` | exists, `around` | none |
| `0x1f65aec..0x1f66630` group DM menu | `9de997b731455aee` | exists, `around` | none |

Called or relied on, not hooked (check the hash at install):

| Range | Hash | What |
|---|---|---|
| `0x713756c..0x7137670` | `14e138adc191b998` | open a menu from a Vec of items |
| `0x7258794..0x72587fc` | `c8d37cd355baa1e8` | the opener it calls |
| `0x725760c..0x7257d98` | `2b3028d9460fc9bc` | the opener's body (options layout) |
| `0x7238eb0..0x7238f7c` | `02edd21eed48e920` | tidy, takes the Vec over |
| `0xab8832c..0xab883bc` | `95beb5fc2ea55859` | text to `SharedString` |
| `0xab29d18..0xab29d50` | `d4eeebe9097f943f` | weak handle of an entity |
| `0x1569914..0x1569948` | `bcbb73c8edecd1e9` | free a weak handle |
| `0x9f37104..0x9f371b0` | `c81accd63ab844ad` | position of a mouse event |
| `0xa9ede7c..0xa9edf3c` | `863983e2a81cd66e` | hitbox hovered |
| `0xa9e7b14..0xa9e7d28` | `3c638c83832d8309` | gpui update (in `question.rs`) |
| `0x1e590a4..0x1e590f8` | `2f62a47c38e184a9` | Leave Group's click handler |
| `0x1e25a78..0x1e25b28` | `b14c607fe7e2b59a` | witness of the submenu layout ("Add to Group") |
| `0x70e7904..0x70e7a2c` | `88ae8387508aeb2d` | item drop (in `menus.rs`), witness of all kinds |

**Never `around`:** `+0xa8ab068` (`0xa8ab068..0xa8ab1ac`, `d5fcf48deec035f9`), it has two stack arguments.

### Risks
- **Crash:** a wrong entry offset for the submenu (0x30, not 0x20); an item both pushed and dropped (forget it after the push); a panic crossing into Discord (every callback catches it); updating the Workspace while it is already being updated (only from a listener, never from the content closure or while drawing).
- **Wrong drop:** content memory not from Discord's allocator; the same Vec or items returned twice by the content closure; items used again after `+0x713756c`, which takes them over even if nothing shows.
- **Leak:** the weak handle of the Context if step 4 is left out; the `Rc` if `Entry::new` or the push fails after it was made. Small, once per case.
- **Missing item, no crash:** `native::menu_plan` gives up after 60 ms; the group DM item needs Leave Group's handler hash.
- **Stale:** the submenu keeps the state from when the menu opened. The plugin must check again on the click that the category still exists and the channel isn't pinned already.
- **Threads:** the `Rc`s aren't atomic; build and drop on the UI thread only.

### To confirm live
Offsets are from the image base.
1. Alt+Down on the home screen: breakpoint `+0x713838c`. x2 = ids in the order of the DM list, x3 = how many, x0..x1 = the fixed rows, a byte each.
2. Alt+Shift+Down: breakpoint `+0xa8b1b44`. `x0[1]..x0[3]` = the same ids. Not hit by Alt+Down, nor when a server is asked.
3. Right click a DM: breakpoint `+0x7258794`. x0 = the Workspace, s0/s1 = the mouse in the window. Then `close-dm` in the first log line of the DM menu or by reading the ids.
4. Right click a group DM: the item with handler `+0x1e590a4` is there and is Leave Group.
5. Our submenu: opens on hover, comes back after leaving it, and `content` is called with x8 = a Vec on the stack. Open and close it 50 times, no crash, `drop_lines` as often as it was made.
6. Colour 1 looks like the brand colour.
7. Our header's menu: closes by a click outside, Escape and a click on an item; a second right click replaces it; the header isn't collapsed by the right click; same position as Discord's own with the app zoomed.
8. A right click arrives in the mouse-down listener (not only on release).
9. The muted group DM: "Pin DMs" before the mute item.
