# AccountPanelServerProfile

Stable 2.0.102170. **Not ported.** The left click is found; the right click is not.

## Found (static)
- [V] `UserPanelView::update` is `+0x72ae2d0 (view, &msg, window, cx)`, called from `+0x71b4ab0` and `+0x72ab060`. The message's first word is its kind (kinds from 16 on are jumped by the table at `+0x13535b12`).
- [V] Kind 24 opens or closes the account popout: the view's popout is at `view+0x3e0` (first word 0: closed), the message holds the button's four floats at `msg+4`, and opening goes `+0x72c6d78` to `AccountPopoutView::new` (`+0x73feeac`).
- [V] The panel's account box is built by `+0x72b0ecc` (hosted boxes); its handlers are built in `discord-desktop-workspace/.../user_panel.rs` (`+0x7242598`).
- [V] Opening a server profile is already there: `who_reacted::open_profile`.

So the left click is one hook on `+0x72ae2d0`: kind 24, popout closed, plugin prioritizing, in a server: open the server profile instead.

## Missing
The right click. Hosted boxes only send left clicks, and the gpui listener on the account button was not found. Without the menu a prioritized left click would leave no way to the account popout, so the left half is not shipped alone.

Next: with lldb, break at `+0x72ae2d0` on a left click and read the caller of the listener that sends kind 24; its element takes the right click.

Seen on screen: not yet.
