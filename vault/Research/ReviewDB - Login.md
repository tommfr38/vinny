# ReviewDB - Login

Signing in to ReviewDB through Discord's own authorize dialog. Discord stable 2.0.101989, 2026-12-24. Part of [[ReviewDB]].
**[V]** = read in the code, **[G]** = a guess. Everything here is static reading: **nothing has been run on screen yet.**

## Way A: Discord's own dialog, by calls only
Discord has an "in-app consent" service: modal key `oauth2-in-app-consent`, view `nav::apps::authorize::ConsentHolder` around `authorize_modal::AddApp`. Its own bug reporter signs in through a sibling (`+0x479bfd8`). It takes any request and a callback for the location, so there is nothing to hook and no browser to hold back. B (deep link) and C (browser) weren't needed.

`+0x5222de0(x0 = &weak handle, x1 = &request, x2/x3 = Box<dyn FnOnce(Option<String>, &mut App)>, x4 = app)` [V]
- The handle is only borrowed: `{entity id, Arc of the reference counts, TypeId}`. The Arc is at `app + 0x68`. It must state the Workspace's TypeId `4ae0e8f979a64bb4 eaf9cb88df5d46f9` (`+0x6fc3b24`).
- The request is only borrowed and copied (`+0xcfd2fe0`).
- The box is taken. `+0x5ea3b90` calls `vtable+0x18(data, *String, app)`, and frees the data only if its size isn't 0.
- If the window is gone, the answer is none, given later (`+0x4f65ba0` to `+0x505afec`).
- gpui's update panics when the Workspace is already out for an update, so Vinny checks that first (`question::entity`).

### The request (0x110 bytes)
| Offset | What | Ours |
|---|---|---|
| 0x00 | `Option<u64>`, permissions [G] | none |
| 0x10 | scopes, `Vec<String>` | `identify` |
| 0x28 | `Option<String>`, integration type [G] | none |
| 0x40 | redirect | `https://manti.vendicated.dev/api/reviewdb/auth` |
| 0x58 | response type | `code` |
| 0x70, 0x88, 0xa0 | state, code challenge, its method | none |
| 0xb8, 0xd0, 0xe8 | `Option<String>`, names unknown | none |
| 0x100 | application id | 915703782174752809 |
| 0x108, 0x109 | flags, names unknown | 0 |

None in an `Option<String>` is a capacity of `u64::MAX`.

## Nothing is granted without the button
- The POST that grants (`+0xcfd4d08`, through the island `+0x7c1ff2c`) is sent by `AddApp::authorize` (`+0x3271a38`) [V].
- That has two callers [V]: the button's handler `+0x326e330`, and the end of the first load `+0x3028c1c`, which goes on by itself only if `+0xe613958` says so: the request's `prompt` (+0xe0 of the copied request) must be the text `none`.
- This entry always leaves `prompt` empty (`+0xcfd2fe0`) [V]. Someone who authorized ReviewDB before still has to press the button.
- The page has "Signed in as" [V]; the client is that of the window's Workspace, so the account is the one shown there [V].

## The answer
- After a POST, `+0x3029088` (authorize) or `+0x3028054` (cancel) calls `+0x3267640`: with a "done" callback it hands over the location, closes the dialog and skips the opening of the redirect [V].
- "Done" puts the location in a cell (`+0x4836484`). When the dialog's view is released, for whatever reason, `+0x5051594` takes it out and calls our box [V]. Closed without an answer: none.
- Cancel sends the same POST with "authorize" false once the page has loaded (`+0x326e408`) [V], so its answer is a location with `error=access_denied` [G]. `review_auth.rs` calls both "didn't authorize". Vencord's `cancelCompletesFlow={false}` has no counterpart here.
- An error while loading or authorizing is shown by the dialog itself [G]; closing it then gives none.

## In `review_auth.rs`
- `then` runs from the main queue, since the answer comes while gpui takes views apart.
- One dialog at a time. A second `authorize` gets its own error at once and leaves the first alone.
- The location must start with ReviewDB's redirect and carry a code. It is never logged. Discord's copy is wiped and freed; the copy given to `then` isn't wiped.
- 27 functions are checked by hash (the constants `OPEN_DIALOG` and `RELIED`). One differs: `ready()` is false, one log line.

## To know
- Vinny's own popups are drawn over Discord's dialogs. The reviews popup must close before `authorize`, or it covers this one.
- Discord's modal stack is on the Workspace (`+0x6f0`), and a new modal is pushed on top [V]. What happens if the bug reporter's dialog, with the same key, is already open wasn't followed.

## On screen
What was seen and what wasn't: [[ReviewDB]].
