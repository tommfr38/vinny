# Name Plugins

Eight plugins that add to names, built 2026-12-25 for Discord stable 2.0.102170. **Status: built, tests pass, installed, seven seen working on screen the same evening.** They are off for the owner.

Four agents built them, each in its own copy of the repo; two more reviewed them; the main session merged, fixed and tested on screen.

| Part | Plugins | Note |
|---|---|---|
| Names and timeouts | ShowMeYourName, ShowTimeoutDuration | [[Name Plugins - Names]] |
| Around a chat name | UserMessagesPronouns, MessageLatency | [[Name Plugins - Chat]] |
| Member and DM rows, profiles | PlatformIndicators, AccountAge, ForceOwnerCrown | [[Name Plugins - Rows]] |
| Channel list | TypingIndicator | [[Name Plugins - Typing]] |

## Not seen
> Not seen by Claude. Seen by the owner (said 2026-12-27).

- **ForceOwnerCrown adding a crown.** In the test server and in groups Discord draws the crown itself, with the plugin on or off. It needs a server where Discord hides it.
- **TypingIndicator with somebody else typing.** A test build that counts one's own typing showed everything; the installed one skips one's own. An account in the background gets no typing events, so two accounts in one client can't show it. Also not seen: more than one person, muted channels, ignored and blocked people, a press on a picture, threads.
- ShowMeYourName: `friendNicknames`, streamer mode, a long name in a narrow window.
- PlatformIndicators: web, console and VR pictures, a large busy server.
- MessageLatency: the coloured levels, clocks that are ahead, old Android clients (unit tests only).
- UserMessagesPronouns: its options.
- ShowHiddenChannels' eye together with TypingIndicator's new child in every row.

## Seen on screen (2026-12-25)
- **ShowMeYourName:** all four modes, display names, replies on and off, normal and compact layout, a click on the name opens the profile, a deleted message's name is red.
- **ShowTimeoutDuration:** beside the icon and in the tooltip, counting down, gone when the timeout ends.
- **UserMessagesPronouns, MessageLatency:** both layouts, tooltips; `latency` 0, milliseconds, `ignoreSelf`.
- **PlatformIndicators, AccountAge:** member list, group, DM list, chat, profile popout, side and full profile; ages turn yellow; every switch while the list is open.
- **TypingIndicator** (test build, see above): the open channel and another one, picture and dots, dots only, the tooltip, gone after 10 seconds.
- All eight off and on again while Discord runs. No crash. With all on, Vinny's hooks are in 0.2 % of the main thread's samples when idle and under 1 % while scrolling.

## Found on screen, not by tests
- The second name lay under the first, then over the badges. A name's box flows like text, so the second name now goes into the line behind it.
- Discord keeps finished rows of the member list and the channel list. A window refresh doesn't make them again: [[Name Plugins - Rows]], [[Name Plugins - Typing]].
- The timeout tooltip said "to": a list of two styled parts was read as a text of length 2.
- The countdown lay over its icon, badges sat too low, and in compact mode the pronouns came between the two names.
