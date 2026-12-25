# Message Plugins: Embeds (UnsuppressEmbeds)

2026-12-25, stable 2.0.102170, offsets from the image base. **[V]** read in the binary, **[G]** guess. Both directions were seen on screen on 2026-12-25, on an own message ([[Message Plugins]]). Code: `crates/loader/src/suppress_embeds.rs`, `crates/vinny/src/plugins/unsuppress_embeds.rs`.

## Answer
Both directions work through Discord's own request. Vinny builds no request and never sees the token.

- **Suppress** starts Discord's own "Remove all embeds" task, the same as the X on an embed.
- **Unsuppress** starts the same task. A probe on the request inside it takes bit 2 out of the flags just before they are written into the body.

## Discord's path [V]
| What | Range and hash |
|---|---|
| START `(&[channel, message], session, app)`, embed_slots.rs:29 | `(0x3b88eb4, 0x3b88fac, 0x3b7ed939d39f01ed)` |
| The X's click, passes its session and app to START | `(0x3bd3914, 0x3bd393c, 0xdead8ed0bdef4e13)` |
| TASK, the async poll, ops/messages.rs:830 | `(0x3b7f1f0, 0x3b7f6d4, 0xb4fdb51c908e701f)` |
| PATCH, the async poll of the flags request, endpoints.rs:808 | `(0x3b9014c, 0x3b904dc, 0x2704c9e0d6cb3acf)` |
| Spawn / let it run and log a failure | `(0x3a54710, 0x3a54834, 0xd7ffcfdc58c76676)`, `(0x912faac, 0x912fc38, 0xedfa9ca2f5ea1c99)` |
| `(window, app)` to the window's session; session to `&Client`; session to its executor | `(0x95a0d48, 0x95a0e18, 0xccb03148d529fef4)`, `(0x9567018, 0x9567020, 0x71e0d9b63650a972)`, `(0x9567020, 0x956704c, 0x5f19d91b9c525786)` |

TASK, in order:
1. The message must be in the cache, or it ends without a request.
2. It opens the thread again if it is archived (`+0x3b9398c`, threads.rs:804).
3. It reads the cached message's flags (`+0x210`) and does `orr x27, x8, #4` (`+0x3b7f3a8`).
4. It awaits PATCH, with the state `{client + 0x7d0, channel, message, flags}` and the step byte at `+0x368` (0: not started). The body is `{"flags": n}`, the address `/channels/{}/messages/{}`.
5. It applies the server's answer locally (`inject.rs` stands in there, so MessageLogger sees it).

PATCH has one other caller, `+0x3bb1d28`, which sets or clears bit 19 the same way (message action 11, started by `+0x3c8eb80`). Which feature that is wasn't looked up. The probe leaves it alone.

## How a request is recognised
The click notes `{client + 0x7d0, channel, message}`. The probe acts only at step 0, on an exact match, once. A note is dropped after 60 s, and when you pick Suppress on the same message. Without that limit, a note whose task ended early could turn a later "Remove all embeds" around.

All other flags stay as Discord read them.

## The menu
- Facts are read before the builder runs, where the cache's lock is known to be free (`MESSAGE_WITNESSES`): the message as Discord's JSON, you, and Embed Links in the channel.
- Conditions as Vencord: suppressed, or embeds, or embeds in a forward; your own message needs Embed Links (always there in DMs).
- Place: `splice(deleteIndex - 1, 0, item)`, `Place::OneBefore("delete")`: above the item above Delete Message. No Delete Message, no item.
- Red for "Suppress Embeds" (`Line::Red`), normal for "Unsuppress Embeds".

## Differences from Vencord
- Icons: Discord has no crossed-out picture. Suppress has `EyeSlash` (0x122), Unsuppress `Image` (0x164).
- Flags are read when the request is made, not when the menu opened.
- An archived thread is opened again first, as Discord does for the X.
- Nothing is offered when the message isn't loaded in its channel, or Discord can't say who you are or what you may do there.

## Unsure
- [G] That the server brings the embeds back when the bit is cleared: it is Vencord's request, but it wasn't sent from here.
- [G] That a session is always found for a window with a message menu. Discord's function panics without one; its own message code calls it the same way.
- A refusal (403) shows nothing; Discord only logs it. Vencord shows nothing either.
