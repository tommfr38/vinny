# ShowHiddenThings

Stable 2.0.102170. [V] read in the binary, [L] seen live, [G] a guess. 

Code: `crates/loader/src/show_hidden_things.rs`, `crates/vinny/src/plugins/show_hidden_things.rs`. The current Vencord source has exactly three options, all on by default: `showTimeouts`, `showInvitesPaused`, `showModView`. All three are ported. Permissions themselves are never changed.

## Timeouts in chat

- `+0xe16b468` `(cache, server, user) -> (bool, until)`: timed out, and you may time that person out (Moderate Members, `+0xe1a3384`) [V]. Only the two chat row functions ask it (`+0x67536d0`, `+0x677574c`) [V].
- While on, a "no" is asked again from `+0xe1a4600`, which only looks at the time [V].
- The icon itself is `+0x6776d04`, which ShowTimeoutDuration hooks further down the same path. The two share nothing and work alone or together [V].

## Invites paused

- `+0xa91d868` `(cache, &server, context) -> bool`: Manage Server, and invites are paused (`+0xde99a18`) [V]. It feeds the server list's tooltip and badge only [V].
- After a "no", Vinny looks at `+0xe5b5194` (the `INVITES_DISABLED` feature, or paused until a time), with the server's record from the cache table at `+0xbde8` [V]. Invite cards and settings ask that function themselves and don't change.
- The server list keeps each server's answer until Discord updates that server, so drawing the windows again doesn't change it [L]. Discord's own way to have an answer asked for again is `+0xe214cd8` `(context, when)`; the same function uses it for the end of a pause [V]. Vinny uses it, for a paused server you can't manage only: asked again every second, so the switch shows within about a second [G]. This also runs while the plugin is off, with Discord's own answer; an unchanged answer should draw nothing [G].

## Mod View

- Phoenix has it. `+0xa8f6ec4` `(cache, server) -> bool`: any of Kick, Ban, Administrator, Manage Server, Manage Nicknames, Manage Roles, Moderate Members [V].
- While on, five of its callers get "yes", known by the address the call returns to: the user menu's "Open in Mod View" (`+0x73d24a0`), the profile menu's (`+0xcf6cb4`), opening it (`+0x3c30fd4`, `+0x3bb8bd4`), drawing the panel, which else closes itself (`+0x7028f80`) [V].
- Kick, ban, time out and roles each have their own permission check, in the menu and in the panel (`+0xa7ae4c4`), so none of them is offered [V].

### What opening it requests

`+0x35c9e10` starts all of these [V]:

| Request | For someone without rights |
| --- | --- |
| member record over the gateway (`+0xbc105c8`), if unknown | allowed, as for any profile |
| `GET /users/{id}/profile` | allowed, as for any profile |
| `/guilds/{id}/messages/search/tabs` | allowed, the normal search |
| `GET /guilds/{id}/audit-logs` (`+0xcfcfe9c`) | **not allowed**, and Phoenix sends it without checking |

Vinny holds the audit log request back where only this plugin opened Mod View and the account lacks View Audit Log. Mod View then gets a finished future with an empty log: eight empty lists, 0xc0 bytes, the same value `+0x35ca808` writes when it starts the log anew [V]. With real moderator rights nothing is held back.

## Differences from Vencord

- Vencord changes the web's permission test everywhere. Here only Mod View's five places change. The Members page, the raid notice and server settings stay as they are.
- The audit log is empty instead of asked for. What the web client does there wasn't checked [G].
- Vencord also lets you open Mod View on yourself. Phoenix's menu seems not to exclude you [G].
- Vencord also repairs the highest role shown in the panel, which the web takes from moderator data. Where Phoenix takes it from wasn't traced [G].
- No restart needed.

## To check on screen

A = the account that owns the test server, B = the second account without rights. All on B unless it says A.

1. On A, time out B for 60 seconds after B wrote a message; look at that message on B: the timeout icon is there. Plugin off: no icon on B.
2. The same with ShowTimeoutDuration on too: icon and countdown. Each of the two alone: only its own effect (ShowTimeoutDuration alone shows nothing on B).
3. When the 60 seconds are over: the icon goes by itself.
4. On A, server settings, Invites, Pause Invites; on B hover the server's icon: "Invites paused for this server". Option off, no restart: badge and line are gone after about a second. On again: both are back. Resume invites on A: the line goes.
5. Right-click A's name in the member list: "Open in Mod View" is there, and no Kick, Ban or Timeout. Option off: the entry is gone.
6. Click it: the panel opens and stays open, with roles and dates, an empty moderator log, no loading circle that never ends, no error, no moderator buttons.
7. Open A's profile, its "..." menu: "Open in Mod View" is there and opens the panel.
8. Panel open, switch the option off: the panel closes.
9. Right-click yourself: is "Open in Mod View" there, and does it open? (settles a guess)
10. The panel's highest role for a member with a role: the right one. (settles a guess)
11. The channel list on B has no new Members entry beyond what it had with the plugin off.
12. On A, plugin on: Mod View on B shows the real audit log entries (the timeout from step 1).

Seen on screen 2026-12-28/29, both accounts: the timeout icon alone, with ShowTimeoutDuration, the duration alone and neither; it goes when the timeout ends. The paused invites line and badge, following the switch live (a tooltip already open keeps its text until the mouse comes back). Mod View for a member, yourself and a bot with the right role, an empty audit log without the rights and the real one with them, kick, ban and timeout greyed out, and the panel closing with the option.

Different from step 7: a profile's "..." menu has no Mod View on Phoenix, not even for the server's owner. The entry is in the member's right-click menu.

While a server with paused invites that you can't manage is on screen, it is looked up once a second, also with the plugin off.
