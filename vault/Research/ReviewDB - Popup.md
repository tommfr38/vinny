# ReviewDB: the popup

Discord stable 2.0.101989, 2026-12-24. Code: `crates/loader/src/review_dialog.rs`. Vencord's side: `ReviewModal.tsx`, `ReviewComponent.tsx`, `ReviewsView.tsx`, `BlockedUserModal.tsx`, `ReviewBadge.tsx`, `BlockedBadge.tsx`, `utils.tsx`, `index.tsx`. Overview: [[ReviewDB]].
[V] read in the code, [G] guess. What was seen on screen: [[ReviewDB]].

## Discord's text area
Discord has a box for several lines, used here to write a review. All [V] unless marked.

| Address | What |
|---|---|
| `+0x47c27cc` | (app, window) -> text state that holds several lines; the one-line maker's twin |
| `+0x9c300e4` | (&state) -> the area, 0x1b0 bytes |
| `+0x9d3bdf4` | (&area) -> element |
| `+0x9d7ad40` | its render (relied on, not called) |

- In the area: +0x0 maximum length (`Option<usize>`, left at none), +0x110 placeholder (`Option<SharedString>`), +0x198/+0x199 lines tall (`Option<u8>`: tag, number). Discord's callers use 1, 3, 7 and 17 lines.
- Whether it grows by itself is not known. Vinny sets the lines on every draw from what is typed (1 to 6), guessing 90 characters a line [G].
- A new line is typed through the text state's `replace_text_in_range` without a range: at the cursor, over the selection.
- Styles in a `TextStyleRefinement`: strikethrough 0x40 (thickness +0x14), line height 0x58, font style 0xcc (1 is italic).
- A comment isn't drawn with Discord's rich text: its element needs a message's environment. Vinny reads the inline markdown itself.

Every address used or relied on is checked by hash (`ALL`). One differs: the popups stay off, with one line in the log.

## How it works
- Drawn by the root's draw (`question.rs`). "Blocked Users" from the settings is drawn by `settings_page::layer`.
- Every question to ReviewDB carries the popup's serial, and each list fetch a turn. An answer for a closed popup, another subject or an older page is dropped. Presses carry the list's version, so a press on a list that was just replaced does nothing.
- What had the keyboard gets it back. Until the text box is pressed, a box that is never drawn holds it (Vencord turns autofocus off), so nothing is typed in the chat behind.
- Two text boxes are kept per macOS window and used again.
- Authorizing: Vinny draws over Discord's dialogs, so the popup leaves the screen and gives up the keyboard and its key monitor. It keeps the subject, the page and the text, and comes back with the answer, given or cancelled.
- ReviewDB's notice is taken (which marks it read) only when a Discord window of that account has the keyboard, no popup of this file is open, and no popup of Vinny's settings is.
- Only `http` and `https` addresses are opened or loaded.
- Never logged: names, ids, addresses, what a review says.

## Different from Vencord
**On purpose**
- "ReviewDB website" opens the plain site. Vencord puts your token in the address; a secret doesn't belong in one.
- The support server opens `discord.gg/…` in the browser, where Vencord opens Discord's invite window. A `discord://` link could open another Discord client.
- An unblock that fails keeps the row and says why. Vencord hides failures there. A failed list of blocked users says so too.
- A failed fetch is shown in the list as well as in a toast.
- Your own review stands over the text box when you are logged out as well.
- Escape closes one layer at a time. Enter doesn't confirm "Are you sure?".
- From the settings, "Successfully logged in!" and errors come as Discord's corner notification, not as a toast.

**Not the same yet**
- A notice alone has no key monitor: Escape doesn't close it; OK, the cross and a press beside it do.
- Markdown: bold, italic, underline, strikethrough, inline code, `http(s)` addresses and custom emoji are drawn. Mentions, masked links, headings, quotes, spoilers, code blocks and timestamps stay as typed.
- A formatted line is made of word boxes, so underline and code backgrounds may have thin gaps [G].
- Text of reviews can't be selected. No Tab from button to button. No right-click menu on pictures or names.
- Animated emoji and pictures: whether they move isn't known [G].
- A profile is opened without the server you are in, so it shows no roles.
- The date has no tooltip.

**Guesses about looks [G]**: the width (800), the page numbers' look and "Back"/"Next", no page numbers with a single page, the blocked badge and Unblock drawn with Discord's Deny icon, hover buttons at the row's top right.

## Answers from the screen (2026-12-24)
- Discord's authorize dialog shows above the settings, though Vinny paints the settings last.
- A profile opened from the popup lies over it. Discord also moves the keyboard behind the popup at other times, so "something else has the keyboard" doesn't mean that a profile is open. `visiting` remembers that one was opened from here; it ends when the popup is pressed or has the keyboard again.
- Opening another subject's popup is refused while a review is typed ("Send or clear your review first."), so nothing typed is lost.
- Still open: whether the box grows with Shift+Enter, and tooltips at the list's edges.
