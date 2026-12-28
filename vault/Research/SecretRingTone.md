# SecretRingTone (SecretRingToneEnabler)

Port of Vencord's: an incoming call always rings with one of Discord's two secret ringtones. `crates/loader/src/secret_ringtone.rs`, `crates/vinny/src/plugins/secret_ringtone.rs`, stable 2.0.102170. [V] read in the code, [L] seen live, [G] a guess.

- [V] `+0x84d2994 (state, app)` (hash `0xfe9d5c170714ec95`) starts and stops the ring. For an outgoing call the name is `call_calling`; for an incoming one it picks by sound pack: 7 `halloween_call_ringing`, 8 `winter_call_ringing`, others `call_ringing`, and for 0 (Classic) one random number (`+0xe92a56c`): 499 of a thousand (`+0x84d2c54`, `b.hs`) gives, by bit 32, `call_ringing_beat` or `call_ringing_snow_halation`.
- [V] It is Discord's web client in Rust: there too the secret ones exist only for the Classic pack, and the pick is made once per start and sound pack (read in the public web bundle, 2026-12-28).
- [V] Both files are inside Discord's program (`sounds/call_ringing_beat.mp3`, `sounds/call_ringing_snow_halation.mp3`).
- While on, `b.hs` does nothing (Vencord's `500 !== random` to `false`). With `onlySnow` the two `csel`s always take the snow one (Vencord takes "beat" out of the list). Off puts Discord's instructions back.
- Needs a restart, as in Vencord: the ring picked earlier in the same run is kept by Discord.

## Differences from Vencord
None known. As there: with another sound pack than Classic nothing changes, and beat or snow stays the same until the next start (without `onlySnow`).

## To check on screen
1. On, restart, sound pack Classic, somebody calls: a secret ringtone. `onlySnow`, restart: Snow Halation.
2. Your own outgoing call: the usual sound. Off, restart: the usual ring.
3. NotificationVolume still changes its loudness.

Seen live (2026-12-28), as the name Discord gives its player: `call_ringing_beat` with the plugin on, `call_ringing_snow_halation` with `onlySnow`; off puts back Discord's three instructions. Nobody listened to it.

For the next test: do not disturb, an open chat with the caller and the Winter Sound Pack each keep the secret ringtone away. A call that already rings when you switch accounts is silent until it changes.
