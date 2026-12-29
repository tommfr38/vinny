# Vencord parity

Every one of Vencord's 168 plugins (from github.com/Vendicated/Vencord `src/plugins`, Dec 2026) and where it stands in Vinny.

> **As of 2026-12-29:** 132 ported, all of them run on Vinny's own hooks. `vinny plugins` lists them; how they reach Discord: [[Handoff Plugins]]. (Vinny's 133rd plugin, AccountAge, isn't Vencord's; it runs too.)

## Feature audit: the plugins on Vinny's own hooks (2026-12-18)

Each was compared with Vencord's source (`src/plugins/<name>`, fetched 2026-12-18). For all eleven: every setting key and default, and the list of patches, flux handlers, commands, menus and buttons. Read in full: BetterSessions, RelationshipNotifier, SilentTyping, GameActivityToggle, TextReplace, SendTimestamps' send hook, Unindent, ClearURLs' hooks, and every MessageLogger patch. FakeNitro: its settings and the comments on its patches only. **Missing** = Vencord has it, Vinny doesn't. **Different** = both have it, but it behaves or reads differently. **Vinny only** = invented by the port. **Not checked** = Vencord has it, and whether Vinny does wasn't checked. Only TextReplace matches fully.

- **BetterSessions** (fixed 2026-12-18: Discord's real login list, a seen list kept on this computer, Vencord's "New session:\n{os} · {platform} · {location}" text, one list per account)
  - Done: Vinny reads Discord's login list (`/auth/sessions`, each login's `id_hash`) whenever Discord fetches it, through a probe on Phoenix's own reader (`auth_sessions.rs`). A login not seen before is told, whatever the background setting says (as Vencord's start-up check is). Logins gone are forgotten, as Vencord's are. The seen list is saved per account (`plugin-data/BetterSessions.json`, ids only). The title names the account when it isn't the one on screen.
  - Different: Vinny can't ask for the list itself, so the check runs when Discord fetches it (opening User Settings does), not at start and every `checkInterval` minutes. `checkInterval` isn't offered: nothing polls. Checked 2026-12-18: Discord's only fetch is started by the Account page itself (`MyAccountPage::load`, which hands an async block, vtable `0x18b17f58`, poll `+0x68e30c4`, to gpui's spawn at `+0x694d458`). The other reader (`bridge.rs:418`, `+0x68d37fc`) is an async block too. Starting it needs that page and its gpui context, which exist only while Settings is open; the other way would be building a Rust future by hand, which is fragile. An account's first list is where it starts; Vencord notifies every unsaved login the first time.
  - "Check for new sessions in the background" (off by default) also watches the gateway's live connections between reads: a device that reconnects can show as new there.
  - Missing: clicking the notification doesn't open Devices. The Devices page: rename a session, the "NEW" badge, the exact time on hover, platform icons. They need a hook on the settings page.
  - Vinny only: "Keep the notification until dismissed" (Vencord's are always permanent).
- **RelationshipNotifier** (fixed 2026-12-18)
  - Done: every Vencord setting but `notices` (`offlineRemovals`, `friends`, `friendRequestCancels`, `servers`, `groups`), Vencord's title "Relationship Notifier" and texts, offline removals (lists saved per account in `plugin-data/RelationshipNotifier.json`, compared at the next start), one state per signed-in account, and " · {account}" in the title when the removal is on an account not on screen.
  - Your own removals: Vinny watches Discord's own remove-friend, leave-server and leave-group requests (`own_removal.rs`) and stays quiet about them, as Vencord does. Leaving several groups at once (`/users/@me/channels/bulk-leave`, builder `+0xc3b8cb8`) is covered too, read from the code only.
  - Missing: `notices` (the warning bar at the top), the avatar or server icon in the notification, and opening the profile on click.
  - Vinny only: "Notification duration".
- **SilentTyping**
  - Missing: `contextMenu` (a toggle in the message box's right-click menu, default on), `showTypingIn` (channel IDs where typing is always shown), the `/silenttype` command.
  - Different: `showIcon` defaults to **on** in Vinny, **off** in Vencord.
- **GameActivityToggle**
  - Missing: `oldIcon`; right-click on the button for "Share Spotify Activity" (when exactly one Spotify account is connected). The tooltip ("Disable/Enable Game Activity") and the red "off" look are there.
  - Vinny only: "Is enabled" and "Show the controller button" settings (Vencord has no settings for these: the button is always there and is the setting). `location` is Vencord Toolbox only (N/A).
- **CustomRPC**
  - Missing: profiles (several saved presences, pick one), the live preview in settings, the patch that shows your own presence's buttons to you.
  - Not checked: whether the status comes back after a reconnect (Vencord sets it again on `START_SESSION`; Vinny sets it when the plugin starts).
  - Different: Vencord's Application ID is optional (it sends "0"); Vinny refuses without one. Vencord's on/off key is `enablePresence`; Vinny's is `enabled`.
- **MessageLogger**
  - Missing: `deleteStyle` (red text or overlay), `collapseDeleted` (with its "deleted messages" group), the edit-history window (click "(edited)"). Bulk deletes and messages loaded from history are kept since 2026-12-22.
  - Different: Ignore Channels doesn't match a thread's parent channel (already noted in the code).
  - Deleted media (2026-12-19, seen on screen): attachments, embed media, stickers and inline emoji gray, each in colour while hovered; no Remove on a deleted attachment, nor (2026-12-28) on the last one left of a message without text; Clear history drops kept attachments. Seen 2026-12-20: file cards (.zip) and text previews (.txt) stay in colour as in Vencord (the second `non-visual-` builder, where one still went gray, is gone in 2.0.102170; audio file cards by code [G]); the 150 ms ease-in-out fade measured on hover in and out (image and emoji) and on an edit removing an attachment; reactions go gray the moment a message is deleted (gpui window refresh, `window_refresh.rs`) and colour on hover; a second Remove Attachment keeps the first one's gray copy (Discord's own answer is now rewritten too, `inject.rs` stand-in); removing the last attachment and switching DMs keep it; jumbo emoji, reply preview (own and quoted), role icons in colour: all as Vencord. Voice messages (gray by code [V]) and a message deleted by the other account: seen by the owner (said 2026-12-27).
  - Not checked: a reply keeps showing the message it quotes after that one is deleted (Vencord stops `ReferencedMessageStore` dropping it); a deleted message's right-click menu loses its first section; `+:emoji:` reacts to the last message that isn't deleted; a deleted message's attachments are marked and can't be removed.
- **FakeNitro** (emoji and sticker parts)
  - Different: `transformStickers` (since 2026-12-19) leaves your own GIF stickers as GIFs (Vinny writes Discord's cached message, and "Remove Attachment" sends back what is left on it), a GIF sticker beside another attachment stays a GIF, and a GIF sticker stays a GIF until Phoenix's sticker store has that sticker (it fills when the sticker picker opens).
  - Missing (from its settings and patch comments): `enableStreamQualityBypass`, client themes, custom app icons, soundboard sounds, emoji use in the voice-call picker, subscription-locked emojis.
- **ClearURLs**
  - Fixed 2026-12-18: Vinny now ships the ClearURLs project's full rule list (`crates/vinny/data/clearurls/`, 206 providers, LGPL-3.0, the owner's yes). Vencord downloads it each start; Vinny's copy changes only with a Vinny update (steps in that folder's README).
  - Vinny only: "extra" parameters to strip.
- **SendTimestamps**
  - Done 2026-12-22: the message bar's calendar button and the Timestamp Picker ([[Research/SendTimestamps Calendar]]).
- **Unindent**
  - Missing: unindenting code blocks as they are drawn (received messages too).
- **TextReplace**: matches (both lists, the rule editor and tester, sends only, not in Vencord's rule-sharing channel).

The plugins that came after this audit (since 2026-12-22) have their differences in their own notes, linked in the table. The ported ones marked "doesn't run yet" weren't audited.

| Status | Count | Meaning |
|---|---|---|
| ⛔ N/A | 17 | can't exist on Phoenix (web/browser/DevTools/Electron), or Sunbird or Phoenix itself already provides it |
| ✅ Vinny | 132 | ported, in Vinny. All run |
| 🔒 Blocked | 17 | needs a hook Vinny doesn't have yet |
| 🔁 Own version | 2 | not ported; Vinny gets a simpler alternative of its own |
| 🟦 Sunbird | 0 | only Sunbird's catalog has it: **to port** (Vinny ships every feature itself, see D11) |
| 🟨 Next | 0 | possible with today's API, queued |

"100% of Vencord" is the goal. The ⛔ rows can't exist on a native client, and the 🔒 rows wait on hooks of Vinny's own ([[Decisions]] D12, D18). Notes in them that mention Sunbird, WIT or tweak ids are from 2026-12-12 and no longer the reason.

| Plugin | Status | What it does (Vencord) | Notes |
|---|---|---|---|
| accountPanelServerProfile | ✅ Vinny | Prioritize Server Profile when left clicking your account panel | ported, runs ([[Research/AccountPanelServerProfile]]) |
| addAttachments | ✅ Vinny | Allows you to add new attachments while editing messages | ported, runs, seen on screen 2026-12-29 ([[Research/AddAttachments]]) |
| alwaysAnimate | ✅ Vinny | Animates anything that can be animated | ported, runs ([[Research/AlwaysAnimate]]) |
| alwaysExpandRoles | ✅ Vinny | Always expands the role list in profile popouts | works natively since 2026-12-24, seen on screen; as in Vencord the button to collapse stays ([[Research/Easy Ports]]) |
| alwaysTrust | ✅ Vinny | Remove the untrusted domain popup when opening links | both settings; Discord's popup for links that open another app stays, as in Vencord. Links tested by the owner ([[Research/AlwaysTrust]]) |
| anonymiseFileNames | ✅ Vinny | Whether to anonymise file names by default | ported, runs ([[Research/Message Plugins]]) |
| arRPC | 🔒 Blocked | Client plugin for arRPC to enable RPC on Discord Web (experimental) | needs a local WebSocket server on port 6463; WASM plugins can't listen on sockets. Unknown whether Phoenix ships its own RPC server |
| autoDndWhilePlaying | ✅ Vinny | Status to set while playing a game | ported, runs ([[Research/AutoDNDWhilePlaying]]) |
| betterFolders | ✅ Vinny | Display servers from folder on dedicated sidebar | works on Vinny's own hooks since 2026-12-24, all nine settings ([[Research/Better Folders]]) |
| betterGifAltText | ✅ Vinny | Change GIF alt text from simply being 'GIF' to containing the gif tags / filename | ported, runs ([[Research/BetterGifAltText]]) |
| betterGifPicker | ✅ Vinny | Makes the gif picker open the favourite category by default | no settings ([[Research/GIF Plugins - Favorites]]) |
| betterRoleContext | ✅ Vinny | File format to use when viewing role icons | all items and the icon format; Developer Mode isn't switched on ([[Research/BetterRoleContext]]) |
| betterRoleDot | ✅ Vinny | Show both role dot and coloured names | both settings ([[Research/BetterRoleDot]]) |
| betterSearch | ✅ Vinny | Allows you to use channel message search options that aren't normally available | ported, runs, seen on screen 2026-12-29 ([[Research/BetterSearch]]) |
| betterSessions | ✅ Vinny | Check for new sessions in the background, and display notifications when they are detected | Discord's real login list, read when Discord fetches it (opening User Settings), seen list kept per account; `checkInterval` and the Devices page are missing (see the audit above) |
| betterSettings | 🔒 Blocked | Disable the crossfade animation | needs a hook Vinny doesn't have yet |
| betterUploadButton | ✅ Vinny | Upload with a single click, open menu with right click | ported, runs ([[Research/BetterUploadButton]]) |
| betterYoutubeEmbeds | ✅ Vinny | Restore videos blocked from displaying in Discord, for example by UMG | seen on screen 2026-12-29: [[Research/BetterYouTubeEmbeds]] |
| biggerStreamPreview | ✅ Vinny | This plugin allows you to enlarge stream previews | runs since 2026-12-27, seen on screen ([[Research/Media and Call Plugins]]) |
| blurNsfw | ✅ Vinny | Blur Amount (in pixels) | runs since 2026-12-27, seen on screen ([[Research/Media and Call Plugins]]) |
| callTimer | ✅ Vinny | The timer format. This can be any valid moment.js format | runs since 2026-12-27, seen on screen ([[Research/Media and Call Plugins]]) |
| characterCounter | ✅ Vinny | Enable yellow/red colouring as you get closer to the character limit | runs since 2026-12-27: characters typed out of the longest message, with the selection's count and Discord-like colours ([[Research/Idle Counter Preview Jump]]) |
| clearURLs | ✅ Vinny | Automatically removes tracking elements from URLs you send | works natively (sends and edits), with the ClearURLs project's full rule list shipped in Vinny (2026-12-18); 30 reference links give the same result as Vencord's code |
| clientTheme | 🔒 Blocked | Recreation of the old client theme experiment. Add a color to your Discord client theme | needs a hook Vinny doesn't have yet |
| colorSighted | ✅ Vinny | Removes the colorblind-friendly icons from statuses, just like 2015-2017 Discord | works natively since 2026-12-24, seen on screen ([[Research/Easy Ports]]) |
| consoleJanitor | ⛔ N/A | Disables Discords loggers | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| consoleShortcuts | ⛔ N/A | Adds shorter Aliases for many things on the window. Run `shortcutList` for a list. | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| copyEmojiMarkdown | ✅ Vinny | Copy the raw unicode character instead of :name: for default emojis (👽) | works on Vinny's own hooks since 2026-12-25, seen on screen; default emoji get the item too; [[Research/Menu Plugins - Pictures and Emoji]] |
| copyFileContents | ✅ Vinny | Adds a button to text file attachments to copy their contents | in the chat and in the opened view ([[Research/CopyFileContents]]) |
| copyUserURLs | ✅ Vinny | Adds a 'Copy User URL' option to the user context menu. | works on Vinny's own hooks since 2026-12-25, seen on screen; [[Research/Menu Plugins]] |
| crashHandler | ⛔ N/A | Whether to attempt to prevent Discord crashes. | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| customCommands | ✅ Vinny | Whether the response should only be visible to you | runs since 2026-12-27: `/tags create, list, delete`, a slash command per tag, and the tags in the plugin's settings ([[Research/QuickReply CustomCommands ReplyTimestamp]]) |
| customIdle | ✅ Vinny | Minutes before Discord goes idle (0 to disable auto-idle) | runs since 2026-12-27: the time until idle (0: never), and staying idle until "Exit idle" ([[Research/Idle Counter Preview Jump]]) |
| customRPC | ✅ Vinny | Add a fully customisable Rich Presence (Game status) to your Discord profile | works natively: Discord's own `discord-ipc` socket; all settings incl. Streaming, Reset all. No profiles (owner's choice) |
| dearrow | ✅ Vinny | Hides the Dearrow button from YouTube embeds | runs since 2026-12-27, seen on screen ([[Research/Media and Call Plugins]]) |
| decor | 🔁 Own version | Create and use your own custom avatar decorations, or pick your favorite from the presets. | its owner said no (2026-12-29); a simpler alternative of Vinny's own instead |
| devCompanion | ⛔ N/A | Whether to notify when Dev Companion has automatically connected. | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| directFileDownload | ✅ Vinny | Directly download files from Discord instead of opening them in the browser | file cards and the text preview's menus ([[Research/DirectFileDownload]]) |
| disableCallIdle | ✅ Vinny | Disables automatically getting kicked from a DM voice call after 3 minutes and being moved | works natively since 2026-12-24, seen on screen, the AFK move too; not the 5 hour limit ([[Research/Easy Ports]]) |
| dontRoundMyTimestamps | ✅ Vinny | Always rounds relative timestamps down, so 7.6y becomes 7y instead of 8y | works natively since 2026-12-24, seen on screen ([[Research/Easy Ports]]) |
| editUsers | ✅ Vinny | Customize how users appear in your Discord client. | ported, runs, seen on screen 2026-12-29; without decoration, profile effect, nameplate and frame ([[Research/EditUsers]]) |
| experiments | ✅ Vinny | Enable Access to Experiments & other dev-only features in Discord! | ported, runs, seen on screen 2026-12-29 ([[Research/Experiments]]) |
| expressionManager | ✅ Vinny | Clone Emotes & Stickers. Adds context menu options to quickly clone, edit, or delete them. | seen on screen 2026-12-29: [[Research/ExpressionManager]] |
| f8break | ⛔ N/A | Pause the client when you press F8 with DevTools (+ breakpoints) open. | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| fakeNitro | ✅ Vinny | Allows sending fake emojis and stickers (also bypasses missing permission to use custom emojis and stickers) | emoji work natively (sends and edits), and since 2026-12-18 Discord's picker, edit-box picker, autocomplete and typed `:name:` offer emoji you can't use (Vencord's two patches on Discord's emoji checks, `emoji_unlock.rs`), seen with Nitro simulated off; reactions, the status picker and the poll picker stay locked. Like Vencord, switching FakeNitro or its bypass needs a restart. Phoenix's poll picker leaves its "what for" unset (so Discord asks as for chat); with the bypass on, Vinny sets it to POLLS as the web client asks, so it stays locked as in Vencord. The Forward dialog's message box picker is lifted (it asks as chat) but its text skips the send hook, so a picked emoji isn't made a link; Vencord's pre-send listener also misses the forward dialog, so it most likely does the same ([[Log/2026-12-18]]). Vencord's `fork_and_knife` patch (keep the voice-channel effect picker locked) has nothing to act on: Phoenix can't send voice-channel effects (no endpoint in the binary, no button in calls) ([[Log/2026-12-18]], [[Research/FakeNitro Picker UI]]). Since 2026-12-18 the **sticker bypass** too (`enableStickerBypass`, `stickerSize`): Discord's sticker picker offers every sticker (Vencord's two patches), a sticker you can't send goes as a link to its picture (Vencord's rule, first sticker only), and an animated (APNG) one as a GIF file made byte for byte as gifenc makes it, sent with the text in one message through Discord's own files route. Seen on screen with only FakeNitro on, each bypass on its own, and FakeNitro off ([[Log/2026-12-18]]). A sticker picked from an empty box goes at once, as in Vencord (since 2026-12-18 afternoon: Vinny does Discord's own Enter right after the pick). Differences: an animated sticker picked before its GIF is made waits above the box for Enter (Vencord waits for the GIF and sends), and Enter before it is ready holds the message; a sticker from the autocomplete suggestions still waits for Enter; the GIF's pixels are Vinny's compositing, not Chromium's canvas; stickers sent from forum posts, new threads or drag and drop aren't changed; "your own server's sticker" is the destination channel's server (Vencord: the server selected); the picture is fetched with Vinny's own HTTP client; `stickerSize` waits for a restart (Vencord reads it each send); the message's emoji-uses list is dropped when it becomes one with files; no real animated server sticker was at hand (seen with a research switch: 160 and 64 px, DM and server, one Enter and held). Since 2026-12-18 the two **"Hold on!" dialogs** (embed links, for sends and edits, with "Don't show again" saved at once; attach files, Cancel + OK), drawn by Vinny over the window with Discord's buttons; Send Anyway sends through Discord's own submit or save. Seen only through a research switch (no allowed channel lacks either permission). Differences: fixed card colours, the checkbox on its own row, no Escape or Enter, no focus trap, an at-once sticker shows above the box while asked ([[Research/FakeNitro Hold On]]). Since 2026-12-18 night **`transformEmojis`** and **`transformCompoundSentence`**: an emoji link is drawn as the emoji, its picture hidden, in the chat, search and reply quotes, with Vencord's rules ([[Research/FakeNitro Transform]]). Since 2026-12-19 **`transformStickers`**: a sticker link is drawn as the sticker, and someone else's GIF sticker of a sticker the store knows is drawn as that sticker, the GIF hidden. Your own GIF stickers stay GIFs, and GIF stickers stay GIFs until the sticker picker has opened once (see the research note); a pasted link to a GIF sticker is unit-tested only. Not looked at: search, pins and reply quotes of a sticker link. Not ported, on purpose (owner 2026-12-20): stream quality (Anthropic's safeguards stopped the work; it unlocks a paid feature) and Nitro client themes (Vinny's own themes cover it). Full list: [[Research/FakeNitro Picker Vencord]] section 5, [[Research/FakeNitro Stickers Vencord]] |
| fakeProfileThemes | ✅ Vinny | Default color source if both are present | ported, runs ([[Research/FakeProfileThemes]]) |
| favEmojiFirst | ✅ Vinny | Puts your favorite emoji first in the emoji autocomplete. | as FavoriteEmojiFirst ([[Research/Emoji Autocomplete]]) |
| fixCodeblockGap | ⛔ N/A | Removes the gap between codeblocks and text below it | Phoenix has no such gap: it drops the line break after a code block itself (code and screen, 2026-12-24, [[Research/Easy Ports - Chat]]) |
| fixImagesQuality | ✅ Vinny | Also load the original image in Chat. WARNING: Read the caveats above | seen on screen 2026-12-29: [[Research/FixImagesQuality]] |
| fixSpotifyEmbeds | 🔒 Blocked | The volume % to set for spotify embeds. Anything above 10% is veeeery loud | needs a hook Vinny doesn't have yet |
| forceOwnerCrown | ✅ Vinny | Force the owner crown next to usernames even if the server is large. | ported, runs ([[Research/Name Plugins]]) |
| friendInvites | ✅ Vinny | Create and manage friend invite links via slash commands (/create friend invite, /view fri | ported, runs ([[Research/Command Plugins]]) |
| fullSearchContext | ✅ Vinny | Makes the message context menu in message search results have all options you'd expect | seen on screen 2026-12-29: [[Research/FullSearchContext]] |
| gameActivityToggle | ✅ Vinny | Button next to mute that turns activity sharing on and off | ported |
| gifPaste | ✅ Vinny | Makes picking a gif in the gif picker insert a link into the chatbox instead of instantly  | ported, runs ([[Research/Message Plugins]]) |
| gifProviderSwitcher | ✅ Vinny | The provider to use. You can also change this directly in the GIF picker | ported, runs ([[Research/GIF Plugins - Provider]]) |
| greetStickerPicker | 🔒 Blocked | Choose the greet mode | needs a hook Vinny doesn't have yet |
| hideAttachments | ✅ Vinny | Hide attachments and embeds for individual messages via hover button | runs since 2026-12-27: named HideMedia, as in Vencord's list; a hover button hides one message's media, also inside a forward ([[Research/Hide Media]]) |
| ignoreActivities | ✅ Vinny | Change the mode of the filter list | seen on screen 2026-12-29: [[Research/IgnoreActivities]] |
| iLoveSpam | ✅ Vinny | Do not hide messages from 'likely spammers' | the chat's rows and the question before a jump; notifications and the Members page are left alone ([[Research/ILoveSpam]]) |
| imageFilename | ✅ Vinny | Show the full URL of the image instead of just the file name. Always enabled for GIFs beca | attachments, linked pictures, GIFs; not galleries in rich embeds ([[Research/ImageFilename]]) |
| imageLink | ✅ Vinny | Never hide image links in messages, even if it's the only content | all ([[Research/ImageLink]]) |
| imageZoom | ✅ Vinny | Whether to save zoom and lens size values | seen on screen 2026-12-29: [[Research/ImageZoom]] |
| implicitRelationships | 🔒 Blocked | Whether to sort implicit relationships by their affinity to you. | needs a hook Vinny doesn't have yet |
| ircColors | ✅ Vinny | Lightness, in %. Change if the colors are too light or too dark | all six settings ([[Research/IrcColors]]) |
| jumpToTop | ✅ Vinny | Adds a button to jump to the first message in a channel | runs since 2026-12-27: an arrow in the channel header ([[Research/Idle Counter Preview Jump]]) |
| keepCurrentChannel | ✅ Vinny | Attempt to navigate to the channel you were in before switching accounts or loading Discor | ported, runs ([[Research/KeepCurrentChannel]]) |
| loadingQuotes | ✅ Vinny | Replaces Discord's loading quotes | works natively since 2026-12-24, seen on screen; no "replaceEvents", Phoenix has no event quotes; Discord practically never shows its loading screen ([[Research/Easy Ports]]) |
| memberCount | ✅ Vinny | Show member count on the server tooltip | ported, runs ([[Research/Profile and Server Plugins]]) |
| mentionAvatars | ✅ Vinny | Whether the the @ symbol should be displayed on user mentions | all settings ([[Research/MentionAvatars]]) |
| messageClickActions | ✅ Vinny | Double click to edit or reply, Backspace + click to delete | works on Vinny's own hooks since 2026-12-24 ([[Research/Message Click Actions]]) |
| messageLatency | ✅ Vinny | Displays an indicator for messages that took ≥n seconds to send | ported, runs ([[Research/Name Plugins]]) |
| messageLinkEmbeds | ✅ Vinny | Background color for messages in rich embeds | ported, runs ([[Research/MessageLinkEmbeds]]) |
| messageLogger | ✅ Vinny | The style of deleted messages | works natively (`gateway.parse` and `gateway.apply` rewrite deletes into updates; for a message deleted in Vinny, Discord's own local drop is skipped; message row hook draws deleted messages red; earlier versions drawn between name and text, 2026-12-15). Clear Message History / Clear Message Log menus (message, DM, group DM, channel, plus server) and Vencord's deleted-message menu (items removed, Toggle Deleted Highlight) since 2026-12-16. Message menus in threads owner-tested (2026-12-16). Hover toolbar: a kept delete shows only "Clear history", edited messages get it next to Discord's buttons (Discord's clock icon, Phoenix has no HistoryIcon); Up arrow and `s/old/new` skip kept deletes (2026-12-16 night). Deleted media gray (see the Deleted media line above, 2026-12-19/20). Not yet: Red overlay, Collapse Deleted, Clear Message Log on a thread's own menu (unconfirmed). Bulk deletes are kept, and so are messages from before Vinny started, if Discord had them loaded (2026-12-22) |
| moreQuickReactions | ✅ Vinny | Number of reactions (0-42) | ported, runs ([[Research/Message Plugins]]) |
| musicRichPresence | ✅ Vinny | Rich Presence for Last.fm and ListenBrainz | ported, runs, seen on screen 2026-12-29; Last.fm needs a key, never tried with one ([[Research/MusicRichPresence]]) |
| mutedServersActivityBadge | 🔒 Blocked | Keeps the servers activity badge visible even when server is muted. | needs a hook Vinny doesn't have yet |
| mutualGroupDMs | ✅ Vinny | Shows mutual group dms in profiles | ported, runs ([[Research/Profile and Server Plugins]]) |
| newGuildSettings | ✅ Vinny | Mute Guild automatically | runs since 2026-12-27; applying it from the menu was seen, on a real join not ([[Research/New Guild Settings]]) |
| noBlockedMessages | ✅ Vinny | Completely ignores incoming messages from blocked and ignored (if enabled) users | ported, runs ([[Research/Message Plugins]]) |
| noDeepLinks | 🔒 Blocked | Disables Discord's stupid deep linking feature which tries to force you to use their Deskt | no hook on `discord://` links opened from outside |
| noDevtoolsWarning | ⛔ N/A | Disables the 'HOLD UP' banner in the console. As a side effect, also prevents Discord from | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| noF1 | ✅ Vinny | Disables F1 help bind. | works natively since 2026-12-24 ([[Research/Easy Ports]]) |
| noMaskedUrlPaste | ✅ Vinny | Pasting a link while having text selected will not paste as masked URL | ported, runs ([[Research/NoMaskedUrlPaste]]) |
| noMiddleClickPaste | 🔒 Blocked | Disable Linux middle-click paste - Linux only | no input hook for middle-click (Linux primary-selection paste) in Sunbird |
| noMosaic | 🔒 Blocked | Play videos without carousel modal | needs a hook Vinny doesn't have yet |
| noOnboardingDelay | ✅ Vinny | Skips the slow and annoying onboarding delay | works natively since 2026-12-24, seen on screen ([[Research/Easy Ports]]) |
| noPendingCount | ✅ Vinny | Hide incoming friend requests count | works natively since 2026-12-24; seen on screen, message requests and offers with made-up ones ([[Research/Easy Ports]]) |
| noProfileThemes | ✅ Vinny | Completely removes Nitro profile themes from everyone but yourself | ported, runs ([[Research/Profile and Server Plugins]]) |
| noReplyMention | ✅ Vinny | Behaviour | ported, runs ([[Research/Message Plugins]]) |
| noServerEmojis | ✅ Vinny | The types of emojis to show in the autocomplete menu. | all settings ([[Research/Emoji Autocomplete]]) |
| noSystemBadge | ⛔ N/A | Disables the taskbar and system tray unread count badge. | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| notificationVolume | ✅ Vinny | Notification volume | runs since 2026-12-27, seen on screen ([[Research/Media and Call Plugins]]) |
| noTypingAnimation | ✅ Vinny | Disables the CPU-intensive typing dots animation | works natively since 2026-12-24, seen on screen ([[Research/Easy Ports]]) |
| noUnblockToJump | ✅ Vinny | Allows you to jump to messages of blocked or ignored users and likely spammers without unb | blocked, ignored and likely spammers ([[Research/NoUnblockToJump]]) |
| oneko | 🔒 Blocked | cat follow mouse (real) | needs a hook Vinny doesn't have yet |
| onePingPerDM | ✅ Vinny | Select the type of DM for the plugin to affect | ported, runs ([[Research/OnePingPerDM]]) |
| openInApp | ✅ Vinny | Open Spotify links in the Spotify app | ported, runs ([[Research/OpenInApp]]) |
| overrideForumDefaults | 🔒 Blocked | Which layout to use as default | needs a hook Vinny doesn't have yet |
| pauseInvitesForever | 🔒 Blocked | Brings back the option to pause invites indefinitely that stupit Discord removed. | needs a hook Vinny doesn't have yet |
| permissionFreeWill | 🔒 Blocked | Disables the client-side restrictions for channel permission management. | needs a hook Vinny doesn't have yet |
| permissionsViewer | ✅ Vinny | The sort method used for defining which role grants an user a certain permission | ported, runs ([[Research/Profile and Server Plugins]]) |
| petpet | ✅ Vinny | Adds a /petpet slash command to create headpet gifs from any image | all six options ([[Research/Petpet]]) |
| pictureInPicture | ✅ Vinny | Whether to make the PiP video loop or not | seen on screen 2026-12-29: [[Research/PictureInPicture]] |
| pinDms | ✅ Vinny | Allows you to pin private channels to the top of your DM list | works natively since 2026-12-24, seen on screen; differences in [[Research/Pin DMs]] |
| plainFolderIcon | ✅ Vinny | Dont show the small guild icons in folders | works natively, no restart needed; a folder without a colour keeps Discord's neutral tile ([[Research/Folder Icon]]) |
| platformIndicators | ✅ Vinny | In the member list | ported, runs ([[Research/Name Plugins]]) |
| previewMessage | ✅ Vinny | Lets you preview your message before sending it. | runs since 2026-12-27: an eye in the message bar; PNG, GIF and JPEG files are shown, others as a file ([[Research/Idle Counter Preview Jump]]) |
| quickMention | ✅ Vinny | Adds a quick mention button to the message actions bar | ported, runs ([[Research/Message Plugins]]) |
| quickReply | ✅ Vinny | Ping reply by default | runs since 2026-12-27: Cmd+Up and Down reply, Cmd+Shift+Up and Down edit ([[Research/QuickReply CustomCommands ReplyTimestamp]]) |
| reactErrorDecoder | ⛔ N/A |  | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| readAllNotificationsButton | ✅ Vinny | Read all server notifications with a single button click! | works natively (2026-12-22), differences in [[Research/Server List]] |
| relationshipNotifier | ✅ Vinny | Notifies you when a friend, group chat, or server removes you. | works natively with every Vencord setting, offline removals and per-account state; your own removals stay quiet; `notices` and click-to-profile are missing (see the audit above) |
| replaceGoogleSearch | ✅ Vinny | Name of the custom search engine | works on Vinny's own hooks since 2026-12-25, seen on screen; no site icons in the list; [[Research/Menu Plugins]] |
| replyTimestamp | ✅ Vinny | Shows a timestamp on replied-message previews | runs since 2026-12-27: in Discord's own time format ([[Research/QuickReply CustomCommands ReplyTimestamp]]) |
| revealAllSpoilers | ✅ Vinny | Reveal all spoilers in a message by Ctrl-clicking a spoiler, or in the chat with Ctrl+Shif | text spoilers; a picture's spoiler opens alone ([[Research/RevealAllSpoilers]]) |
| reverseImageSearch | ✅ Vinny | Adds ImageSearch to image context menus | works on Vinny's own hooks since 2026-12-25, seen on screen; no site icons in the list; [[Research/Menu Plugins - Pictures and Emoji]] |
| reviewDB | ✅ Vinny | Review other users (Adds a new settings to profiles) | works on Vinny's own hooks since 2026-12-24, seen on screen against a stand-in server; real login tested by the owner (said 2026-12-25). Differences: [[Research/ReviewDB - Popup]] |
| roleColorEverywhere | ✅ Vinny | Show role colors in chat mentions (including in the message box) | all settings ([[Research/RoleColorEverywhere]]) |
| secretRingTone | ✅ Vinny | Only play the Snow Halation Theme | ported, runs ([[Research/SecretRingTone]]) |
| sendTimestamps | ✅ Vinny | Replace timestamps in message contents | works natively: typed times, the message bar's calendar button and the Timestamp Picker |
| serverInfo | ✅ Vinny | Allows you to view info about a server | ported, runs ([[Research/Profile and Server Plugins]]) |
| serverListIndicators | ✅ Vinny | Mode | works natively (2026-12-22), differences in [[Research/Server List]] |
| shikiCodeblocks | ✅ Vinny | Brings vscode-style codeblocks into Discord, powered by Shiki | ported, runs ([[Research/Code Plugins - Shiki]]) |
| showAllMessageButtons | ✅ Vinny | Always show all message buttons no matter if you are holding the shift key or not. | works natively since 2026-12-24, seen on screen ([[Research/Easy Ports]]) |
| showConnections | ✅ Vinny | Icon size (px) | ported, runs ([[Research/Profile and Server Plugins]]) |
| showHiddenChannels | ✅ Vinny | List channels you can't view, without names (Discord doesn't send them) | works on Vinny's own hooks since 2026-12-24 ([[Research/Show Hidden Channels]]) |
| showHiddenThings | ✅ Vinny | Displays various hidden & moderator-only things regardless of permissions. | seen on screen 2026-12-29: [[Research/ShowHiddenThings]] |
| showMeYourName | ✅ Vinny | How to display usernames and nicks | ported, runs ([[Research/Name Plugins]]) |
| showTimeoutDuration | ✅ Vinny | How to display the timeout duration | ported, runs ([[Research/Name Plugins]]) |
| silentMessageToggle | ✅ Vinny | Whether to persist the state of the silent message toggle when changing channels | ported, runs ([[Research/Message Plugins]]) |
| silentTyping | ✅ Vinny | Hide that you are typing | works natively (`ops.typing`); message bar keyboard button switches "Is enabled" |
| sortFriendRequests | ✅ Vinny | Show dates on friend requests | ported without "Show dates", runs ([[Research/SortFriendRequests]]) |
| spotifyControls | ✅ Vinny | A Spotify player above the account panel | ported, runs, seen on screen 2026-12-29 ([[Research/SpotifyControls]]) |
| spotifyCrack | 🔒 Blocked | Disable Spotify auto-pause | needs a hook Vinny doesn't have yet |
| spotifyShareCommands | ✅ Vinny | Share your current Spotify track, album or artist via slash command (/track, /album, /arti | ported, runs ([[Research/Command Plugins]]) |
| startupTimings | ⛔ N/A | Adds Startup Timings to the Settings menu | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| stickerPaste | ✅ Vinny | Makes picking a sticker in the sticker picker insert it into the chatbox instead of instan | every sticker waits above the box ([[Research/StickerPaste]]) |
| streamerModeOnStream | ✅ Vinny | Automatically enables streamer mode when you start streaming in Discord | ported, runs ([[Research/StreamerModeOnStream]]) |
| superReactionTweaks | ✅ Vinny | Reaction picker will default to Super Reactions | ported, runs ([[Research/SuperReactionTweaks]]) |
| textReplace | ✅ Vinny | Rules for replacing text using string matching. | works natively, with Vencord's rule editor and Rule Tester. Difference: a regex with look-around, a back-reference or `\p{…}` shows an error (Vinny's regex engine has none, and in return no pattern can hang Discord) |
| themeAttributes | ⛔ N/A | Adds data attributes to various elements for theming purposes | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| translate | ✅ Vinny | Translate messages with Google Translate, DeepL or Kagi. | works natively with Google (2026-12-22), DeepL and Kagi (2026-12-23; not yet with a real key, [[Research/Translate DeepL and Kagi]]). A failed translation sends nothing (Vencord sends the text as it was) |
| typingIndicator | ✅ Vinny | Whether to show the typing indicator for the currently selected channel | ported, runs ([[Research/Name Plugins]]) |
| typingTweaks | ✅ Vinny | Show avatars in the typing indicator | all three settings; with five or more typing, "and 2 others" counts right, which Vencord's doesn't ([[Research/TypingTweaks]]) |
| unindent | ✅ Vinny | Trims leading indentation from codeblocks | works natively (sends and edits). Missing: Vencord also unindents code blocks it shows |
| unlockedAvatarZoom | 🔒 Blocked | Zoom multiplier | needs a hook Vinny doesn't have yet |
| unsuppressEmbeds | ✅ Vinny | Allows you to unsuppress embeds in messages | ported, runs ([[Research/Message Plugins]]) |
| userMessagesPronouns | ✅ Vinny | Adds pronouns to chat user messages | ported, runs ([[Research/Name Plugins]]) |
| userVoiceShow | ✅ Vinny | Show a user's Voice Channel indicator in their profile next to the name | all settings ([[Research/UserVoiceShow]]) |
| usrbg | 🔁 Own version | Banners for people without Nitro, from a public list | not ported (owner, 2026-12-29); a simpler alternative of Vinny's own instead |
| validReply | ✅ Vinny | Loads replies that could not be loaded | hovering anywhere on the message ([[Research/ValidReply]]) |
| validUser | ✅ Vinny | Active Developer | runs since 2026-12-27, on hovering the message; Discord refuses most lookups by id, so in practice it fixes members of the same server ([[Research/ValidUser]]) |
| vcDoubleClick | ✅ Vinny | Join voice chats via double click instead of single click | voice and stage channels; the invite patch isn't needed as far as seen ([[Research/VoiceChatDoubleClick]]) |
| vcNarrator | ✅ Vinny | Announces when users join, leave, or move voice channels via narrator | all settings ([[Research/VcNarrator]]) |
| vencordToolbox | ⛔ N/A | Show the plugins menu in the toolbox | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| viewIcons | ✅ Vinny | Choose the image format to use for non-animated images. Animated images will always use .w | works on Vinny's own hooks since 2026-12-25, seen on screen; differences: [[Research/Menu Plugins - Icons]] |
| viewRaw | ✅ Vinny | Change the button to view the raw content/data of any message. | works on Vinny's own hooks since 2026-12-25, seen on screen; Discord's own key names, only what is loaded; [[Research/Menu Plugins - Raw]] |
| voiceDownload | ✅ Vinny | Adds a download to voice messages. (Opens a new browser tab) | icon beside the player ([[Research/VoiceDownload]]) |
| voiceMessages | ✅ Vinny | Allows you to send voice messages like on mobile. To do so, right click the upload button  | seen on screen 2026-12-29: [[Research/VoiceMessages]] |
| volumeBooster | ✅ Vinny | Volume Multiplier | ported, runs ([[Research/VolumeBooster]]) |
| webContextMenus | ⛔ N/A | Add back the Discord context menus for images, links and the chat input bar | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| webKeybinds | ⛔ N/A | Show the back/forward navigation buttons in the title bar. | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| webPWA | ⛔ N/A | Imagine a place... | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| webScreenShare | ⛔ N/A | Content Hint | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| webScreenShareFixes | ⛔ N/A | MAY CAUSE ISSUES! Enable the AV1 codec, preferred over H264 when your device can encode it | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| whoReacted | ✅ Vinny | Renders the avatars of users who reacted to a message | seen on screen 2026-12-22; at most 3 pictures (owner) ([[Research/Who Reacted]]) |
| xsOverlay | 🔒 Blocked | Websocket port | needs a hook Vinny doesn't have yet |
