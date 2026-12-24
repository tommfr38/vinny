# Easy Ports: Look

ColorSighted, NoTypingAnimation and AlwaysExpandRoles on stable 2.0.101989. Offsets from the image base.
[V] = read in the code, [G] = a guess. Seen on screen 2026-12-24; results and what wasn't seen: [[Easy Ports]].
Modules: `status_shapes.rs`, `typing_dots.rs`, `expand_roles.rs` in `crates/loader/src`. Each has `set(on)` and `install(m, slide)`; off is Discord's own code path with Discord's own arguments.

## ColorSighted (`status_shapes.rs`)

Vencord: the idle, do not disturb, streaming and offline masks become the online one. The phone and VR masks are not in its list. Its animated status is told "online" too.

Discord [V]: statuses are 0 online, 1 idle, 2 do not disturb, 3 offline, 4 streaming, 0xff none. Colour and shape are chosen separately.

| What | Where | Hook |
|---|---|---|
| The shape: w0 status, w1 phone, s0 size, x8 result | `+0xa1199e4` | status 1 to 4 becomes 0 and the phone 0 |
| The numbers for the change between two shapes: x0 out, w1 size, w2 status, w3 phone, w4 typing | `+0xa0cae5c` | the same |
| gpui's `Window::paint_svg`: x2 name, x3 data, the App on the stack | `+0xaa07998` | `mana/status-{idle,dnd,offline,streaming}.svg` becomes `mana/status-online.svg` |

- `+0xa118fec` picks by kind (plain, phone, VR, typing) and goes through `+0xa1199e4` for plain and phone.
- The pictures are used by the profile's status picker, the account popout, the status menu, the newer avatars (`+0x98e6dc0`) and the offline heading in the friends list.
- `paint_svg` owns the name it gets. The hook writes the new one in its place and gives up the old one, freeing it with `+0x4995a90` when it was the last use (the streaming name is too long to be kept inside the string).
- The phone only ever shows for somebody online, in Discord too.

Differences from Vencord:
- Changing status goes from disc to disc. Vencord's starts from the old shape.
- The offline picture in the friends list's heading [G: which heading] is a disc too.
- [G] `mana/status-online.svg` is a full disc of the same box. The pictures are packed in the binary, so this was not read. The newer avatars draw online as a plain round box.

To check on screen: the member list of a server with idle, do not disturb and offline people; the user panel; the status picker and the status menu (open, don't choose); a profile popout. Switch the plugin off and see the moon come back without a click.

## NoTypingAnimation (`typing_dots.rs`)

Vencord: the dots component always gets `focused: false`.

Discord [V]:
- The dots: `+0xa2041e4` (avatars), `+0x99ff418` (everything else: "is typing", channel tabs, forum cards), `+0x40109f4` (a call's chat button).
- All use the same settings: 1.2 s a round, 2.4 s with reduced motion, a frame every 25 ms, curve `+0xa1d7888`. There are three copies in the constants (`+0x19f96fb8`, `+0x1a3b0190`, `+0x1a3e8050`).
- `+0xa04f7c0(id, settings, window, app)` runs the first two, `+0x7fecb88` the last. A round of no length means "not running" at once: the id is freed, no frame is asked for.
- Not running, the dots ask `+0xa6e182c` (`mana-foundation/src/window_state.rs`) and a global switch. If yes they are drawn at rest: 32 % opaque, avatars' at 80 % size, the others at their own rest size. Otherwise solid. [G] that this state is the window's focus.

Hook: `+0xa04f7c0` gets settings of all zeros when it was asked with the dots' (compared by lengths and curve). Three instructions change while on, and go back when off: `+0x99ff568` and `+0xa20431c` so that the answer about the window is always "yes", `+0x4010c24` so that the call button's animation is "not running".

Result: every kind looks as Discord draws it when it stops. A forum card's and the call button's dots have no rest look in Discord: they are solid. No frames are asked for by the dots.

Differences from Vencord and open:
- [G] That the web's dots look the same without focus was not compared.
- Custom typing indicators (Nitro, `features_ui/typing_users.rs`) are not dots and keep moving.

To check on screen: have a second account type in a DM. Look at the text above the box, the DM list's avatar and the member list, with the window in front. Turning the plugin off while somebody types must start the dots again.

## AlwaysExpandRoles (`expand_roles.rs`)

Vencord: the popout's `useState(false)` for "expanded" becomes `true`. Its second change keeps the measuring going, because otherwise **the button to collapse would never appear**. So in Vencord the list starts expanded and can still be collapsed; the button is not removed.

Discord [V]:
- The popout's view keeps "expanded" at `+0x2c35`, false when made (`+0xcd3084`), flipped by the button (`+0xc4e624`).
- Read by the body `+0xcc59e8` (at `+0xcc5fb4`, `+0xcc5ff0`), which hands it to `+0x7565b6c` (x0 widths, x1 count, x2 fitting, w3 expanded, s0 height, 40 bytes through x8) and, by way of `+0xcc4280` and `+0x73cc384`, to the button `+0x73cb864` (x0 hidden, w1 expanded, w2, x3 theme). Each has one caller.
- Read by the click `+0xc680e8`, only to name it `EXPAND_ROLES` or `COLLAPSE_ROLES` in Discord's statistics.
- How many roles don't fit is always counted, and there is no button when all fit.
- The full profile and bots' application roles pass 2, "no button": always all of them.

Hook: there is no free register holding 1 where the false is written, and the function that does it takes stack arguments. So the readers are turned round instead: both functions get the opposite, and `cmp w21, #0` at `+0xc68384` is `#1` while on. A new popout's false then means expanded. The click itself is untouched.

Differences: none known. A popout that is open while the plugin is switched flips; the settings close it, so nothing is drawn afresh.

To check on screen: a member with more than two rows of roles, in a server. The popout opens with all of them and "Collapse Roles"; clicking gives "+N"; closing and opening it again expands it. The popout must grow with the list and scroll if it is too tall.
