# Show Hidden Channels

Port of Vencord's ShowHiddenChannels, started 2026-12-24. Discord stable 2.0.101989. **Works**, seen on screen the same day; what is still open is under "Not seen".

## What is possible
Discord no longer sends the names of channels you can't view. They arrive as `___hidden___` with flag `1 << 17` (obfuscated), and only id, type, position and parent are real. In the owner's cache: 4148 nameless, 6 unexplained exceptions with a name. The owner knows this and wants the nameless version (2026-12-24). Vinny never shows a hidden channel's content.

## What Vencord does [V] (source read 2026-12-24)
- `channelFilter`: All hidden channels (default); Only voice and stage channels; Only voice and stage channels with users connected.
- `showMode`: Plain style with Lock Icon instead (default); Muted style with hidden eye icon on the right.
- A hidden channel is listed in its real place, as "No Access". It isn't private, isn't a static route, and lacks View Channel. "Locked" also covers voice channels you can see but not connect to: those only get the locked page.
- No invite, edit or open-chat button on a hidden row. No unread state, not in the unreads box, not reached by the previous/next (unread) channel keys.
- A click on a hidden voice channel opens the locked page and never connects; no "switch voice channel?" question. The page isn't shown for the voice channel you are in (someone can move you there).
- No message fetch for hidden channels. The page has no header buttons, search, sidebar or chat box.
- Mentions of hidden channels open them; the message bar's `#` autocomplete lists them (by the filter).
- Voice users in hidden channels show under the row, in the server's tooltip and in Active Now.
- The locked page: logo, title "Hidden|Locked <type> channel" (the real name if it isn't obfuscated), "You don't have access, so Discord hides its name and contents.", for voice "Connected - N" with avatar and name (click: profile) or "Nobody is connected right now.", then "Details": Category ("None", "Hidden Category Name" or its name) and Created (tooltip with the full date), and more only if the channel isn't obfuscated.
- The settings page starts with a red card, "Limited Functionality".

## How Vinny does it
Notes: [[Show Hidden Channels - List]], [[Show Hidden Channels - Page]], [[Show Hidden Channels - Data]]. Code: `hidden_channels.rs` (list, icon, eye, keys, other places), `hidden_page.rs` (page, history), `show_hidden_channels.rs` in the core (settings, filter, texts).

- **List:** while Discord builds a server's list, hidden channels count as viewable. Kept lists are skipped then, so none ever holds a hidden row.
- **The eye:** a voice row is a gpui element and is wrapped. A text row is one of Discord's own nodes and gets a child that draws itself.
- **Page:** Discord's own path for a channel behind a paid role, with Vinny's page and header in place of the chat. The client never selects the channel, so no messages are asked for and no call starts.
- **`#` list:** the message bar asks `+0xe15f760` (view and connect), not `+0xe173b14`. Both are answered inside `+0xc6ae440`. Discord's search never gets there: it calls `+0xc6a97a0` with mode 0 (people), and only mode 1 suggests channels this way.

## Tests (2026-12-24)
Seen with only ShowHiddenChannels on, unless it says otherwise:
- text, forum, announcement and voice rows, in both show modes; the eye's tooltip; scrolling the whole list up and down;
- the page for text, forum and voice: category, date, "Connected - N" with pictures and names, a click on a person opens their profile, "Nobody is connected right now.";
- Back and Forward onto the page, and a click on a mention of a hidden channel;
- the previous and next channel keys skip hidden channels;
- people in a hidden voice channel under its row and in the server's tooltip;
- the red card and both settings; the filter "voice with users";
- switching the plugin off with the page open;
- with the owner's 15 other plugins on: the list, the page, Back, the `#` list in the message bar, and Discord's search (`in:`), which suggests no hidden channels.

Active Now with a friend in a hidden voice channel, a voice channel that can be seen but not joined, being moved into a hidden one: tested by the owner (said 2026-12-25).

### Not seen
> Not seen by Claude. Seen by the owner (said 2026-12-27).

- The previous and next **unread** keys. They go through the same function as the plain ones.
- Whether new messages in the channel you came from are marked read while the page is open.

## Differences from Vencord
- A lock icon on the page instead of Vencord's logo picture.
- The badge for paid channels and their tiers are left to Discord's own page. A channel's topic isn't shown.
- Vencord needs a restart to switch the plugin on or off. Vinny doesn't, but after switching off, the open list and page stay until Discord's next event in that server or the next click (within 15 seconds in a busy server).
- After a restart Discord opens Friends, also without Vinny, and a server reopens on the last channel you could view, not on a locked page.

## Oddities that are not Vinny's
- In a server with many hidden channels, `#no` lists mostly "No Access", and a hidden category reads `___hidden___` there: that is the name Discord sends.

## Bugs found by testing, fixed
- Three crashes from the eye on text rows ([[Show Hidden Channels - List]], corrections).
- A crash from freeing the list of voice users the wrong way.
- A crash at the first letter typed in Discord's search. `inline::around` can't carry arguments on the stack, and the search function `+0xb22fe60` takes two. The hook wasn't needed and is gone; the frozen-build check now refuses such a function.
- The keys stopped at hidden channels; the `#` list had none; links to hidden channels were refused; switching off with the page open showed an empty chat.
