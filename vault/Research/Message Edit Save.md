# Message Edit Save

How Discord saves an edit, and where Vinny lets plugins change its text (Vencord's `addMessagePreEditListener`: ClearURLs, Unindent, FakeNitro). Build: **stable 2.0.101652**. Code: `crates/loader/src/edit_hook.rs`. See also [[Message Send]], [[Edit Last Message]], [[Port 2.0.101652]].

Tags: [V] read in the code, [L] seen live, [G] a guess. **Nothing here is [L] yet**: the checks to do live are at the end. Offsets are from the image base (add 0x100000000 and the slide).

## In short

- Hook point: **`+0xb1c1f30`**, "what becomes of this edit?" (ops/composer.rs:546/561). It gets the edit box's text, and its answer decides everything after it: nothing to save, ask to delete, too long, too quick, or the final text. [V]
- It has one caller, the chat pane's save (`+0x5236a48`). [V]
- Vinny calls the original with the plugins' text in place of the box's. The text is only borrowed, so nothing is allocated for Discord or freed for it. [V]
- The comparison with the original message comes **after** the hook, inside the original. An edit a plugin turns back into the original sends nothing, as in Vencord. [V]
- Cancel (`Verdict::Drop`): answer "too quick". Discord saves nothing and leaves the box open. Its notice (`+0x5204f98`) is left out that one time, with a second small hook. [V]
- `s/old/new` does not pass here. [V]

## The path from Enter to the request

| Step | Address | What it does | Source |
|---|---|---|---|
| 1 | `+0x50bf090` | gpui update closure, the only user of the edit table's save slot | |
| 2 | `+0x52ac81c` | slot 0x20 of the edit table (data `+0x18a024d8`), jumps to step 3 | |
| 3 | `+0x5236a48` | save the edit `(pane, window, cx)` | pane_edit.rs:320/328/346 |
| 4 | `+0xb1c1f30` | **prepare: the hook point** | ops/composer.rs:546/561, outbox.rs:474, premium.rs:323 |
| 5 | `+0x53c6100` | start the request with the final String | actions/edit.rs:134/135/166 |
| 6 | `+0x5485dc0` | the edit request's future | ops/messages.rs:715/740/748, http/endpoints.rs:731-737 |

All [V]. Step 1 runs inside a gpui App context, so it should be the main thread [G: check 1].

### Step 3, the save: `+0x5236a48`

- It first calls `+0x51e6678`, which asks `+0x51de6a0` (editor.rs:450) and returns a bool. True means something else took Enter, and the save returns without saving.
- It copies the box's text (RichTextState, pointer at `+0x38`, length at `+0x40`) into **its own String** at `sp+0x40`.
- `+0x5236ca0: bl +0xb1c1f30` with x8 = result, x0 = &client Arc, x1 = channel id, x2 = message id, x3 = text, x4 = length.
- No RefCell borrow and no cache lock is held at the call, so waiting there (250 ms at most) can't deadlock.
- It frees its own String itself after the call, whatever the answer was.

### Step 4, prepare: `+0xb1c1f30`

In order:

1. A setting is read (`+0xb1d8b38`, settings/edits.rs:1081; which one is [G], probably the rich or plain text box). With it off, `+0xcb5e118` drops trailing empty quote lines (`> `, `>>> `).
2. `+0x85a0954` trims.
3. With the same setting on, `+0xbad04a0` expands built-in text commands (shrug, tableflip, spoiler and so on); `+0xb021170` sends one analytics event for such a command.
4. `+0xacc287c`, under the cache read lock: `+0xbacbda4` resolves mentions into a new String, then **`+0xb8520c8` compares with the message as it is**.
5. `+0xaca6000` to `+0xcb57380` turns emoji names into Discord's form, into a new String.
6. `+0xbad0fd8` checks the length limit (in characters).
7. `+0xace7c48` checks the queue and rate limit.

Nothing keeps x3/x4 after it returns: every output is a String of its own.

### Its answer (32 bytes through x8)

| First word | Meaning | What the save does |
|---|---|---|
| `0x8000000000000000` | unchanged | closes the box, sends nothing |
| `0x8000000000000001` | no text left | closes the box, **asks to delete the message** |
| `0x8000000000000002` | over the limit (count `+8`, limit `+0x10`, bool `+0x18`) | "too long" notice `+0x5225078`, **box stays open** |
| `0x8000000000000003` | too quick, or queue full | "slow down" notice, **box stays open** |
| `-1` | no channel (set by the caller, not by prepare) | closes the box |
| anything else | a String (capacity, pointer, length) and a flag byte at `+0x18` | closes the box; flag 0 saves, flag 1 asks to confirm first (a crossposted message [G], as web does) and then saves the same text |

Of the two answers that leave the box open, only …03 uses nothing past the first word; …02 also needs the count and the limit.

"No text left" is only answered when the message has nothing else either: `+0xb0`, `+0x140` and `+0xf8` all 0 (attachments and the like [G on the names]), or when the message isn't found.

### Steps 5 and 6: after the answer

The final String is both the request's `content` and the source of the pending action that `+0xb0f7400` stores (`libdiscord.pending_message_actions`, gated by a state byte). So whatever is kept locally is the text after the plugins, never the text before. [V] Whether the row shows the new text before the server answers is not settled [G: check 8].

The request's future checks the limit (`+0xafa9cfc`) and the queue (`+0xb16385c`) again.

## s/old/new

Doesn't pass the hook. [V] The composer's send (`+0xafa7794`, ops/submit.rs:33) recognises it (`+0xbacf95c`, `+0xbacbf3c` search_replace.rs), and its future `+0x5498cbc` calls the request `+0x5485dc0` directly at `+0x5498db8`.

Discord web does the same, so leaving it out is Vencord's behaviour. [V] Web's `searchReplace` command calls `editMessage(channel, message, {content})` directly (public chunk `98e5dd067178eb07.js`), while Vencord's edit patch sits only in the edit box's component (`src/plugins/_api/messageEvents.ts`, anchored on `EDIT_TEXTAREA_HELP`). Covering `s/old/new` as well would go beyond Vencord.

Web's edit box, for comparison (same chunk): length check, text commands, parse (mentions and emoji), **Vencord's listeners**, compare with the original, save. [V]

## How Vinny behaves

| Case | Result |
|---|---|
| No edit plugin runs | one atomic load and a blank/UTF-8 check, then Discord's function with Discord's own text (D25) |
| Plugins change the text | Discord's function gets the new text |
| Turned back into the original | tag …00: nothing is sent |
| Over the limit afterwards | Discord's "too long" notice; the box stays open with the text as written |
| A plugin leaves it blank | the text as written is saved |
| A plugin leaves something Discord reduces to nothing (`> `) | tag …01 comes back, so Discord's function runs again with the text as written |
| The owner empties the box | plugins aren't asked; Discord asks to delete, as always |
| A plugin cancels | nothing saved, box open, no notice |
| No answer in 250 ms | saved as written |
| Any guard doesn't match | neither hook is installed |

Differences from Vencord:

- Plugins see the text before trimming, text commands, mentions and emoji; in Vencord, after all of them. This matters for FakeNitro, see below.
- The limit is checked after the plugins.
- The channel id is known, the message id is in x2 (`Place` has no field for it), and the guild id is not in the arguments.

Vencord's edit listeners: ClearURLs and Unindent never cancel. FakeNitro cancels only when it replaced an emoji, the channel doesn't allow embeds, and the person says no to its notice (`src/plugins/fakeNitro/index.tsx`, the `preEdit` listener).

### FakeNitro needs a decision

Vencord's listener looks for `<:name:id>`. Discord turns `:name:` into that **after** the hook point, and after the comparison (`+0xcb57380`). [V] **Measured [L] (pid 69294): the box holds `<:name:id>`, for an emoji just picked and for one already in the message.** An emoji typed as `:name:` by hand is still to be checked. One hint for `<:name:id>`: the comparison uses the message's raw content and runs before the conversion, so a box that showed `:name:` for emoji already in the message would count as changed every time. That says nothing about an emoji typed during the edit, so check both.

- If it is `<:name:id>`: FakeNitro works as in Vencord.
- If it is `:name:`: FakeNitro's edit listener has to find the shortcode itself and look the emoji up. A hook after the conversion would see `<:name:id>`, but the comparison is over by then, so "turned back into the original sends nothing" would be lost.

ClearURLs and Unindent don't depend on this.

### Panics

The shipped loader is built with `panic = "abort"` (workspace `Cargo.toml`, `[profile.release]`; `xtask` builds with `--release`). The built dylib doesn't import `_Unwind_RaiseException`, which confirms it. [V] Tests always unwind. So `catch_unwind` works in the tests and **does nothing in Discord**: a panic anywhere in Vinny, on the vinny thread too, ends Discord. `edit_hook.rs` itself therefore has nothing that can panic on any input: no indexing, no unwrap.

It calls two things outside it on Discord's thread: `native::outgoing`/`send` (read: can't panic) and `crate::log`, which can in two rare cases. `log` shortens a full log with `&old[old.len() / 2..]` (lib.rs:66), which panics if that byte is inside a non-ASCII character; the log was pure ASCII when checked. And `eprintln!` panics if stderr can't be written. Both concern every hook, not this one only.

## Rejected hook points

- `+0x53c6100`, or changing the answer afterwards: the comparison is done, so an edit turned back into the original would still be sent.
- `+0xacc287c`, `+0xbacbda4`, `+0xb8520c8`: run under the cache lock; waiting for plugins there could hold up every other thread.
- `+0x5485dc0`: after the comparison, after the box closed, and shared with `s/old/new`.
- `+0x5236a48` itself: the text would have to be read and replaced inside the gpui entity.
- `+0x502e0a8` to silence the notice: 46 callers.
- Answering "over the limit" for a cancel: shows a wrong notice.

## Addresses and how to find them again

| Start | End | Hash | What | Finding it again |
|---|---|---|---|---|
| `0xb1c1f30` | `0xb1c2324` | `0x15b85fb0abd449fe` | prepare, **patched** | the function with source lines ops/composer.rs:546 and 561; one caller, in pane_edit.rs |
| `0x5236a48` | `0x52372b8` | `0x05a24a92c6cdb106` | save, guard | source lines pane_edit.rs:320/328/346 |
| `0x5204f98` | `0x5205014` | `0x87fb9b32fd02bea2` | "slow down" notice, **patched** | reads MESSAGE_RATE_LIMITED_HEADER through `+0xb165ea8` |
| `0x502e0a8` | `0x502e0dc` | `0xa3d0ec77175f34b2` | composer table lookup, guard | called by the save when the tag is …03 |
| `0x52edc20` | `0x52edccc` | `0xadd5c9b6f1bf04bb` | copies that table, guard | called by the lookup |
| `0x52ac6bc` | `0x52ac6c0` | `0x9afd4ae30456240c` | jump to the notice, guard | one `b`; pointer at data `+0x18a02320` (second in the table), also checked |
| `0xb8520c8` | `0xb852220` | `0xa776aaa9b68fc596` | the comparison | crates/client, called from `+0xacc287c` |
| `0xacc287c` | `0xacc2a80` | `0x6b468600bd204a35` | comparison under the lock | called from prepare |
| `0xcb5e118` | `0xcb5e378` | `0x8d3ee93af970f006` | drops empty quote lines | markup/editor.rs:2741 |
| `0xbad0fd8` | `0xbad1038` | `0x874c2f54dff8d70d` | length limit | called from `+0xb21042c` |
| `0x5225078` | `0x5225200` | `0x6274827ae625b05a` | "too long" notice | called by the save when the tag is …02 |
| `0x53c6100` | `0x53c6418` | `0x357a8f8004289dba` | start the request | actions/edit.rs:134/135/166 |
| `0x5485dc0` | `0x5487b24` | `0x26edd21a72a96028` | the request's future | ops/messages.rs:715/740/748 |
| `0x5498cbc` | `0x549a244` | `0x7632f8171bffdd86` | submit future (`s/old/new`) | pane_submit.rs:488, submit.rs:53 |

Hashes: `vinny-locate <binary> --hash <offset>`. The first 16 bytes of both patched functions are `sub sp` plus three instructions that can be moved, and nothing in them jumps back into those bytes. [V]

## Live checks before switching it on

S = the slide. Read pointers, ids, tags and lengths only, never the text. Use #test-channel.

1. `br s -a 0x10b1c1f30+S`, edit a message, Enter. Expect one hit on thread #1; x1 = the channel's id; x2 = the message's id; x4 = the text's length in bytes; `bt` shows `+0x5236ca4`, then frames near `+0x50bf090`.
2. At that stop note x8, then `finish` and `x/4gx` on it. Changed text: word 0 is a small capacity, word 2 the length. Same text again: word 0 = `0x8000000000000000`.
3. Empty the box, Enter: word 0 = `0x8000000000000001` and Discord asks to delete. Cancel it.
4. Edit a message that already has one custom emoji, then, separately, add one while editing (once typed, once from the picker): x4 tells `:name:` (name + 2) from `<:name:id>` (about 20 more). FakeNitro depends on this.
5. `s/a/b` in the composer: check 1's breakpoint must not be hit.
6. Over the limit: word 0 = `0x8000000000000002`, the box stays open.
7. With the hook and a test plugin that cancels. **Use breakpoints that don't stop** (`br s -a … -G true`, read the counts with `br list`) and remove check 1's breakpoint: the "leave the notice out" mark lasts 1 second, so a stop runs it out and the notice shows although the hook works. `+0x5204f98`: one hit; no notice; the box stays open with its text; `+0x5485dc0`: no hit. Then, if it is easy to do, send too quickly on purpose: the real notice must still show.
8. Watch the row on a slow connection: does the new text show before the server answers?
9. With a test plugin that changes the text: the row, and the same message on another client, both show the plugin's text. With the plugin off: the text as written.
10. With a test plugin that turns the edit back into the original text: the box closes, `+0x5485dc0` is not hit, and the message isn't marked as edited.

## Tests

In a copy of the repo (`native.rs`, `core.rs`, `settings_menu.rs` and the hook crate identical to the repo's): the whole workspace passes, no warnings, and a release build works. In `edit_hook.rs`: 7 tests, among them the 32-byte answer through a real hook, a plugin that leaves nothing, a cancel and its notice. One is `#[ignore]`d: it checks every guard, both hook points and a one-bit change against the frozen 2.0.101652. It passes with `cargo test --release -p vinny-loader edit_hook -- --include-ignored`.

## Still open

- Everything marked [G] above.
- FakeNitro's emoji form (check 4).
- The guild id: it would have to come from Vinny's own map of channels.
- If Discord's composer table were missing when a plugin cancels, the mark could leave out one real "slow down" notice within 1 second. Not seen; the lookup is guarded.
