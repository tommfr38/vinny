# Edit Last Message (Up in an empty message bar), stable 687742

> [!warning] Offsets here are from stable **687742**, which is gone. For 2.0.101652 see [[Research/Port Rows]]. How it works and how to find it again still hold.

Research of 2026-12-16: static reading by an agent, plus lldb runs by the integrator (marked [L]). Goal: make Phoenix's "edit your last message" pick skip messages MessageLogger kept after a delete and land on your next older editable message, as Vencord's patch does. Offsets are from __TEXT vmaddr 0x100000000. Hash guards are `(start, end, FNV)` as `settings_menu::section_hash` / `vinny-locate --hash` compute them. Confidence: **[V]** read in the code, **[L]** seen live with lldb, **[G]** guess.

**Module:** `crates/loader/src/edit_last.rs`, drafted by the agent. The integrator wired it into `lib.rs` and now owns it. **Seen working on screen [L]** (2026-12-16, plain launch, pid 18617): in #test-channel, with "up a" followed by "up c" (a kept delete, drawn red), Up in the empty bar opened **"up a"** for editing, and the log said "edit_last: passed over a kept delete".

## What Vencord does
`src/plugins/messageLogger/index.tsx`, in the `"MessageStore"` patch group [V, fetched from GitHub main 2026-12-16]:
```
// fix up key (edit last message) attempting to edit a deleted message
match: /(?<=getLastEditableMessage\(\i\)\{.{0,200}\.find\((\i)=>)/,
replace: "!$1.deleted &&"
```
Discord web's own walk (newest first, `.find(m => <Discord's conditions>)`) gets one more condition in front: the message isn't deleted. A deleted message is skipped and the walk goes on to the next older one. Nothing is cancelled.

## Answer in short
- Phoenix walks **every loaded message of the channel, newest first** (finder `+0x82eec54`), and asks one separate function, **`+0x82e4310(message data, your id)`**, "may you edit this one?" for each. A no moves on to the next older message. [V][L]
- That function is the exact counterpart of Vencord's `.find` callback. It also serves the `s/old/new/` edit. Vinny replaces it: Discord's answer, except a yes for a kept delete becomes a no. **Message id = `x0 + 0x1e8`** [V][L].
- The only other thing the finder can pick, `+0x8309394`, is **slash-command recall**: it refills the message bar and edits nothing. It isn't hooked (see its section).

## The path in Phoenix (all [V] unless marked)
1. **Action.** `chat::EditLastMessage` is a gpui action. Its name string is at `0x10cb6f649` (21 bytes, between `chat::AutocompleteEnterAccountAge` and `chat::AutocompleteClose`). `name()` `+0x3a8e7d0`, `build` `+0x3a8e7dc`, `partial_eq` `+0x3a8e77c`; the registration record writer `+0x3a4b000` stores name, TypeId and build ([L] too). **TypeId** = `0xef508c3406e6853c, 0xd1b93a07b9cdba20` (16 bytes at `0x10cb70100`). Only two places in the code build that TypeId: `partial_eq` and the listener below. Up reaches the handler as this keymap action through the `on_action` listener [L] (live backtrace below). Vinny doesn't need the binding itself, because both edit-starting paths go through the same finder. [G] that there is no second Up handler: no other code builds the TypeId, and the finder's only other user is an event callback (step 5).
2. **Listener** `+0x3b677a4` (gpui `on_action` closure, 104 B; vtable `0x1139c03a0`): `(x0 closure, x1/x2 &dyn Action, w3 phase, x4 window, x5 cx)`. It checks the action's TypeId (panics if it isn't EditLastMessage) and returns at once in the Capture phase (`tbnz w23,#0`). Otherwise it calls `+0x3939488`, `WeakEntity<ChatPaneView>::update` (the leased type's name is `discord_desktop_chat::chat::pane::ChatPaneView`, 46 B).
3. **ChatPaneView handler** `+0x3b8c754` (84 B). It is reached through the update closure `+0x399ba38` (dyn Fn vtable `0x1139c1368`) and gets `(x0 self, x1 &mut ChatPaneView, x2 &mut Window, x3 &mut Context)` (roles read from use). If `+0x6519f3c(window, app)` is false it calls **`+0x3c7cd30` (pane_edit.rs:422, "edit last message")**; otherwise `+0x3bc767c` (actions/focus.rs:152) [G: a focus or keyboard-navigation mode; `+0x6519f3c` reads the window state, window_state.rs:100 in `+0x61efe14`]. If the chosen function returns false, it sets `App+0x5e8 = 1` (gpui `cx.propagate()`).
   - **The focus branch starts no edit** [V, bounded]: `+0x3bc767c` → `+0x3be07f0`, or the tail call `+0x3bc7894` → `+0x3bc7218` (focus.rs:195). A search of direct calls (`bl`/`b`) 5 levels deep, over the 107 discord-desktop-chat functions it reaches (`uparrow/bfs.py`), never reaches start-edit (`+0x3bc5ff4`, `+0x3c7d3a8`, or their other callers `+0x399c734`, `+0x3a4e6c4`, `+0x3cde894`, `+0x3ce0b00`), the finder or `+0x7435ea0`. Calls through closures and vtables aren't followed. To see live whether Up ever takes this branch: `br s -a 0x103bc767c+S`.
4. **Edit last message** `+0x3c7cd30(view, window, cx) -> bool`. It returns false if `view[0] == 0`. `view[8]` is the channel id. It clones the client's Arc and collects a `Vec<u64>` of "items" for this channel: `view+0x1160` holds 24-byte entries `(channel, item, _)`, filtered by channel (`+0x3c7dd78` → `+0x3a4fb60`). Then it calls **`+0x7435ea0` (crates/ops-chat/src/chat_host.rs:833)** `(&client, channel, items.ptr, items.len) -> (tag x0, message id x1)`. The jump table at `0x10cb72870` switches on the tag:
   - **0**: edit message x1 (`+0x3bc5f54` finds its row by id, `+0x3bc5ff4` starts the edit);
   - **1**: command recall, `+0x3c7d9bc` (see "The command recall pick");
   - **2**: acts only if `view+0x2348` is set, else returns false;
   - **3**: returns false (nothing to edit, so the Up key propagates).
5. **Second user of the same finder:** `+0x3c7da94` (pane_edit.rs:490/503), called from an event callback `+0x3b7eea4` and from `+0x39d4154`. It re-picks the last editable message after something happens while you are editing (`view+0x1528 != -1`) [G on the trigger]. It goes through the same `+0x7435ea0` → finder → predicate, so the hook covers it too.
6. `+0x7435ea0` → `+0x742bb7c` takes Discord's cache **read** guard (`+0x7933b90(client, Location)`) and calls **the finder `+0x82eec54(store = cache+0x10, channel, items.ptr, items.len)`** while holding it. For Up this runs **on the main thread** [L], inside Discord's cache read lock. The `s///` path's thread wasn't read, so the hook makes no thread assumptions.

### Seen live by the integrator (lldb, 2026-12-16, stable 687742, main thread) [L]
Up in an empty #test-channel composer with the hook not installed. The newest message was the kept delete "up b"; before it was "up a", also yours. Discord opened "up b" for editing (the bug).
- `+0x3c7cd30` ran on the gpui dispatch path. Return addresses: `+0x3b8c790` (in `+0x3b8c754`) ← `+0x399ba70` (in `+0x399ba38`) ← `+0x6c4d66c` ← `+0x6af5b98` ← `+0x39394dc` (in `+0x3939488`) ← `+0x3b67800` (in `+0x3b677a4`) ← `+0x6a986b0` ← … This is the chain of steps 2-4.
- `bl +0x7435ea0` at `+0x3c7cd80` returned x0 = the tag and x1 = the message id. x1 is kept in x23 and compared later (`cmp x8, x23` at `+0x3c7ce60`). The edit then starts through `+0x3bc5ff4` (called at `+0x3c7ce40`) → `+0x3c7d3a8` (1380 B), with x1 = the picked id.
- **Finder `+0x82eec54`:** one hit. x0 = the store, x1 = #test-channel's channel id, x2 = 8 and x3 = 0 (no items: an empty Vec's dangling pointer). Backtrace `+0x742bb9c` ← `+0x7435ec8` ← `+0x3c7cd84` ← `+0x3b8c790`. It returned **x0 = 0, x1 = the kept delete's id**.
- **Predicate `+0x82e4310`:** one hit, the first own editable message found at once. **`[x0+0x1e8]` = the kept delete's id**, x1 = your account id, LR = `+0x82eed98`. It returned w0 = 1. That yes is the bug.
- **Command recall pick `+0x8309394`:** 29 hits **before** the predicate, from `+0x82ffe08` ← `+0x82ffc2c` ← `+0x82eed28`. x1 stepped down by 0x10 through the VecDeque entries, and every hit returned 0. So the recall pick scans every loaded entry first, then the edit walk starts from the newest.

**With the hook on** (`edit_last.rs` wired in `lib.rs`, plain launch, pid 18617): in #test-channel, "up a" followed by "up c" (a kept delete, red). Up in the empty bar opened **"up a"** for editing, and the log said "edit_last: passed over a kept delete". This is Vencord's behaviour. [L, on screen, integrator]

## The finder `+0x82eec54` (444 B) [V], [L] for the parts seen above
Hash `(0x82eec54, 0x82eee10, 0x6589200b04b24136)`.
```
fn finder(store, channel, items: &[u64]) -> (tag, id):
  if store[+0x3740] == 2 { return (3, _) }                // no current user
  me = store[+0x3768]                                       // your user id
  chan = channels(store + 0xaae8).get(&channel)            // +0x7c0ec90
  if chan is None { return (if items.len()==0 {3} else {2}, _) }
  let list = &chan[+0x178]                                  // VecDeque<(Arc<Message>, u8 state)>, 16-byte entries
  for item in items { if !list.iter().any(|e| matches(e, item, me)) { return (2, _) } }   // +0x82ffb88 / +0x82efae0: e.id == item, or (state 0, own, nonce == item)
  x22 = list.iter().rev().find(|e| recall_pick(e))          // +0x82ffc00 → +0x82ffdd4 → +0x8309394 (runs first, [L])
  for e in list.iter().rev() {                              // NEWEST FIRST, the whole loaded list
     if !can_edit(&e.msg.data, me) { continue }             // bl +0x82e4310 at +0x82eed94; tbz w0,#0 → next (+0x82eeda0)
     match e.state {
        2 => continue,
        1 => if e.msg.flags & 0x80 (LOADING) { continue } else { stop: (2, _) or (1, x22.id) by id order }
        _ => return if x22 is newer { (1, x22.id) } else { (0, e.msg.id) }
     }
  }
  return if x22 { (1, x22.id) } else { (3, _) }
```
- **It walks back through every loaded message** of the channel (`VecDeque::iter().rev()`: the back slice from its end, then the front slice from its end), not only the newest one. That is Discord web's `.find` shape, so Vencord's behaviour takes just one more condition. (Q3)
- **The per-message test is a separate function**, not inlined: `+0x82e4310`, called once per entry before the state byte is read. A false there sends the walk on to the next older entry. (Q1, Q2)
- Entry: `+0` is the `Arc<Message>` pointer (ArcInner: +0 strong, +8 weak, **+0x10 data**), `+8` the state byte (0 sent, 1 [G: sending], 2 [G: failed]). **Message id = Arc+0x1f8 = data+0x1e8.** It is returned as the id to edit, compared as a snowflake for "newer", and looked up by id in `store+0x8c30`. [V][L]
- Tags: 0 found (id), 1 command recall, 2 blocked, 3 nothing.

## The per-message predicate `+0x82e4310` ("may you edit this message") [V]
Hash `(0x82e4310, 0x82e43b0, 0x87cecc1c2bfaeab9)`. A leaf function, 160 B, with no stack frame.
- **Arguments:** `x0` = the message's **data** (`Arc + 0x10`), `x1` = your user id. **Message id at `x0 + 0x1e8`** [L].
- **Returns** `x0`: 0 means no. The yes path returns `(u32 at data+0x40) ^ 1`. Callers test `tbz w0,#0` (finder) and `cmp w0,#0` (`s///` closure), so a replacement returns 0 for no and passes the original's `x0` on untouched otherwise.
- Discord's own conditions, in order:
  - the author (`*(data+0x1d0)` → user, id at `+0x38`) is you;
  - the type (`u8` at `data+0x2ab`) is 0 or one of 19, 20, 23, 26, 41, 45, 47, 68 (bitmask `0x2_0000_1440_0093` on `type-19`; 68 is refused again later);
  - if `data+0xf8 != 0`, the content length `data+0x1e0` must be non-zero;
  - flag bit `1<<13` (`data+0x211` bit 5, [G] IS_VOICE_MESSAGE) refuses;
  - `data+0x220 != 0` refuses [G: poll or call];
  - `data+0x218` (an optional pointer; its `+0x60` bit 0 and `+0x61`) refuses type 68 and one more case;
  - last, `data+0x40` decides [G: "is local/pending"].
- **Callers:** only two, both `bl`, with no data references.
  - The finder, at `+0x82eed94`.
  - **`+0x82efc54`**, the closure of `+0x82ffe1c`/`+0x82ffc34`, used by `+0x82ec4d4`. The **`s/old/new/` edit** (`crates/expressions/src/search_replace.rs`, `+0x82ec078`) uses it to find your last message.

  So this one function is Phoenix's `getLastEditableMessage` condition for both Up and `s///`. [G] Discord web's sed edit also uses `getLastEditableMessage`, so Vencord's patch covers both there too.
- **Hookable:** the first 16 bytes are `ldr x8,[x0,#0x1d0]; ldr x8,[x8,#0x38]; cmp x8,x1; b.ne +0x82e439c`. The `b.ne` targets outside the patch, so `vinny_hook::reloc::relocate` moves it (it supports conditional branches). Checked with `points::hookable` on the real binary; trampoline `[f940e808, f9401d08, eb01011f, 54000041, 14000006, ldr x16 → 0x1082e439c; br, ldr x16 → 0x1082e4320; br]`. The old test comment "b.cond refused" in `inline.rs` is only about branches into the patched bytes.
- **Safe to replace with a Rust function** [V], checked by script (`uparrow/regcheck.py`):
  - no branch inside the function targets its own first 16 bytes;
  - the call sites (`+0x82eed94` in the finder, `+0x82efc84` in the `s///` closure) keep no live value in caller-saved registers across the `bl`. The finder only uses x0-x3 (moved into callee-saved registers at entry) and x8-x10 (written again after the call); the closure uses x19 after it. A Rust replacement may clobber x1-x17 and v0-v7.

## The command recall pick `+0x8309394` (x22 above) [V]: not hooked
Hash `(0x8309394, 0x830942c, 0x88de109ab06d6014)`. Its only caller is `+0x82ffdd4` (`rfind_map` over one slice; hash `(0x82ffdd4, 0x82ffe1c, 0x25ceb4eead454cb7)`), only used by `+0x82ffc00`, which only the finder uses.
- `(x0 = &&(&me, store), x1 = &entry) -> x0 = entry or 0`. It returns the entry when two things hold:
  - the message's `data+0x240` (or `data+0x238`) is an `Option<Box<_>>` whose byte `+0x1ac` (or `+0xc8`) is 2 and whose `+0x28` is you [G: interaction / interaction_metadata, type 2 = application command, user = you];
  - `store+0x8c30[message id]` (lookup `+0x97f5104`) has byte `+0x1c8 == 1` [G: recall state].

  So it is the app's reply to a command you ran. It is never your own message, since the predicate needs author == you.
- **Tag 1** (the newest such reply is newer than your first editable message, or there is none) → `+0x3c7d9bc(view, channel, id, window, cx)` → `+0x46e3d9c` → `+0x46d6718` = **`crates/ops-interactions/src/command_recall.rs:93`** (lookup by channel + message id) → `+0x3bdd8dc`. It then updates the composer's `RichTextState` (closure `+0x3b8bcbc` → `rich_text/state.rs:3041`). It never calls `+0x3bc5ff4` (start edit). **Up refills the bar with that command and edits nothing.**
- **Why it isn't hooked:** Vencord patches only `getLastEditableMessage`'s find, and this pick never chooses a message to edit (integrator's rule, 2026-12-16). The one effect of a kept delete here needs Ignore Bots off: a kept-deleted bot reply to your command, newer than your last message, makes Up recall the command, where plain Discord (which dropped the reply) would edit your message.
- **To cover it later:** replace `+0x8309394` (first 16 bytes `stp; stp; add x29; mov x19,x1` are hookable; no branch targets its first 16 bytes; the caller `+0x82ffdd4` only keeps x19-x21 across the call) with `e = original(env, entry); if e != 0 && kept_delete(*(*e + 0x1f8)) { 0 } else { e }`. A 0 makes `rfind_map` go on to the next older entry.

## Other details
- `store[+0x3768]` is compared with `author+0x38` as "you"; `store[+0x3740] == 2` means no user.
- The channel map is at `store+0xaae8` (lookup `+0x7c0ec90` → `+0x82d66a4`). ChannelState's message list is at `+0x178` (VecDeque `{cap, ptr, head, len}`; `+0x94e5d20` builds the iterator).
- Items (`view+0x1160`) are matched by message id or by your own nonce (`+0x82efae0`). [G] They are this pane's in-flight sends: if one isn't in the list yet, the finder returns 2. A kept delete only matters here if its id is one of these items, which isn't expected (a message you deleted isn't in flight). Not hooked; empty in the live run [L].

## Hook recipe (as `edit_last.rs` does it)
1. **Check the hashes** of the predicate (patched), the finder (relied on: "a no moves on to the next older message") and the `s///` closure (relied on: it passes the same data pointer). On any mismatch, return an error: Vinny logs it and the hook stays off (D20). Then run `points::hookable` on the predicate.
2. **Hook:** `inline::install(text_base + slide + 0x82e4310, can_edit)`, the same way `own_delete.rs` does, and keep `hook.original`. Like every hook in `install_hooks`, this runs before Discord's main, so no thread is inside the function while it is patched.
3. **`can_edit(message, me) -> u64`:**
   - First, `r = original(message, me)`.
   - If `r == 0`, return 0. Most messages walked aren't yours, so they never cost a lookup.
   - Otherwise, if `kept_delete(*(message + 0x1e8))`, return 0. Discord's finder then moves on to the next older message, and `s///` does the same.
   - Otherwise return `r` untouched.
   - Only the `kept_delete` call sits inside `catch_unwind`; the call into the trampoline does not. The first pass-over is logged once, with no ids.
4. Nothing is written into Discord's memory. The only change is that Discord's own yes becomes a no for a kept delete.

**Wiring (integrator)**, in `lib.rs` next to `own_delete`:
```rust
mod edit_last;
// in install_hooks:
match edit_last::install(&m, slide) {
    Ok(()) => log("hooked Discord's \"may you edit this message\": Up and s/// pass over kept deletes"),
    Err(e) => log(&format!("Up arrow may open a kept delete for editing: {e}")),
}
```
The integrator has wired it this way (2026-12-16). Before that, it was checked in a plain copy of the workspace (`scratchpad/uparrow/ws`, own `CARGO_TARGET_DIR`; no worktree), wired exactly like this, with the integrator's real `kept_delete`: `cargo check -p vinny-loader --release` gave 0 warnings and `cargo test -p vinny-loader --release` 72 passed (including the 2 new tests). Clippy isn't installed for the toolchain, so it wasn't run.

**What `kept_delete` must be** (it exists: `message_row::kept_delete(id) = look(id).is_some_and(|l| l.deleted)`):
- With the original-first order, it runs only for messages Discord already said you may edit (your own), usually once or twice per Up. It still runs with Discord's cache read lock held, so it must never block on another thread, call into Discord or log per call. A short `Mutex` held only around map reads is fine.
- The integrator changed `kept_delete` to read only real looks (2026-12-16), so the `VINNY_ROW_FAKE_EDITS` research fakes, which made every third id "deleted", no longer count for Up. It is true for a kept delete whether its red highlight is toggled off or not.
- D25: with MessageLogger off, nothing new is kept. `load_deleted()` fills the map at install whether the plugin is on or not, so ids from `deleted-messages.json` (earlier runs) still answer true. **Whether that is right with MessageLogger off is the integrator's call.** If it isn't, gate `kept_delete` on the plugin running.

**What can go wrong:**
- A different build: a hash fails, the hook stays off, and Up behaves as plain Discord (it picks kept deletes again). Logged once at install.
- A slow `kept_delete` stalls the UI on Up, and the gateway's cache writer waits behind the read lock.
- A panic in `kept_delete` is caught and Discord's answer is used.

**Confirm live** (lldb, plain launch, test channels only; print registers, never text). S = slide from `image list -o -f Discord`.
1. Done [L] with the hook off: finder and predicate arguments and results, `data+0x1e8` = the id, main thread.
2. With the hook **on**, make a kept own delete the newest own message (#test-channel: "up b" kept, "up a" before it). The on-screen result is done [L]: "up a" opened. The lldb checks below are optional.
   - `br s -a 0x1082eec54+S`, press Up, `finish`: expect x0 = 0 and x1 = "up a"'s id. On screen the edit box opens on "up a".
   - `br s -a 0x1082e4310+S` hits twice: the first ("up b") returns 0, the second ("up a") returns 1.
3. Only kept deletes of yours loaded (or none of yours): the finder returns x0 = 3, nothing opens, and the Up key acts as Discord's normal Up.
4. `s/a/b` in the bar with "up b" kept: "up a" is edited (`br s -a 0x1082ec4d4+S`, `finish` → x0 = "up a"'s data pointer, `[x0+0x1e8]` = its id).
5. Every other plugin off, MessageLogger on (D25). Then MessageLogger off with nothing kept: Up edits your newest message as plain Discord does.

## Hash guards
| what | range and FNV | used |
|---|---|---|
| predicate (patched) | `(0x82e4310, 0x82e43b0, 0x87cecc1c2bfaeab9)` | edit_last |
| finder | `(0x82eec54, 0x82eee10, 0x6589200b04b24136)` | edit_last (checked, not patched) |
| `s///` closure | `(0x82efc54, 0x82efc98, 0xe01a181c9b7b76cc)` | edit_last (checked, not patched) |
| command recall pick | `(0x8309394, 0x830942c, 0x88de109ab06d6014)` | reference (not hooked) |
| command recall pick's rfind_map | `(0x82ffdd4, 0x82ffe1c, 0x25ceb4eead454cb7)` | reference |
| command recall pick's caller | `(0x82ffc00, 0x82ffc34, 0x015a4c2c195aefb4)` | reference |
| action listener | `(0x3b677a4, 0x3b6780c, 0xbf0770ae9b48f0a5)` | reference |
| ChatPaneView handler | `(0x3b8c754, 0x3b8c7a8, 0x61afe7c70edbd6ad)` | reference |
| pane_edit.rs:422 | `(0x3c7cd30, 0x3c7cedc, 0xca838d192f223015)` | reference |
| pane_edit.rs:490/503 | `(0x3c7da94, 0x3c7dc78, 0x4d40ab1ad1c5c051)` | reference |
| chat_host.rs:833 | `(0x7435ea0, 0x7435ed4, 0x9167b08ea4dd0c88)` | reference |
| cache read + finder call | `(0x742bb7c, 0x742bbbc, 0x77e4710d3cc7f0e1)` | reference |
| `s///` last-own pick | `(0x82ec4d4, 0x82ec520, 0x48d2d0abfc59fdc7)`, `(0x82ffc34, 0x82ffc68, 0x0ee87fe92b753175)` | reference |
| EditLastMessage `partial_eq` / registration | `(0x3a8e77c, 0x3a8e7c4, 0xd008287d9b084fad)`, `(0x3a4b000, 0x3a4b02c, 0x5a4797dbe581a142)` | reference |

## Alternatives considered
- **Around hook on the finder, rewriting its result:** the result can only be changed by writing into the `around` stub's saved registers (an internal detail). Turning "kept delete" into "the next older one" would also mean walking the list again in Vinny, copying Discord's state rules. Rejected.
- **Probe in the finder's loop** (e.g. at `+0x82eed84`): a probe can't redirect control, and `x1` is set again (`mov x1, x19`) right before the call. Rejected.
- **Cancelling the edit when the pick is a kept delete:** not what Vencord does, and the owner refused it.
- **Re-implementing the predicate in Rust:** a needless copy of Discord's rules, since the trampoline runs Discord's own. Rejected.
- **Asking `kept_delete` before Discord's answer:** it works, but it costs a lookup for every message walked (others' too). Asking after Discord's yes only vetoes yeses. Chosen: after.
