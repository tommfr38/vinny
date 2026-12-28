# BetterUploadButton

Port of Vencord's: a click on the message box's "+" opens the file chooser, a right click its menu. `crates/loader/src/better_upload_button.rs`, stable 2.0.102170.

## The "+"
- [L] A click runs gpui's click (`+0xaaec51c`), the button's listener (`+0x38ba6b4` → `+0x3ac0a08` → `+0x3ac3754` → `+0x3ac43b0` → `+0x3ac561c`, none of which looks at the event), then `+0x3b73b90 (closure, view, window, cx)`. A right click reaches nothing.
- [V] That calls `+0x3c90178 (view, kind, window, cx)`: with a channel you can write in, kind 2 calls the file chooser (`+0x70` of the table `+0x3acf264` gives), any other the menu (`+0x58` of `+0x3acef88`'s).
- [V] The composer (`+0x3c98880`) builds the button (0x6f8 bytes), gives it the click with `+0x37a23ec` (one caller; an `Rc<dyn Fn>` at `+0x6b0`) and puts it into a box with `+0x91d2c94 (&div, &button) -> div`.
- [V] The menu (`+0x3c8efa0`) lists "Upload a File" only if `+0x7c1b234(store, channel)` byte +0x10 is set.
- **Wrong before:** `+0x3ad3b48`, `+0x3b4cb8c` and `+0x3ad5568` are the TEXT FIELD's press, release and "released outside", not the "+". Hooked, a click into the text opened the file chooser. Found with lldb on the running app.

## Vinny
- Click: kind 2 where the menu would list "Upload a File", else Discord's own.
- Right press: the button goes into a plain box of Vinny's with a mouse-down listener (`press.rs`), which runs the button's own click with Discord's kind. The listener holds a count of the click's `Rc` and gives it back when the box is dropped.
- Where you can't upload, a click opens the menu, as with the plugin off. Vencord disables both there.

Seen on screen 2026-12-28: click, chooser, a file sent; right click, the menu; a click into the text, nothing; pressed on the "+" and let go elsewhere, nothing; off, the menu on a click and nothing on a right click. Not seen: a channel where you can't upload.
