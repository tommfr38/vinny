# AddAttachments

Port of Vencord's `addAttachments` (Lumap). Stable 2.0.102170. Code: `crates/loader/src/add_attachments.rs`, plugin `crates/vinny/src/plugins/add_attachments.rs`. No options, as in Vencord.
Tags: [V] read in the code, [L] seen live, [G] guess. What is [L] comes from one lldb probe on 2026-12-29 (`addattachments_p1.py`: edit, paste, Escape, paste). The plugin itself hasn't run in Discord yet. Every address is guarded by its hash.

## What it does
A button "Add Attachments" in the hover toolbar and in the edit box of your own message (plain or reply, no voice message, under 10 attachments), and files pasted while editing. The files are uploaded to places Discord makes, then one PATCH adds them to the message.

## Discord's side
- **Hover toolbar:** as QuickMention's and HideMedia's, through `hover_bar.rs`. Icon `CirclePlus`, number 0x7e [V]: what Vencord calls `UploadIcon` is a plus in a circle.
- **Edit box:** `+0x6777c70` builds it (element ids "edit-emoji", "edit-cancel", "edit-save"), called by the closures `+0x3d6d44c` and `+0x3d70f74` [V]. It hands its parts to **`+0x39bc884` (props) -> element** (x8), reached only through the constant at `+0x19f55868` [V]. Props `+0xf0`: the editor's weak handle; `+0x120..0x140`: the emoji button as an element, which the function moves out [V]. Vinny replaces it with a row: its own button, then Discord's.
- **Which message the box is for:** its editor (props `+0xf0`) is the one the chat pane's state names at `+0x1cb8`, beside the edited message at `+0x1cb0` [L]. The box is **not** built inside its row's draw (`+0x39491c4`) [L], so the row being drawn says nothing: Vinny looks through the rows drawn so far for the one whose chat edits its message with this very editor. No match, no button: the message box and any other box never have one.
- **Paste:** the text boxes' Paste action ends in **`+0xa12acec` (text box, cx)**, called by five kinds of editor, and the chat pane's in **`+0x3c955e4` (pane, cx)** [V]. Both read the clipboard themselves and return nothing, so not calling them swallows the paste. In the edit box the first runs, and its cx names the edit box's editor [L]; in the message box the second, with the pane that shows the channel [L]. None of the pane's own functions is among the frames of the first, so the pane can be looked up there [G]. One key press counts once.
- **Largest file:** `+0xbb3fe78 (&Client, channel) -> bytes`, what Discord's own size check uses [V]. It takes the cache's lock, so it is called on a thread of Vinny's.
- **Requests:** `expression_requests::send_json`, Discord's own client, new: nested JSON. serde_json's `Value` is 0x48 bytes. First word: `0x8000…02` a number (`[8]` 0, `[0x10]` the value; writer `+0x882f270`), `…03` a text, `…04` an array (capacity, pointer, length at `+8`; dropped by `+0xe9e4f0c`, steps of 0x48), else an object [V]. ExpressionManager's requests now go through the same builder.

## The order of things
1. The message is read from Discord's cache; count and size are checked.
2. `POST /channels/{c}/attachments`, then a PUT per file (https only, no redirects).
3. The message is read again. Its attachments without those MessageLogger only still shows, then the new ones, go into one `PATCH /channels/{c}/messages/{m}`.
Any failure before 3 ends it: the message isn't touched. Nothing is tried again.

## Differences from Vencord
- An upload that fails stops everything, with "An upload failed, so the message wasn't changed." Vencord doesn't look at the PUT's answer. Other failures get a toast too; Vencord shows none.
- Files over your limit are refused before the upload, in Discord's words: "Your files are too powerful. Max file size is …, please." The limit for all files together (500 MB or 1 GB) is left to Discord's server.
- One lot at a time per message ("Files are still being added to this message."), as two would drop each other's files.
- Existing attachments are named by id, file name, title and description, not with every field Discord sent.
- `is_clip: false` isn't sent; files go up as `application/octet-stream`.
- Count, type and author are checked again when the files are chosen and before the PATCH.
- Pasting: a picture that comes with text (a copied table) is pasted as text. A paste goes to the edited message from any text box of that chat, as in Vencord; with two chats open and a message edited in each, only from the edit box itself.
- FakeNitro's Drive upload isn't used for files over the limit.
- The toasts have no icons or colours.

## To check on screen
1. Every other plugin off. Hover your own message: "Add Attachments", a plus in a circle.
2. Hover the alt's message, a "pinned a message" line, a voice message of yours: no such button.
3. Press it, pick one small file: "Uploading, this can take a while...", then "Attachment added successfully!"; the message has the file.
4. The same with two files on a message that has one with alt text: "Attachments added successfully!"; three files, the alt text is still there.
5. Press it, then Cancel in the file window: nothing happens; the button works again.
6. A reply of yours, and a message in the DM with the alt: the button is there and works.
7. A message with 9 files: pick two: "You can only add 1 more attachment to this message."; nothing is added.
8. A message with 10 files: no button in the toolbar or the edit box.
9. In the test server take Send Messages from the alt, hover the alt's own older message as the alt: no toolbar button; in its edit box the button is there.
10. Edit your message: the button is left of the emoji button, with its tooltip; emoji, "escape to cancel" and Enter still work.
11. Press it there and add a file: it appears; the text being edited is still there.
12. Copy a file in Finder, Cmd+V in the edit box: it is added to that message, not to the message box.
13. Take a screenshot to the clipboard, Cmd+V in the edit box: added as image.png.
14. Copy plain text, Cmd+V in the edit box: pasted as text.
15. Not editing, Cmd+V with a file in the message box: it goes to the message box's tray, as always.
16. While editing, Cmd+V with a file in the message box: it is added to the edited message (Vencord's way).
17. Edit a message, switch to another channel, paste a file into its message box: it goes to the tray there.
18. Make a file over the limit (`mkfile 600m big`) and pick it: "Your files are too powerful. Max file size is …, please."; nothing is added.
19. Pick a file of some 100 MB, switch Wi-Fi off while it uploads: "An upload failed, so the message wasn't changed."; the message is as before.
20. While a large file uploads, remove another file from the message with Discord's "Remove Attachment": it stays removed after the new one is there.
21. While a large file uploads, press the button on the same message and pick a file: "Files are still being added to this message."
22. While a large file uploads, delete the message: a toast says it can't be changed; nothing comes back.
23. MessageLogger on: remove a file (it stays, drawn as deleted), then add one: the removed one isn't back for the alt.
24. FakeNitro on: edit a message with a fake emoji, add a file, press Enter: emoji and file are both right.
25. ExpressionManager on: rename an emoji of the test server: works as before (its requests were touched).
26. Plugin off: no button in the toolbar or the edit box; Cmd+V with a file while editing does what Discord does.
Log lines: "AddAttachments: the button is in the edit box", "… file(s) pasted while editing", "… file(s) added to …", "an upload failed (…)".

**Seen on screen 2026-12-29:** 1, 3 to 8, 10 to 18, 20 to 23 and 26 (23 on the sender's side only: the removed file wasn't in the request), except the alt text of 4. The upload limit is the account's: with Nitro 600 MB went through, without it a file over 20 MB was refused.
**Not tried:** the alt text (4), a channel without Send Messages (9), Wi-Fi off during an upload (19), and FakeNitro and ExpressionManager together with it (24, 25). Of 2, only a call line and somebody else's message were looked at.
