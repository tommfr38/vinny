# Pin DMs - Popup

> Written before the live tests of 2026-12-24. What was seen on screen, and what wasn't: [[Pin DMs]].

Agent notes for [[Pin DMs]], 2026-12-24: the "New Category" / "Edit Category" popup (Vencord's `CreateCategoryModal.tsx`), in `crates/loader/src/category_dialog.rs`. Discord stable 2.0.101989, offsets from vmaddr `0x100000000`. [V] read in the code or tested, [G] guess. Written before it was run; it has since been seen working in Discord.

## How to call it
```rust
crate::category_dialog::open(window, app, "New Category", "Create", Draft { name, colour }, |draft| { .. });
crate::category_dialog::ready()        // false: leave the menu entry out
crate::category_dialog::DEFAULT_COLOUR // Vencord's, for a new category
```
- `window` and `app` are gpui's, as a menu click gets them. The interface asked for had neither; the text boxes and the focus need both. `title` and `button` are `&'static str`, because drawn text must be.
- It can be called from any thread. It opens once the window is idle (`overlay::from_queue`); if it can't open, that is logged and `saved` is dropped.
- `saved` runs on Discord's UI thread, outside any update, with no lock of the popup held. On cancel it is dropped.
- Nothing about the name is logged, not even its length.
- Until something calls `open`, the compiler warns about unused code.

## How it works
- **Drawing**: a hook in the root's draw (`question.rs`), like Translate's dialog, with the same card, shade and fade.
- **Text**: Discord's own text boxes, for the name and the hex code. A third box is never drawn: it has the keyboard while a button of the popup does, so nothing is typed in the chat behind. The three are made once per window and used again, because a box is never freed.
- **Focus**: `Window::focus` `+0xaa1305c` `(window, &id, app)` reads 8 bytes of the handle and stores them at window+0x4348 [V]. A box's id is at its `RichTextState`+0x120 [V, `+0xa12e194`]. The popup compares the two to know which box is in use, saves the id from before, and gives it back on closing.
- **Keys**: an AppKit monitor while the popup is open. Enter in the name saves. Escape closes the picker first, then the popup. Tab goes through everything, with a ring. The text boxes get letters, arrows, Backspace and Command with A, C, V, X, Z, Left, Right or Backspace. The rest is swallowed, so Discord's shortcuts don't run behind. While an input method is composing, every key passes.
- **Picker**: a square (saturation across, value down), a hue bar and the hex box. A press gives its place (event +0 and +4) and the box's place and size (hitbox +8, four floats) [V, the hit test `+0xa9eea78`]. The size must be what Vinny drew, or the press is refused and logged. Drags come from the same monitor, as the distance from the press.
- **Gradients**: gpui's `Background`: tag 1, angle at +0x18, colours at +0x1c and +0x30 [V, its `Debug` `+0xab7ed28`]. The hue bar is six of them.
- **Guards**: five ranges, hashed at install; a test checks them on the frozen build. Nothing is hooked.

| Range | What | Used |
|---|---|---|
| `0xaa1305c..0xaa13210` | `Window::focus` | called |
| `0xa12e194..0xa12e1a4` | focuses a text box | relied on (+0x120) |
| `0xab7ed28..0xab7ee40` | `Debug` of a background | relied on (gradient) |
| `0xa9eea78..0xa9ef070` | the hit test | relied on (hitbox +8) |
| `0xa9d1998..0xa9d1b18` | cuts a box by its mask | relied on (place, then size) |

## Not as in Vencord
- **Enter with an empty name does nothing.** Vencord's button is disabled then, but its form would still save on Enter.
- No eye dropper and no Default button, as asked.
- The hex box takes six digits, with or without `#`; three-digit codes are not taken. A half-typed code leaves the colour as it was.
- The disabled button is the normal one at half opacity [G]: Discord's own disabled look wasn't found.
- The button fills the card's width [G].
- The custom button is 66 px wide [G]. The other sizes are Discord's: swatches 20 px, 10 apart, radius 8 [V, `+0x98e1a40`]; the picker's square 150 tall, hue bar 8 with a 16 px knob [V, `+0x9c5bb40`].
- A click beside the open picker closes only the picker [G].
- If the category's colour is one of the swatches, the swatch has the check mark; else the custom button has it.

## To check on screen
1. It opens with the caret in the name, and the name filled in. Typing, selecting, pasting and Command-Z work. **Command-Z may bring back the text of the popup's last use**, since the boxes are used again.
2. The button follows the name: empty it, and it goes pale and does nothing.
3. The picker lies over the swatches and the button, and its presses don't reach what is under it.
4. Pressing and dragging in the square and the hue bar follow the mouse, also outside the box and after letting go. The log line "a press in the picker wasn't where Vinny looks" means the hitbox isn't as read.
5. The gradients look right: white top left, the hue top right, black at the bottom; no seams in the hue bar.
6. Typing a hex code changes the colour at once; choosing a swatch changes the hex code.
7. Tab, Shift-Tab, Space, Enter and Escape, with the ring; Enter in an input method's word doesn't save.
8. After closing, the chat box has the keyboard again if it had it before.
9. In a low window the picker stays inside. The card itself is about 330 px tall and doesn't scroll.
10. Light theme, and turning PinDMs off while it is open.

## Edits needed elsewhere
**Applied 2026-12-24.** Not applied by the agent. Made against commit `4924308`; use `patch -p1`, not `git apply`: PinDMs' own new line in `ui.rs`' `press` is beside one of the hunks, which `patch` gets past. `Key::Edit` is new and changes one assertion in `overlay.rs`' tests: Command-V was `Key::Other`; the other dialogs still do nothing with it.
