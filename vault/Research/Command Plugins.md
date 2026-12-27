# Command plugins (FriendInvites, SpotifyShareCommands)

Stable 2.0.102170, arm64. Tags: [V] read in code, [G] guess. Nothing here was run in Discord yet.
Code: `crates/loader/src/commands.rs`, `friend_invites.rs`. Offsets without the vmaddr.

## Slash command list
- [V] Built-in commands: static table `+0x1a8086b8`, 17 records of 0x58: h0, permissions, name ptr/len, desc key ptr/len, desc ptr/len, options ptr, count, flags. Options: 0x58, name at +0x20, key +0x30, desc +0x40, type flags +0x50 (`0x3_0000_0000` optional string, `|0x101` required).
- [V] `+0xdee2a00(closure, x8 out)`: collects `closure[0]..closure[1]` into a `Vec` of 0xa0-byte items. Only caller `getBuiltInCommands` `+0xe04df2c`. Hooked: run twice (Discord's table, then Vinny's records), lists joined.
- [G] An unknown description key makes Discord show the record's description. Flags copy `/shrug` (0x101), so picking a Vinny command must not be taken for `/shrug`.

## Running
- [V] `+0xe0cd858(x8 out, x0..x5)`: text after "/" to an action. out[0] -3 not a command, -2 action at out[1]. Action 0: `String` at out[2..5] is sent. Actions 10/11: nothing. Called by the classifier, analytics and `+0x3c6ed94`, so the hook has no effects.
- [V] `+0x3c6ed94(pane, ?, text, len, window, app)`: carries out the action. Hooked for Vinny's commands that don't send: clear the box (`+0x3acef88`, as at `+0x3c6f06c`), client from `+0x3d06ea0` and `+0x9567018`.
- [G] `+0x3acef88`'s callback is what clears the box. [G] `pane_channel` (from the question code) fits this pane.
- [G] Discord accepts names with spaces in the list and composer; `+0xe095980` is false for them.
- Reply only you see: a `MESSAGE_CREATE` (author Clyde, flags 64) through the local apply used for MESSAGE_UPDATE. [G] The apply takes CREATE with the same key and event 9.

## Requests
- [V] `+0xce6b910(&[u64; 11])` returns a boxed future: +0x10 path, +0x18 len, +0x20 query/body (0), +0x28 client+0x7d0, +0x30 options (0x2b8 bytes, drop `+0xce9e908`), +0x38 method, +0x50 state.
- [V] Method: 1 GET, 2 POST, 3 PUT, 4 DELETE, 8 PATCH (match at `+0xcf1aba0`, table `+0x15e27dd2`). [G] the request struct uses the same enum (`/users/@me/invites` route has 2, `/checkpoint` 1).
- [V] Output: -2 pending, -1 then a 0x58 response; its `Bytes` body: vtable +0x30, ptr +0x38, len +0x40. Drop `+0xce9f560`.
- [G] A future polled on the main queue behaves as under Discord's own gpui tasks. This is the riskiest point: a missing runtime would crash.
- [G] POST with no body creates an invite. [G] A 4xx is either an error or a body that isn't an invite (both show "Couldn't"/"said no"). An error value is leaked (its drop isn't proven).

## Differences from Vencord
- Track: Vencord reads SpotifyStore. Vinny reads your own sessions' Spotify activity (gateway READY, SESSIONS_REPLACE). No `spotify_track.rs`: Phoenix's local Spotify state was not reverse engineered. If Spotify activity is hidden from status, there is no track.
- Requests are made by Vinny through Discord's client, not by `createFriendInvite`.
- The reply is not stored: it goes when the channel reloads. Sharing uses Discord's own send, so replies work as for typed text [G].

## Check on screen (in this order)
1. Start with both plugins on: log says "hooked slash commands". "/" lists them; built-ins still work, `/shrug` too.
2. `/track` with Spotify playing, with and without a message, and as a reply. Nothing playing: Clyde message.
3. `/view friend invites` (a GET, safest request) first, then create, then revoke.
4. Turn both off: "/" is Discord's again.
