# BetterUploadButton

Stable 2.0.102170. Loader: `better_upload_button.rs`.

## What Discord's "+" does (read statically, not clicked)
- [V] The composer (`+0x3c98880`) wraps the "+" in a popover trigger (`+0x3c91158` → `+0x3ad3efc`, four mouse listeners). The element has no click listener, nothing on that path reads a click count, and only the left button opens the menu (`+0x3ad5568`, button byte: 2 left, 3 right).
- [G] So Phoenix has no double click and no right click on it. Vencord's description of Discord (double click: file chooser) is the web client's. Not tried on screen.
- [V] "Upload a File" (`+0x3b5452c`) calls `+0x70` of the table `+0x3acf264` gives, `(view, window, cx)`, then `+0x3bee4ac(view, cx)`. The menu (`+0x3c8efa0`) lists it only with a channel and `+0x7c1b234(store, channel)` byte +0x10 set.

## Vinny
- Left release over the "+": the chooser, no menu. Right press and release: told to Discord as left, so the menu opens. Control-click is a right click in gpui.
- No permission or no chooser: left click opens the menu, as with the plugin off. Vencord disables both handlers in a disabled box instead.

## To check
- [G] The chooser opens from a left click; uploading from it works.
- [G] A press on the "+" then release outside, and keyboard activation, keep Discord's behaviour.
- [G] A right click on the "+" doesn't also open a menu of the message box.

Seen on screen: not yet.
