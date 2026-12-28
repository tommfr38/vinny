# OnePingPerDM

Port of Vencord's: one sound and desktop notification per unread DM. `crates/loader/src/one_ping.rs`, stable 2.0.102170.

- [V] `+0xbb79410` (the message alert's ask) finds the message in the cache (`+0xb7c5268`) and calls `+0xe179a00(x8 = Decision, cache, &Message, ..)`. One caller.
- [V] A Decision with `[0]`, `[+0x10]` zeroed is what `+0xe179a00` writes for a blocked sender: no sound, no desktop notification. Hooked, so both stop, as Vencord's two patches do.
- [V] `+0xe0fdd00(cache, &channel record, now, 0)` is a channel's unread mentions, from its read state (cache +0xbf28, 0x48 each, count +0x30); 0 if muted. (`+0xe162aa0` is a whole server's and gives 0 for a DM.)
- [V] Message: channel `+0x1f0`, mentions `+0x78`/`+0x80` (0x90 each, id `+0x28`), everyone `+0x2a9`. Channel type: record `+0xbc` (1 DM, 3 group).

Difference from Vencord: Vencord asks "is this the oldest unread message"; this asks "is there more than one unread". [G] that the count already includes the message when the alert is decided (if not, the second message is heard too). A DM you are looking at counts 0, so Discord's own choice stands there; Vencord silences it.

- [L] Only the account on screen is alerted. The count includes the message being decided: 1 for the first unread, 2 for the next.

Measured 2026-12-28 with two accounts: two messages into an unread DM, the first got its sound and notification, the second got neither. Not seen: a group DM, and the two "allow" options (unit tests only).
