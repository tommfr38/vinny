# CopyFileContents

Stable 2.0.102170. [V] read in the binary, [G] a guess.

Code: `crates/loader/src/copy_file_contents.rs`, `crates/vinny/src/plugins/copy_file_contents.rs`, one line in `hover_bar.rs`.

- Phoenix's preview and opened view have no copy button [V].

## In the chat

- `+0x678700c` builds the text preview and returns one box; it calls the card `+0x655df04` once [V]. x0 = message, x1 = the second half of the key Discord looks the attachment's state up with (`+0x65c01b0`, `+0x65c03ac`) [V]; whether that is its place or its id wasn't read, both are handled. x4 = state: word 0 == 1 means word 1 is the bytes left (`+0x654eae4`) [V].
- `+0x66993cc` `(footer box, &context) -> box` adds the footer's `<>` button, called only by the card [V]. Vinny adds its button to the box just before, so it sits right before `<>`.
- The click message is a real `MessagesMsg` (vtable `+0x1a28c2a8`, variant `0x87`, strings of Vinny's), known by its address in `hover_bar.rs`'s delivers. `0x87` is built only by the file card (`+0x7f63060`), among the callers of the boxer `+0x7f46ae8` [V].
- The file is fetched whole (Discord's two file hosts, 16 MiB at most).

## In the opened view

- `+0x678afcc` builds it; x0 = the view. view+0x100 is the loaded file: text ptr +0x18, len +0x20, bytes left +0x28 [V].
- At `+0x678bb48`, after the footer's spacer, x0 is the footer box [V]. A probe there adds the button before the language picker.
- The click is taken in a box's release listener `+0x9c0b980` `(&data, &event, phase, window, app)`, message at data+0x80, so the view never sees a foreign message. That data+0x80 is the box's message is [G]; if wrong, the button does nothing.
- The text is copied from the view at the click.

## Differences from Vencord

- The icon stays the copy icon: "Copied!" is in the tooltip and a toast; too large is the icon dimmed, not a crossed circle.

Seen on screen: copying and the tooltips in the chat. Not seen: the button's place in the footer, the opened view.
