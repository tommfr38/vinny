# VcNarrator

Stable 2.0.102170. [V] read in the binary, [G] a guess. Seen on screen 2026-12-28: the settings and their example buttons. The log said that your own join, leave, deafen and undeafen and an example were spoken; that it can be heard was tested by the owner (said 2026-12-28).

Code: `crates/loader/src/narrator.rs`, `crates/vinny/src/plugins/vc_narrator.rs`. No new hooks.
- It runs right before Discord looks at a gateway event, on the connection's task (as `server_names.rs`): the cache still has where someone was, and can be read there without a lock.
- Your own voice state counts only for this Discord's session. The session is known by a hash of its id from READY.
- Where you are is followed while the plugin is off too, so it can be switched on in a call.
- macOS speaks (`AVSpeechSynthesizer`). Nothing is sent, and no name or text is logged (D15).

Differences from Vencord:
- The voice is a text box with a voice's name.
- The rate is Vencord's times macOS' default, at most macOS' maximum.
- Unmuting while deafened is said as "undeafened".
- Mute and deafen come from the server's echo.
- The nickname is the one in the voice channel's server.
- The example buttons are rows in the settings.

Not seen by Claude: other people joining, leaving or moving.
