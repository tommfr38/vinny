# Show Hidden Channels - Data

> Written before the live tests of 2026-12-24. The finished plugin was seen on screen: what was, what wasn't and what differs is in [[Show Hidden Channels]].

Part of [[Show Hidden Channels]]; rows are in [[Show Hidden Channels - List]], the page in [[Show Hidden Channels - Page]]. Discord stable 2.0.101989, arm64, offsets from vmaddr `0x100000000`. [V] read in the code, [G] guess. **Nothing here has been seen live**: static reading only.

`cache` = the cache data (lock + 0x10), as `emoji_facts::Locked` gives it. "server end" = the address just after a server's entry in the table at cache `+0xbde8` (entry `0x3c8`, id at end `-0x3c8`).

## In short
- Discord's client drops no voice state for a hidden channel, neither on receipt nor in the channel list. Only three places outside the list filter them: server tooltip, rail badge, Active Now. [V] That the server sends them at all: [G], Vencord relies on it.
- Who is in a channel: `+0xe164418(cache, channel)` gives the voice states, sorted, with no permission test. [V]
- One function answers "can view": `+0xe173b14`. It has 65 direct callers and must never be changed globally, only inside a thread-local scope.
- A hook scoped to the list builder leaves unreads, badges, quick switcher, search and keyboard channel jump as they are. That is what Vencord wants for all of them.
- To match Vencord outside the list, three small hooks: server tooltip, Active Now, `#` autocomplete.

## 1. The channel record

`0xc0` bytes, all [V]:

| Offset | Field |
|---|---|
| `+0x00`, `+0x08` | has server, server id |
| `+0x10`, `+0x18` | has parent, parent id |
| `+0x20`, `+0x28` | has last message, last message id |
| `+0x58` | id |
| `+0x60`, `+0x68` | name: pointer (text at `+0x10` of it, 0 = none), length |
| `+0x78` | details: overwrites pointer/length at its `+0x18`/`+0x20`, `0x20` bytes each |
| `+0x88` | flags, u64. Bit 17 is byte `+0x8a` & 2 |
| `+0xa8` | more details (user limit) |
| `+0xb8` | position (from the List note) |
| `+0xbc` | type, u16 |

- **By id**: `+0xe0e8794(cache + 0x3af0, &id) -> &record or 0`, `CHANNEL` in `emoji_facts.rs`.
- **All of a server**: pointer at server end `-0x170`, length at `-0x168`, entries of `0x10` bytes with the channel id at `+8`. Look each up by id. Discord's own loop (`+0xdef39b4`) skips the thread types 10, 11, 12, 19, 20.

**What Discord does with OBFUSCATED** [V]:
- Name: `+0xe22aba8(cache, &channel) -> (Arc, len)` and `+0xc74dfbc` give the localized "No Access" (`NO_ACCESS`). So do the views' own versions, `+0xa8f7af0` and `+0xa8f4e6c`.
- Permissions: on a server channel with bit 17 and without bit 13, of a type other than 1, 3, 10, 11, 12, 18 and 19, the reader invents an overwrite "@everyone may not view" (`0x400`). A hidden channel therefore fails View even for someone whose roles would allow it.
- A log line "obfuscated channel access healed" (`+0xe20e87c`) belongs to repairing the state when access is gained. How it is triggered: [G] not followed.

Test "hidden" with server set, bit 17 set **and** `+0xe173b14` = 0. The bit alone may be stale.

**Twin of `channel_access`**: a hash table at cache `+0x5f10` (ctrl), `+0x5f18` (mask), `+0x5f28` (count), entry `0x30`, channel id at entry start, then the stored words. `+0xde0394c` returns the first as permission bits. [V] The order of the other words is [G]. Vinny doesn't need it.

## 2. The permission check

| Question | Function | |
|---|---|---|
| Permission bits | `+0xe162300(cache, channel) -> u64` | remembered per channel, 296 callers |
| Can view (bit 10) | `+0xe173b14(cache, channel) -> bool` | 24 bytes, calls the one above, 65 callers |
| Can connect (bit 20) | `+0xe0ce704(cache, channel) -> bool` | 24 bytes |
| The calculation | `+0xde56478(&ctx, &channel) -> u64` | ctx: `+0x0` has user, `+0x8` user, `+0x58` cache, `+0x60` server |

All [V]. Results are kept in a table at cache `+0x5c58`, valid for one generation (compared with cache `+0x42b0`) and guarded by a mutex byte at `+0x5c50`. **Never change the result of `+0xde56478` when it was called by `+0xe162300`**: the wrong answer would be remembered and leak into every feature.

### Callers by feature

"Untouched" = a hook that only acts inside the list builder `+0xc6ffa18` doesn't change it.

| Feature | Where it tests | Untouched? | Needed for Vencord? |
|---|---|---|---|
| Channel list | `+0xde5604c`, `+0xdf11cc4` | this is the hook | yes |
| Row unread and mentions, server badge | `+0xe10361c`, end result is the View bit | yes | no, hidden stays 0 |
| Unread pills | use the row's counts | yes | no |
| Keyboard channel jump | `+0xa8aaa58` (`channel_jump.rs`), own call of the rows through `+0xc7028f4` | yes, **only if the scope is `+0xc6ffa18`, not `+0xc700198`** | no, hidden must stay out |
| Quick switcher | `+0xc1f1100`, `+0xc1c958c` | yes | no |
| `#` in the message bar | `+0xc69489c` | yes | **yes** |
| `#` in other fields | `+0xc6952c0` (app components), `+0xc695d54` (`autocomplete.rs:394`) | yes | no |
| Search suggestions | through `+0xb22fe60`, which shares `+0xc6ac524` with the message bar | yes | no; see section 5 |
| Notifications | text in `+0xc644b24` only tests bit 17 for the name | yes | no |
| Server tooltip | `+0xa82ad08`, `+0xa7df760` | yes | **yes** |
| Badge on the server icon (voice, stream) | `+0xa9135ac` at `+0xa9139d0` and `+0xa913a88` | yes | no patch in Vencord |
| Voice tooltip | `+0xa82147c` at `+0xa8215c4` | yes | no; that it is the one of a voice row is [G] |
| Active Now | `+0xe0d6638`; streams in `+0xe03aae8` | yes | **yes** |
| Landing on a channel, opening | `+0xe0504c0`, `+0xe050a00`, `+0x6fb265c` | yes | see the Page note |
| Default channel for invites | `+0xc73dde4` | yes | no |
| Message fetch | none seen: the fetch doesn't ask | yes | must be blocked, see the Page note |
| Forward picker | not found out | [G] yes | no |

The Page note says that previous/next channel walks the channel list's rows. The look-ahead (`keybind_lookahead.rs`) that picks the channel takes its rows from `+0xc7028f4`, outside the scope. [V] That no other key path uses the drawn rows: [G], check live.

## 3. Voice users

**Storage** [V]: a table per server: ctrl at server end `-0xb0`, mask `-0xa8`, count `-0x98`, hasher `-0x90`; entry `0x70`, user id first, the state at `+8`. An index from channel to users sits beside it (`-0x90` to `-0x78`). Calls in DMs have their own table at cache `+0xc130`.

**Voice state** [V] (checked against the RPC writer `+0xc5b52b8` and the parser `+0xe71f380`):

| Offset | Field |
|---|---|
| `+0x10`, `+0x18` | has channel, channel id |
| `+0x48` | user id |
| `+0x50`, `+0x58` | request to speak: time, present if not 0 |
| `+0x60`, `+0x61` | deafened, muted by the server |
| `+0x62`, `+0x63` | deafened, muted by themselves |
| `+0x64`, `+0x65` | streaming, camera |
| `+0x66` | suppressed (stage audience) |

**Functions** [V]:

| Use | Function |
|---|---|
| Users of a channel, sorted | `+0xe164418(x0 cache, x1 channel, x8 out Vec<&state> {cap, ptr, len})`; then free the buffer when cap isn't 0. **Corrected 2026-12-24:** `+0x52afb20` is not for this Vec, it drops an iterator `{buf, ptr, cap, end}`; given the Vec it aborts (seen: SIGABRT as soon as a channel had users) |
| One user's state | `+0xe163060(cache, channel, user) -> &state or 0` |
| Where a user is | `+0xe0ba194(cache, user) -> (w0 found, x1 channel)` |

`+0xe164418` works for server channels and calls and has no permission test. The pointers live only while the cache is locked: copy ids and bytes, then free and unlock.

**Filters**:
- Receipt: `+0xdeb6750` and the batch `+0xdeb6560` end in `+0xdeb55cc`. It stores or removes the state, then adds a change record (kind `0x2a`) for the views. No permission test, nothing dropped. [V]
- Channel list: `+0xc6ffa18` collects all states of the server and joins them by channel, no View test. A hidden voice row gets its users by itself. [V] Stage rows only show speakers (`+0xc7157e4`).
- Server tooltip: `+0xa81fc10` first lists the voice and stage channels one can view (`+0xa82ad08`, then `+0xa7df760`) and takes users from those only. [V]
- Active Now: `+0xe0d6638(cache, &map, user) -> (w0 can view, x1 channel)`, then View. [V]

**Unknown users**: a voice state has no name in it. When the event carries a member, `+0xdeb55cc` stores member and user first (`+0xe199cd4`). [V] Otherwise nothing marks the state; the only sign is that `USER` returns 0. The tooltip skips such users. [V] Whether, and how, Discord then asks for the member was **not found**. States that came with the server itself at start-up are the likely case. [G] Vinny's page should count them ("and 2 more") and not ask itself.

## 4. Name, avatar, profile

**Name in a server** [V for the fields, G that `+0x30` is the display name]. Take the first that isn't empty:
1. Member: `+0xca4c920(cache, server, user) -> &member or 0`; nickname pointer `+0x50` (0 = none), length `+0x58`.
2. User: `+0xe0e7e80(cache + 0x3a90, &user) -> &user or 0`; `+0x30`, length `+0x38`.
3. User: `+0x18`, length `+0x20` (username, always there).

Text starts at pointer `+0x10`. The mention suggestions build their names in this order (`+0xc6ab5d0`).

**Avatar** [V, already used by `who_reacted.rs`]: `PICTURE` `+0x94c75d0(user, 1, server, &client, &options, x8 out Option<String>)` gives the address, `PILE` `+0x9813c54` draws one or several from addresses. Same size and options as there.

**Profile on click** [V, already used]: `PROFILE` `+0x2855298(name0, name1, app, &Who) -> bool`, with `Who { in_server: u64, server: u64, user: u64, at: [u32; 6] }`. It opens at the mouse. Make `who_reacted::clicked` take a server and a user and use it for both.

## 5. `#` in the message bar

[V] Path: `+0x61d7a30` or `+0xbafbb00`, `+0xc6a97a0`, `+0xc6ac524`, `+0xc6ae440`, **`+0xc69489c`**. The last gets the candidates (x1, a Vec of `&channel`) and drops each one that fails `+0xe173b14` (`+0xc694ad4`), or View + Connect where only joinable channels are wanted (`+0xe15f760`).

- **Inserted**: `<#id>`, written by `+0xc6a97cc` from the real id. [V] So a hidden channel gives a correct mention.
- **Shown and searched**: the name from `+0xc74dc04`, so "No Access" for all of them. [V] Typing `#no acc` finds them, and they can't be told apart. In a server with many hidden channels they could crowd the list for `#n`; an empty query was not checked. Better behind its own setting, off at first.
- **Hook**: around `+0xc6ae440` set flag C; while it is set `+0xe173b14` answers 1 for hidden channels. (Corrected by the live tests: the message bar asks `+0xe15f760`, so that one answers too. Search calls `+0xc6a97a0` with mode 0 and never reaches `+0xc6ae440`; don't hook `+0xb22fe60`, it takes arguments on the stack.)
- The candidates (`+0xc6b2b48`) are all of the server's channels, filtered by type only (`+0xc6bb534`), so hidden ones are among them. [V]

## 6. Knowing when to redraw

- Discord's selectors note what they read in a tracker (`+0xe214298`, `+0xe214460` with a key), and the cache keeps a counter per server and lists of changes (`+0xe195910` adds the server to one). [V] A view is redrawn when a change matches. [G] That last part was not followed, and Vinny can't join it without building a selector.
- **For Vinny**: every gateway event is applied by the one function Vinny already hooks, `gateway.apply` (`+0xbc68794`). After a batch, if a hidden page is open, queue one check on the main thread: read the users of that channel again, compare with those drawn, and call `window_refresh::soon(app)` only if they differ. This covers voice states, channel changes and gained access.
- The channel list redraws by itself on voice changes, with the memo caveat in the List note.

## Recommended, smallest first

1. **Page data, no hook**: `CHANNEL`, `+0xe173b14`, `+0xe164418`, the names from section 4, `PICTURE`, `PROFILE`.
2. **List**: as in the List note. There is a second way in: `+0xe05659c(x0 cache, x1 server, x8 out set)` is Discord's own list of "not viewable but shown" channels (role subscriptions). Inside `+0xc6ffa18`, adding hidden ids to its result with `+0xe44d79c(&set, id)` has the same effect, without changing a permission answer. It is also the natural place for the filter "only voice" / "only voice with users". Use one way, not both.
3. **Active Now**: after `+0xe0d6638`, if w0 is 0 and x1 is a hidden channel, return w0 = 1 and keep x1. No scope needed: its three callers are all the now playing code. `+0xe03aae8` (streams) tests View by itself in two places [V], so a stream in a hidden channel stays hidden there. Vencord's patch covers voice states only.
4. **Server tooltip**: around `+0xa81fc10` set flag T; while it is set `+0xe173b14` answers 1 for hidden channels.
5. **`#` autocomplete**: section 5.

Hooks 4 and 5 share one hook on `+0xe173b14`. It is 24 bytes, so the 16-byte patch fits, and `reloc` handles the `bl` among them. It runs very often: test the flag first and return.

## Risks
- **Locks**: `+0xe173b14`, `+0xe164418`, the tooltip, the list and Active Now all run with the cache locked by the caller. Never take the lock in those hooks; use the cache pointer in x0. From the page, lock once with `Locked`, copy, unlock, then draw.
- **Permission memory**: `+0xe162300` holds its own mutex while it works. Don't call it from a hook on `+0xde56478`.
- **Threads**: selectors may run off the main thread [G], so flags must be thread-local and cleared after the call, also when Vinny's code fails.
- **Memory**: the Vec and the set belong to Discord. Grow and free them only with Discord's functions.
- **Return pair** of `+0xe0d6638`: keep x1.
- **Privacy**: no ids or names in the log, counts only.

## Check live
1. Does a hidden voice channel with people in it have voice states? This decides whether section 3 is worth anything.
2. How many of their users are unknown right after start-up?
3. Is `+0x30` of a user the display name?
4. Do alt+up/down skip hidden rows with the list hook on?
5. Does Active Now show someone in a hidden channel with hook 3 alone?
6. Which tooltip is `+0xa82147c`?

## Hashes
`(start, end, FNV-1a)`

```
CHANNEL       (0xe0e8794, 0xe0e88d8, 0x4c0eb9e88a69c9e4)
USER          (0xe0e7e80, 0xe0e7fb8, 0xef70a7a08c8fb658)
MEMBER        (0xca4c920, 0xca4ca14, 0xe9dc8f60e868d2ec)
MEMBER_NAMES  (0xc6ab5d0, 0xc6ab778, 0x7f40ad8640ab9320)
CAN_VIEW      (0xe173b14, 0xe173b2c, 0xa40472c9c490a8bc)
CAN_CONNECT   (0xe0ce704, 0xe0ce71c, 0x2dbddfbfda2b184b)
PERMISSIONS   (0xe162300, 0xe162b54, 0x6f1b6495c0605691)
CALCULATE     (0xde56478, 0xde566bc, 0x60253fe44e99fd9d)
VOICE_USERS   (0xe164418, 0xe164770, 0xb9d4089d57cfc907)
VOICE_STATE   (0xe163060, 0xe163484, 0x952d38300621af7a)
VOICE_WHERE   (0xe0ba194, 0xe0ba5a4, 0xd5f104cfbfd73bcc)
VOICE_APPLY   (0xdeb55cc, 0xdeb6560, 0xbb75039946d82519)
LIST          (0xc6ffa18, 0xc700198, 0xe78540fb39536c4b)
LOCKED_SHOWN  (0xe05659c, 0xe0567d8, 0x711a82f5c2f0eb72)
SET_INSERT    (0xe44d79c, 0xe44d958, 0x88a73b41c3e5d418)
UNREAD        (0xe10361c, 0xe103b20, 0xc3a7bbe6ee9072a5)
JUMP_ROWS     (0xc7028f4, 0xc7028fc, 0xfa58574346738e62)
JUMP          (0xa8aaa58, 0xa8aaf24, 0x8322bd80baf8efad)
TOOLTIP       (0xa81fc10, 0xa8202d8, 0xcce3b1d8273a3ac1)
TOOLTIP_LIST  (0xa82ad08, 0xa82ae38, 0xa4f9b62dd0b5daaa)
TOOLTIP_REST  (0xa7df760, 0xa7df840, 0xdba75eecc1a05e8b)
RAIL_BADGE    (0xa9135ac, 0xa913f08, 0xf5b8f0d99eedeba7)
ACTIVE_NOW    (0xe0d6638, 0xe0d6840, 0x56b79f9c23d3dfcd)
HASHTAG       (0xc69489c, 0xc6952c0, 0xe4249c9ab8351969)
HASHTAG_TEXT  (0xc6a97cc, 0xc6a998c, 0xae9d2417c7f970df)
NAME          (0xe22aba8, 0xe22acf4, 0x851c1a0659f19a72)
NAME_VIEWS    (0xc74dfbc, 0xc74e128, 0x0c0f2c201091ec74)
SWITCHER      (0xc1f1100, 0xc1f1850, 0x38c7d1d55fff816a)
HASHTAG_AROUND (0xc6ae440, 0xc6ae5dc, 0xfb795e29e644d63b)
SEARCH        (0xb22fe60, 0xb230e00, 0x495781fba89a7fa6)
STREAMS       (0xe03aae8, 0xe03b1c8, 0x902b7881eef9ab8b)
(0x52afb20, 0x52afb54, 0xdda09fedff9c2f94)  drop of an iterator, not of the Vec (corrected)
```
`LOCK`, `UNLOCK`, `PICTURE`, `PILE`, `ON_CLICK`, `PROFILE` and `CLIENT_REF` are in `emoji_facts.rs` and `who_reacted.rs`.

## Settings in a channel's record (2026-12-24) [V]
Found by comparing every record in the cache (2487 channels with a name) with the JSON Discord keeps in `libdiscord`'s `cache.sqlite`; each matches in every record that has the field.

| Field | Where |
|---|---|
| slowmode | record `+0x54`, u32 |
| age restricted | record `+0xbe`, u8 |
| voice settings | pointer at record `+0xa8`, 0 if none |
| region | in them `+0x0`, `String {cap, ptr, len}`; cap = u64::MAX: automatic |
| bitrate, user limit | in them `+0x34`, `+0x3c`, u32 |
| video quality | in them `+0x48` present, `+0x49` value (only two channels to compare) |
| settings for threads and posts | pointer at record `+0xa0`, 0 if none |
| slowmode in posts, archive after | in them `+0x40` / `+0x44`, `+0x48` / `+0x4c`: u32 present, u32 value |
| default sort order, default layout | in them `+0x68` / `+0x69`, `+0x6a` / `+0x6b`: u8 present, u8 value |

The topic isn't in the record; Discord keeps topics in a table of their own. Not looked up.
