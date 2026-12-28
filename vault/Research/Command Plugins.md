# Command plugins (FriendInvites, SpotifyShareCommands)

Stable 2.0.102170, arm64. Tags: [V] read in code, [G] guess, [S] seen on screen (owner's test).

Both plugins were seen on screen on 2026-12-27: picked from the list, run from the command bar, off live. What was not seen is at the end.
Code: `crates/loader/src/commands.rs`, `friend_invites.rs`. Offsets without the vmaddr.

## Slash command list
- [V] Built-in commands: static table `+0x1a8086b8`, 17 records of 0x58: h0, permissions, name ptr/len, desc key ptr/len, desc ptr/len, options ptr, count, flags. Options: 0x58, name at +0x20, key +0x30, desc +0x40, type flags +0x50 (`0x3_0000_0000` optional string, `|0x101` required).
- [V] `+0xdee2a00(closure, x8 out)`: collects `closure[0]..closure[1]` into a `Vec` of 0xa0-byte items. Only caller `getBuiltInCommands` `+0xe04df2c`. Hooked: run twice (Discord's table, then Vinny's records), lists joined.
- [S] Discord shows the record's description for a key it has no translation of.

- [V] Byte 4 of an option's flags word is its type, with Discord's API numbers: 3 text, 4 whole number, 6 person. [G] 5, 7, 8, 10. 11 (a file) works: seen with petpet's `image`, 2026-12-28.

## Picking a command (command id)
- [V] Byte 1 of the flags word (record +0x51) is the built-in's id. Used: 1-7, 0xa-0x12 (`/shrug` is 1, so flags 0x101 made every Vinny command `/shrug`).
- [V] The converter `+0xe04d100(x8 out, x0, record, x2, x3)` makes the command's id string with `"-{}"` of that byte, unsigned (`u8` Display `+0xea8066c`). The only other thing it does with the id: compare with 0xf.
- [V] Picking resolves that string: `+0xb7bfb68` asks the application commands, then `+0xe1204d0(x8, x0, id ptr, len, x4, x5)`, which parses `-N` as `u8`, maps 1..0x12 to static records and answers -1 (none) for anything else, without panicking. It has 5 callers, all lookups by id.
- Vinny's ids start at 0x80, one per command name. `+0xe1204d0` is hooked (assembly, so x8 passes through): for Vinny's ids it jumps to the converter with Vinny's record, else to Discord's code. Plugin off: the id is nobody's.
- [G] Nothing else treats the id as a closed set of values (a scan found no jump table on it, which is not proof). [G] Discord's command-use history may keep an id like `-128`.
- [S] An option typed in the bar arrives as plain text after the name (`/track hi`); `parse` also takes `message: hi`.

## The command bar (all four are needed)
Without the last two, picking a command left plain text and an open list, and Return did nothing.
- [V] `+0xe04f034(out, a, channel, text, len, _, _, e, f)` matches typed text to a command, with a cache behind it. The list, the bar and the submit all ask it (`+0xe04ddd4`, `+0xe0cd858`, `+0xe04eff4`, `+0xe0ced54`). At each text change `+0xbca4978` drops the active command if it finds none. Hooked (`NAMED`).
- [V] Its answer is 0xd0 bytes: the converted command (0xa0), the section's name `String` at +0xa0, a flag at +0xb8, and the rest of the text (ptr, len) at +0xc0. All of it must be filled: `+0xc3742c8` slices by the rest, and an answer without it ended Discord when a chat with the draft `/track ` opened.
- [V] `+0xe23138c(command) -> (name, len)` tells a built-in (by comparing names) from a bot's command. For a null the submit asks the bot, and the user sees "This interaction failed". Hooked (`IS_BUILT_IN`).
- [V] `+0xe0cd858`'s answer is **0x50 bytes**. Vinny wrote 0x60 at first, over a lock guard that `composer_analytics.rs` keeps right behind it, so the lock was never released and Discord ended (exit 101) at its next use. **Measure an out-value's size from the callers' stack before answering for a function.**

## Running
- [V] `+0xe0cd858(x8 out, x0..x5)`: text after "/" to an action. out[0] -3 not a command, -2 action at out[1]. Action 0: `String` at out[2..5] is sent. Actions 10/11: nothing. Called by the classifier, analytics and `+0x3c6ed94`, so the hook has no effects.
- [V] `+0x3c6ed94(pane, ?, text, len, window, app)`: carries out the action. Hooked for Vinny's commands that don't send: clear the box (`+0x3acef88`, as at `+0x3c6f06c`), client from `+0x3d06ea0` and `+0x9567018`.
- [S] The hooks take the typed command. [G] `+0x3acef88`'s callback is what clears the box. [G] `pane_channel` (from the question code) fits this pane.
- [S] Discord accepts names with spaces in the list and composer; `+0xe095980` is false for them.
- Reply only you see: a `MESSAGE_CREATE` (author Clyde, flags 64) through the local apply used for MESSAGE_UPDATE. [S] The apply takes CREATE with the same key and event 9.

## Requests
- [V] `+0xce6b910(&[u64; 11])` returns a boxed future: +0x10 path, +0x18 len, +0x20 query/body (0), +0x28 client+0x7d0, +0x30 options (0x2b8 bytes, drop `+0xce9e908`), +0x38 method, +0x50 state.
- [V] Method is `http::Method`: 1 GET, 2 POST, 3 PUT, 4 DELETE, 8 PATCH (match at `+0xcf1aba0`, table `+0x15e27dd2`, inside `+0xcf1a32c` on the request's stack). Values under 10 don't panic.
- [V] Output: -2 pending, -1 then a 0x58 response; its `Bytes` body: vtable +0x30, ptr +0x38, len +0x40. Drop `+0xce9f560`.
- [V] The request spawns on tokio: polling it with no runtime entered panics (`Handle::current` `+0xdc93cc8`). That was the exit(101).
- [V] Vinny keeps a handle of Discord's multi-thread runtime, taken at Discord's first request (probe on `+0xcf1a32c`, `try_current` `+0xdc8db60`), and enters it (`+0xdc8f144`, guard dropped by `+0xdc97e90`) around every poll and every drop. No request yet: Vinny's says "That didn't work".
- [S] POST with no body creates an invite. [G] A 4xx is either an error or a body that isn't an invite (both show "Couldn't"/"said no"). An error value is leaked (its drop isn't proven).

## Differences from Vencord
- Track: Vencord reads SpotifyStore. Vinny reads your own sessions' Spotify activity (gateway READY, SESSIONS_REPLACE). No `spotify_track.rs`: Phoenix's local Spotify state was not reverse engineered. If Spotify activity is hidden from status, there is no track.
- Requests are made by Vinny through Discord's client, not by `createFriendInvite`.
- The reply is not stored: it goes when the channel reloads. Sharing uses Discord's own send, so replies work as for typed text [G].

## Seen on screen (2026-12-27)
- FriendInvites: view (none), create (link with Discord's own invite card), view (listed, 0 of 5 used), revoke, view (none).
- `/track`, `/album`, `/artist`: Clyde's "You're not listening to any music." with nothing playing (`/track` and `/album`). Sending, with and without a message, was seen in a test build with a made-up track.
- `/shrug` still works. Both off without a restart: "/" is Discord's own list.

Not seen by Claude, seen by the owner (said 2026-12-27): a song that is really playing (Spotify is closed to Claude), and `/track` as a reply.
