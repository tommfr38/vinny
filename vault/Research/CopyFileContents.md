# CopyFileContents

Stable 2.0.102170. [V] read in the binary, [G] a guess.

Code: `crates/loader/src/copy_file_contents.rs`, `crates/vinny/src/plugins/copy_file_contents.rs`, one line in `hover_bar.rs`.

- Phoenix's preview has no copy button (only the language and "More") [V].
- `+0x678700c` builds the chat's text preview and returns one box; its only caller of the card is `+0x655df04` [V]. x0 = message, x1 = the attachment (place or id: both are handled) [G], x4 = state: word 0 == 1 means word 1 is the bytes left (`+0x654eae4`) [V].
- The box gets a row with a button. Its click message is a real `MessagesMsg` (vtable `+0x1a28c2a8`, variant `0x87`, strings of Vinny's), known by its address in `hover_bar.rs`'s delivers. No foreign message type reaches Discord.
- The file is fetched whole (Discord's two file hosts, 16 MiB at most) and copied; a toast says so.

## Differences from Vencord

- Only the preview in the chat, not the opened view.
- The button is on its own row under the preview, not in its footer.
- The icon stays the copy icon: "Copied!" is in the tooltip and a toast; too large is the icon dimmed, not a crossed circle.

Not seen on screen: all of it. A click may also reach the preview under the button [G].
