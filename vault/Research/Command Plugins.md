# Command plugins (FriendInvites, SpotifyShareCommands)

Stable 2.0.102170, arm64. Tags: [V] read in code, [G] guess, [S] seen on screen (owner's test).

First on-screen test: listing worked, and the text route reached the request. Two bugs, fixed since and not yet run:
picking a command showed `/shrug` (copied id), and `/view friend invites` ended Discord with exit(101) (request polled outside tokio).
Code: `crates/loader/src/commands.rs`, `friend_invites.rs`. Offsets without the vmaddr.

## Slash command list
- [V] Built-in commands: static table `+0x1a8086b8`, 17 records of 0x58: h0, permissions, name ptr/len, desc key ptr/len, desc ptr/len, options ptr, count, flags. Options: 0x58, name at +0x20, key +0x30, desc +0x40, type flags +0x50 (`0x3_0000_0000` optional string, `|0x101` required).
- [V] `+0xdee2a00(closure, x8 out)`: collects `closure[0]..closure[1]` into a `Vec` of 0xa0-byte items. Only caller `getBuiltInCommands` `+0xe04df2c`. Hooked: run twice (Discord's table, then Vinny's records), lists joined.
- [S] Discord shows the record's description for a key it has no translation of.

## Picking a command (command id)
- [V] Byte 1 of the flags word (record +0x51) is the built-in's id. Used: 1-7, 0xa-0x12 (`/shrug` is 1, so flags 0x101 made every Vinny command `/shrug`).
- [V] The converter `+0xe04d100(x8 out, x0, record, x2, x3)` makes the command's id string with `"-{}"` of that byte, unsigned (`u8` Display `+0xea8066c`). The only other thing it does with the id: compare with 0xf.
- [V] Picking resolves that string: `+0xb7bfb68` asks the application commands, then `+0xe1204d0(x8, x0, id ptr, len, x4, x5)`, which parses `-N` as `u8`, maps 1..0x12 to static records and answers -1 (none) for anything else, without panicking. It has 5 callers, all lookups by id.
- Vinny's ids start at 0x80, one per command name. `+0xe1204d0` is hooked (assembly, so x8 passes through): for Vinny's ids it jumps to the converter with Vinny's record, else to Discord's code. Plugin off: the id is nobody's.
- [G] Nothing else treats the id as a closed set of values (a scan found no jump table on it, which is not proof). [G] Discord's command-use history may keep an id like `-128`.
- [G] The pill's Return sends composer text through `+0x3c6ed94` as typed commands do, with the option as `value` or `message:value` (`parse` takes both).

## Running
- [V] `+0xe0cd858(x8 out, x0..x5)`: text after "/" to an action. out[0] -3 not a command, -2 action at out[1]. Action 0: `String` at out[2..5] is sent. Actions 10/11: nothing. Called by the classifier, analytics and `+0x3c6ed94`, so the hook has no effects.
- [V] `+0x3c6ed94(pane, ?, text, len, window, app)`: carries out the action. Hooked for Vinny's commands that don't send: clear the box (`+0x3acef88`, as at `+0x3c6f06c`), client from `+0x3d06ea0` and `+0x9567018`.
- [S] The hooks take the typed command. [G] `+0x3acef88`'s callback is what clears the box. [G] `pane_channel` (from the question code) fits this pane.
- [G] Discord accepts names with spaces in the list and composer; `+0xe095980` is false for them.
- Reply only you see: a `MESSAGE_CREATE` (author Clyde, flags 64) through the local apply used for MESSAGE_UPDATE. [G] The apply takes CREATE with the same key and event 9.

## Requests
- [V] `+0xce6b910(&[u64; 11])` returns a boxed future: +0x10 path, +0x18 len, +0x20 query/body (0), +0x28 client+0x7d0, +0x30 options (0x2b8 bytes, drop `+0xce9e908`), +0x38 method, +0x50 state.
- [V] Method is `http::Method`: 1 GET, 2 POST, 3 PUT, 4 DELETE, 8 PATCH (match at `+0xcf1aba0`, table `+0x15e27dd2`, inside `+0xcf1a32c` on the request's stack). Values under 10 don't panic.
- [V] Output: -2 pending, -1 then a 0x58 response; its `Bytes` body: vtable +0x30, ptr +0x38, len +0x40. Drop `+0xce9f560`.
- [V] The request spawns on tokio: polling it with no runtime entered panics (`Handle::current` `+0xdc93cc8`). That was the exit(101).
- [V] Vinny keeps a handle of Discord's multi-thread runtime, taken at Discord's first request (probe on `+0xcf1a32c`, `try_current` `+0xdc8db60`), and enters it (`+0xdc8f144`, guard dropped by `+0xdc97e90`) around every poll and every drop. No request yet: Vinny's says "That didn't work".
- [G] POST with no body creates an invite. [G] A 4xx is either an error or a body that isn't an invite (both show "Couldn't"/"said no"). An error value is leaked (its drop isn't proven).

## Differences from Vencord
- Track: Vencord reads SpotifyStore. Vinny reads your own sessions' Spotify activity (gateway READY, SESSIONS_REPLACE). No `spotify_track.rs`: Phoenix's local Spotify state was not reverse engineered. If Spotify activity is hidden from status, there is no track.
- Requests are made by Vinny through Discord's client, not by `createFriendInvite`.
- The reply is not stored: it goes when the channel reloads. Sharing uses Discord's own send, so replies work as for typed text [G].

## Check on screen (in this order)
1. Start with both plugins on: log says "hooked slash commands". "/" lists them; built-ins still work, `/shrug` too.
2. `/track` with Spotify playing, with and without a message, and as a reply. Nothing playing: Clyde message.
3. Pick `/view friend invites` from the list: its own pill, not `/shrug`. Escape or × cancels it. Return runs it once. Then create, then revoke.
4. `/track` picked: pill with optional `message`; the message arrives once. `/shrug` still shows its own pill.
5. Turn both off: "/" is Discord's again.
