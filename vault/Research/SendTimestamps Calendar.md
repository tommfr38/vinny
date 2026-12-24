# SendTimestamps: the button and its Timestamp Picker

Stable 2.0.101989, offsets from vmaddr 0x100000000. [V] read in the code, [G] guess. Seen on screen 2026-12-22 ([[Log/2026-12-22]]).
Code: `composer.rs` (buttons), `timestamp_picker.rs` (picker), `timestamp_input.rs` (the field's logic).

## Vencord (read on GitHub, 2026-12-22)
`src/plugins/sendTimestamps/index.tsx`, `styles.css`, `src/api/ChatButtons.tsx`.
- Button "Insert Timestamp", in any chat bar (main and thread sidebar). Buttons are in plugin start order (by name) and before Discord's: SendTimestamps, SilentTyping, Discord's.
- Icon: Material "today", 24 view, 20 px scaled by 1.2.
- Modal "Timestamp Picker": empty `datetime-local` input, heading Format, a 3-column grid `R t T d s S D f F` (start `f`), "Raw Markdown:" and the code, Copy (stays open, toast "Copied to clipboard!") and Insert (`<t:N:x>` and a space at the caret, then closes).
- Empty or unfinished input: the time now, `Math.round(ms / 1000)`.

## Discord's functions
| What | Range, FNV-1a | Contract | Evidence |
|---|---|---|---|
| Timestamp text | `(0xe9298d8, 0xe929a14, 0x1cfa22e8b5696cf3)` | `(locale ptr, len, zone, 24h byte, secs, char, now secs) -> String` through x8 | [V] switches on R t T d s S D F, else f; R goes to `+0xea1a53c` with secs - now, the rest to `+0xe9f6c0c` |
| Date context | `(0x90f3ce8, 0x90f3de8, 0xd3189075a63dedb6)` | `(&client) -> {zone, locale ptr, len, 24h byte}` through x8 | [V] locale is a static name, the zone comes from a global once-cell (`+0xde972b8`), and Discord's callers free nothing. 1 = 24 hours [G, from the setting's mapping in `+0xde96ec0`] |
| Insert at the caret | `(0xa12e1a4, 0xa12e404, 0x1ebbf7b3f3e14eaa)` | `RichTextState (state, ptr, len, &cx)` | [V] takes the marked range, else the selection (+0x1c0/+0x1c8), then edits through `+0xa12f7bc`; it returns without inserting if a range at state +0x198 or +0x108 forbids it |
| Focus the box | `(0xa12e194, 0xa12e1a4, 0x73956cfbb1df3c03)` | `(state, window, app)` | [V] focuses the handle at state +0x120 |

- Discord's own picker insert `+0x3b717fc` does downgrade, insert, focus on pane +0x1a80 in this way [V]. It first adds a space if the box has text not ending in one; Vencord's `INSERT_TEXT` handler wasn't read, so Vinny inserts exactly Vencord's text.
- Insert does nothing while state +0x5ce or +0x5d5 is set [V]; Vinny looks for the text afterwards and logs if it isn't there.
- `RichTextState::replace_text_in_range` (`+0xa232b4c`) with no range also means "at the caret" [V]; not used.
- The bar's buttons are called as `(pane, props, window, &cx)`: `+0x3c9bbdc..+0x3c9bbec` [V]. `+0x3c98880` uses the same first argument with +0x1a80. So each button knows its own pane.
- Times outside 0001-01-01..9999-12-30 aren't given to Discord's text function (its zone lookup `+0xe90dd2c` range-checks; past that wasn't read). The raw markdown is shown instead.
- Callers of the timestamp text: `+0x61dedb4` (id "editor-timestamp") through `+0xd6daa40` [V].

## Discord's own timestamp editor
`+0x61e80d8` (chat-editor-view/timestamp_editor.rs) is behind the experiment "2026-10-timestamp-editor": "Insert timestamp", a date, a time, a format list `F f D S s d T t R`. Not used: Vencord's picker is a different one, and it is off for most accounts. Its date field (`+0x98212a0`) needs an entity with many properties, so Vinny draws its own.

## Finding them again
- Strings "editor-timestamp" and "2026-10-timestamp-editor" lead to `+0x61dedb4`: its calls are client, context, then `+0xd6daa40`, which branches to the text function.
- `--refs` of `replace_text_in_range` and `Entity::downgrade`; the closure that checks the RichTextState TypeId and calls downgrade, insert, focus is the picker insert.

## Style bytes (`ui.rs`)
`+0x276` = 1 is flex-wrap [G: the only byte among the flex ones with values 0, 1, 2, written by fluent setters]. Top inset is `+0x1c8` [V: first of the four insets].

## Differences from Vencord that stay
- The field is drawn by Vinny after Chromium's: segments, arrows, Tab, letters for AM/PM, calendar with time columns, Clear and Today. Years have four digits (Chromium: six), and a date can't be pasted.
- The keyboard starts in the first segment, and Escape closes the calendar before the picker.
- Keys go through an AppKit monitor while the picker is open. Command-Q, W, H, M and backtick pass; every other key stops there.
- The relative preview changes when the window draws, not every second.
- Turning a plugin off and on in Vencord moves its button to the end; here the order is fixed.
- The settings page has no "Examples" text (`settingsAboutComponent`).
- The toast's place (top, centre) is [G].
