# iLoveSpam

Stable 2.0.102170. [V] read in the binary, [L] seen on screen, [G] a guess.
Code: `crates/loader/src/no_blocked.rs` (shares NoBlockedMessages' hooks), `no_unblock_to_jump.rs`.

- A row's kind byte: 1 blocked, 2 ignored, 3 "hidden from likely spammer" (`+0xc67449c` picks the line's text), 0 and 4 others, 0xff none [V].
- On: a row drawer's copy of its arguments gets 0xff; the group function answers 0xff to the old-rows drawer and the keyboard's steps.
- Rows aren't changed where made (`+0x3b8c548`): their arguments are kept, so a switch would need a remake.

## When Discord hides a likely spammer [V]
`+0xc6726cc(cache, message, hide here?)` answers the kind; "hide here?" is `+0xc672620(cache, channel)`: not a DM, **and a feature Discord switches on by itself (`+0xc67628c`)**, and you aren't marked as a spammer yourself. The message's author is asked about with `+0xe1f0f44(cache, message)`: flag 1 << 20.

**For the owner's account the feature is off on 2026-12-27:** a made-up spammer's message was shown with the plugin off, in a server's channel and in a group [L]. So the chat looks the same with and without the plugin until Discord switches it on. The question before a jump ("Are you sure?") doesn't depend on it.

## Seen on screen (2026-12-27)
With a made-up spammer and the feature forced on in a test build: off = "1 message hidden from likely spammer" and "Are you sure?" before a jump; on = an ordinary row, and the jump at once; switching works live.

## Differences from Vencord
Vencord unsets the flag everywhere. Here only the chat's rows and the question before a jump. Left as Discord has them: no notification for a likely spammer's message (`+0xe177294`), the mark on the server's Members page (`+0xe1e9cb8`), and the other chat view (`topical_nav.rs`).
