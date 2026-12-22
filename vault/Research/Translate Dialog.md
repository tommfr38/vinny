# Translate: button, dialog and question

Vencord's Translate button in the message bar, its "Translate" modal and the question about Auto
Translate, in Vinny. Code: `translate_dialog.rs`, `composer.rs` (the button), `question.rs`
(`tell`), `overlay.rs` (shared with the Timestamp Picker). Stable 2.0.101989.
[V] read in the code, [G] a guess to check on screen.

## Vencord's (read on GitHub, 2026-12-22)

- `TranslateIcon.tsx`: click opens the modal, Shift+click and right-click toggle `autoTranslate`.
  Only in the main chat (`isMainChat`: `analyticsName === "normal"`). Turning it on from the button
  asks, unless `dismissedAutoTranslateAlert`. The modal's switch doesn't ask.
- The tooltip "Auto Translate Enabled" is forced open for 2000 ms; another message starts it again.
- Icon: 20 px, scaled 1.085, `--green-360` while on. Vinny draws Discord's own `icons/Language.svg`
  (the same 文A sign, rounder strokes) at that size, as the menu and hover toolbar do.
  `green-360` isn't a name in Discord's binary [V], so the colour is written out (hsl 145 65% 39.4%).
- `TranslateModal.tsx`: four `SearchableSelect`s (placeholder "Select a language", five visible,
  close on select), "Detect language" only in the two "from" lists, a divider, the switch.
- `ChatButtons.tsx`: buttons in the order the plugins start: SendTimestamps, SilentTyping, Translate.

## Which bar is the main chat's

`ChatPaneView + 0x274a` (byte) is the pane's kind [V]:

| Kind | Name in Discord | Where |
|---|---|---|
| 0 | Main | the middle of the window, a thread opened in full too [G] |
| 1 | Thread | the panel beside a channel (`thread_pane.rs`) |
| 2 | Inline | a voice channel's chat [G] |
| 3 | Call Popout | [G] |
| 4 | Overlay | the game overlay [G] |

Evidence [V]:
- the constructor `+0x3be50e8` keeps its first argument (`mov x28, x0`) and stores it at
  `+0x3be5a9c` (`strb w9, [x20 + 0x2000, #0x74a]`);
- three makers call it: `+0x3884520` with 0, `+0x3884d1c` (`thread_pane.rs:1430`) with 1, and
  `+0x3884800` with 2 to 4 (its lookup `+0x3c3218c` panics "the workspace lays out {kind} itself"
  for 0 and 1);
- that panic prints the kind with `+0x3cc328c`, whose names are "Main Thread Inline CallPopout
  Overlay" cut at 0, 5, 0xc, 0x13, 0x1e;
- a bar button's first argument is the pane: the composer view `+0x3c98880` keeps its x0 at
  `[sp+0xa8]` and passes that at `+0x3c9bbe0`.

So only kind 0 gets the button. The button lookup `+0x3acf434` has one caller, the composer view
[V]: a forum's post form, the "new thread" form and the box for editing a message are drawn by other
views and have no Vinny buttons at all.

Guard: hashes of `+0x3be50e8..+0x3be62b8`, `+0x3884520..+0x3884800`, `+0x3cc328c..+0x3cc32b4`
and the button loop. Without them there is no Translate button (the rest of the bar is unchanged).

To find it again: the panic text above leads to the names' function; the string
`thread_pane.rs` line 1430 leads to the thread pane's maker; both makers call the constructor.

## Presses

- gpui's mouse-down listener is called for every button [G: gpui's source; not seen live for a right
  press]. Which button and Shift come from AppKit's `currentEvent`, which is the press being
  handled, because gpui runs its listeners inside `mouseDown:` [G]. Control-click counts as right.
- If a right-click does nothing, in lldb: break on `vinny_loader::translate_dialog::clicked` and
  right-click the button. No stop: gpui doesn't call the listener for that button. A stop: `x0` is
  `0x5452414e0008nnnn`, and `po [[NSApplication sharedApplication] currentEvent]` must say
  RightMouseDown (type 3).

## The dialog

- Drawn by the root's draw. Not over the settings, which are painted after it [L]: opened from there, `settings_page::layer` draws it.
- Lists are scrolled by Vinny, not gpui: an AppKit monitor gives the wheel, the box cuts off what
  doesn't fit (`overflow.y` = 2, gpui's Hidden: its enum is Visible, Clip, Hidden, Scroll and Scroll
  is known to be 3) [G on screen]. That is what lets a list open on its language and follow the
  arrow keys, which gpui's own scroll box can't be told to do.
- Typing filters by the tiers of `match-sorter` (whole, start, word start, inside, initials, letters
  in order). That Discord's `SearchableSelect` uses it is from memory [G].
- Heights are fixed so that a list opens beside its field; where there is no room under it, above.

## Settings

Hidden settings have no row in a plugin's popup (`settings_page::rows_of`). "Reset all" puts them
back too: tried in a test on the real plugin's rows (it wrote defaults over all five).
