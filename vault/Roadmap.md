# Roadmap

> [!warning] DONT CUT CORNERS!!!
> CUTTING CORNERS LEAD TO MORE WORK LATER. Do the real fix, not the shortcut that "works for now".
>
> **Working solo:** when the owner says "work solo/alone", ask for full system control (full-screen computer use) right away, since they will be away and can't accept or decline prompts, then do the full testing yourself on screen.
> **Research:** use the internet: GitHub (gpui/Zed source, Vencord's plugins), docs, and any Phoenix reference source the owner gives you, before grinding alone in lldb. Don't stop to ask about in-scope steps.

## Order until the release (owner, 2026-12-28)
- [x] 1. The 15 most important of the plugins left (done 2026-12-29)
- [x] 2. Done for macOS (owner, 2027-01-01, [[Decisions]] D41): load into the official Discord Phoenix instead of an app of its own ([[Research/Official Phoenix]])
  - [x] `vinny patch` / `vinny unpatch`, started by Discord's own launcher, kept through Discord's updates (2027-01-01)
  - [x] Seen signed in: plugins, voice joining, microphone, restart button (2027-01-01)
  - Not tested, and not needed to go on (owner): a call with somebody else, camera, a real screen share, another Mac, an update from a GitHub release
  - Still unknown, doesn't hold up the next step: the keychain prompt for Electron's key: does Phoenix need it, and can it be avoided for other users
  - [x] `vinny --own-app`, the Sunbird start and the build switcher taken out (2027-01-01)
  - [x] A signature that stays the same on machines without a Developer ID: a certificate of its own (2027-01-01, real sign-in not tried)
- [x] 3. Mods by anybody (added 2026-12-29, built 2027-01-01): WebAssembly files added on the My Plugins page, with a guide for makers ([[Research/My Plugins]])
- [ ] 4. **Next:** everything on Linux
- [ ] 5. Everything on Windows
- [ ] 6. Release

No more plugin batches before that. After the release the owner updates Vinny without a schedule.

## Phase 0: Recon (done; the two open lines were about Sunbird, which Vinny no longer uses: D13)
- [x] Understand Vencord ([[Research/Vencord]])
- [x] Understand Phoenix ([[Research/Discord Phoenix]])
- [x] Take apart the Sunbird launcher and loader ([[Research/Sunbird]])
- [x] Recover Sunbird's full plugin interface (WIT from all 70 plugins) → [[Research/Sunbird API]]
- ~~Load `vinny.wasm` in real Discord: Reload All Plugins, turn on AccountAge~~ (dropped)
- [x] Read Sunbird's own JS plugin to learn the format ([[Research/Sunbird API]])
- ~~Check Sunbird's license and terms, and whether a third-party plugin pack is welcome~~ (dropped)

## Phase 1: Vinny on Sunbird (MVP), 100% Rust (see [[Decisions]] D6)
- [x] Rust workspace: `crates/vinny` (wasm component) + `crates/xtask`, see [[Code]]
- [x] `definePlugin`, per-plugin switches, logger, start/stop cleanup
- [x] Build output installs as one Sunbird plugin (`vinny.wasm`). Installed locally 2026-12-12, not yet checked in Discord
- [x] First plugin: AccountAge
- [x] Per-plugin settings (switch, text, multiline, number, select), edited in the Vinny menu
- [ ] `cargo xtask dev` that rebuilds and hot-reloads through the DevTools HTTP API
- [x] 17 plugins (16 Vencord ports); see [[Vencord Parity]] for the rest
- [ ] Remaining 🟨 queued ports (pronouns, connections, relationship notifier, sessions...)
- [x] Vinny's own menu page (Plugins / Themes / About), Ctrl+Alt+V, no donation page

## Phase 2: Product
- [x] Themes: theme files, QuickCSS, online themes (Sunbird's `appearance` takes CSS, so JSON tokens aren't needed)
- [ ] Built-in Vinny themes
- [x] Updater (signed GitHub releases, ed25519; can also rebuild from source)
- [x] Installer in the website's style ([[Research/Installer]]), signed and notarized
- [x] Docs for plugin authors: the Vinny Plugin Guide
- [ ] Website: the prototype is up to date, its download needs the first release
- [x] Branding: owner's logos, background removed, embedded in the menu and settings button

## Phase 3: Independence (done another way: D12–D14, D18)
- [ ] `vinny-core` Rust dylib: rquickjs runtime + host API
- [ ] Hooking + signature scanner + `locators/` per build
- [ ] CI that pulls new Phoenix builds and reports broken hooks
- [ ] macOS launcher, then Windows injector

## Own every feature (D11)
- [ ] Port the 30 Vencord plugins that only Sunbird's catalog has today

## Own hooks (D12)
- [x] Launcher + loader back, alongside Sunbird
- [x] Hook engine: locator (strings → functions) and arm64 inline hooks, tested
- [x] Loader logs which hook points this Phoenix build has (read-only)
- [x] Narrow hook points: gateway.apply (+0x79533dc), ops.typing (+0x78d04bc); chat.composer still open
- [x] First live hooks in Phoenix: counting probes, alongside Sunbird (gateway.apply 30 calls / 30 s)
- [x] Read gateway.apply's arguments (event batch layout) to deliver events to Vinny's plugins
- [x] More points: composer, message row, server sidebar
- [ ] Message rendering, server sidebar: unblock the 🔒 plugins (hooks are there, see "Plugins on own hooks"; 17 plugins still blocked, not planned before the release)

## Independent of Sunbird (D13)
- [x] Step 1: not a Sunbird plugin; install goes to Vinny's own folder
- [x] Step 2: no borrowed interface: core + plugins run natively in the loader (D14)
- [x] Step 3: gateway events from Vinny's own `gateway.apply` hook (x1 = Vec of events; name at words 3-4, JSON at 7-8). Live: 18 events / 30 s, delivered to plugins
- [x] ~~Standalone macOS plugin settings window (`vinny ui`)~~ removed 2026-12-13: settings live in Discord
- [x] Terminal plugin menu, searchable support status, typed settings and live reload
- [x] Step 4a-1 · Vinny Settings section in Discord's sidebar (heading, 6 rows, icons, own click)
- [x] Step 4a-2 · Vinny pages in the settings content area (all pages work). See [[Handoff Settings Pages]].
  - [x] Content hook: a Vinny row shows its own (placeholder) page, highlighted
  - [x] Page title shows the row's name
  - [x] Discord's UI builders: div, text, settings row, button, switch and text field run (Vinny draws its own popups, so no modal)
  - [x] Plugins page: tiles, restart banner, popups, search and filters; sidebar stays put
  - [x] Updater, Backup & Restore, Patch Helper (Find / Match / Check All, colour-coded) pages
  - [x] Text boxes on stable (plugin search, Patch Helper)
  - [x] Build tables as JSON files: Vinny loads reviewed ones from `builds/` (drafts never load)
  - [x] Patch Helper: Save Draft Table (moved functions, re-hashed checks, review list, diff against a known table)
  - [x] ~~Sign tables and download them through the updater~~ dropped 2027-01-01: a new Vinny installs itself instead ([[Decisions]] D38)
  - [x] Text boxes can be filled with a value (`replace_text_in_range`), so settings open with what's saved
- [x] Step 4b · NewGuildSettings saves the chosen preferences through Discord's own code (seen from the menu, and on a real join by the owner, 2026-12-27).
- [x] Step 4c · Message-send plugins: hooks on sending and on saving an edit (2026-12-17). ClearURLs, TextReplace, Unindent, SendTimestamps and FakeNitro (emoji) seen working: [[Log/2026-12-17]]
  - [x] FakeNitro: emoji you can't use offered in the picker, edit-box picker, autocomplete and `:name:`; reactions, status and poll pickers stay locked as in Vencord (2026-12-18, [[Log/2026-12-18]])
  - [x] FakeNitro: stickers (sticker bypass, `stickerSize`): picker offers every sticker, links for PNG/GIF/Lottie, animated ones as a GIF file in the same message (2026-12-18, [[Log/2026-12-18]])
  - [x] FakeNitro: a sticker picked from an empty box is sent at once, as in Vencord (2026-12-18, through Discord's own Enter; an animated one only once its GIF is made)
  - [~] FakeNitro: an animated sticker's first pick, and a pick from the autocomplete suggestions, still wait for Enter (the first needs a way back onto Discord's UI thread once the GIF is made; owner 2026-12-20: not worth fixing, a regular user won't notice)
  - [x] FakeNitro: "Hold on!" dialogs (embed links for sends and edits, attach files), Vinny's own dialog over the window (2026-12-18, [[Research/FakeNitro Hold On]]; seen through a research switch only)
  - [x] FakeNitro: `transformEmojis` (with `transformCompoundSentence`), 2026-12-18
  - [x] FakeNitro: `transformStickers`: sticker links drawn as stickers (2026-12-19, [[Log/2026-12-19]])
  - [x] FakeNitro: someone else's GIF sticker of a sticker the store knows is drawn as the sticker (seen 2026-12-19); your own stay GIFs on purpose
  - [~] FakeNitro: GIF stickers stay GIFs until the sticker picker has opened once in a run (Phoenix's lazy sticker store); pasted links to a GIF sticker are unit-tested only ([[Research/FakeNitro Transform]]) (owner 2026-12-20: not worth fixing)
  - [~] FakeNitro: stream quality, not ported (owner 2026-12-20; Anthropic's safeguards stopped the work); Nitro client themes dropped too (Vinny's own themes)
  - [~] FakeNitro: "Upload and Send from Drive" for files over the limit (owner's design 2026-12-20): [[Research/FakeNitro Drive Upload]]. **Built and tested on screen 2026-12-20 on a paid account (1 GiB limit, refused at Enter):** Connect/Disconnect, Vinny's popup in place of Discord's alert (Okay changes nothing), upload with the 5 s wait, the chip, the message sent with text + link + small files, empty box → link alone, chat switch → held until Enter in that chat, chip ✕ stops it, FakeNitro off → Discord's alert. Free account (20 MiB, refused when added) tested too: picker, paste and drag, picture and video show in Discord, Close, FakeNitro alone, everything off → the upsell. Drive disconnected: seen by the owner (said 2026-12-27). One unreproduced miss after a drag (resend saw "another channel"; kept safe, Enter sent it). Known limits: after the press a stopped or failed upload leaves the big file out of the tray; "Okay" is English.
  - [x] Move Vinny to Discord 2.0.101989 (2026-12-22, [[Log/2026-12-22]])
  - [x] 2.0.101989: compact mode tested by the owner (said 2026-12-25) (Drive and "Hold on!" while editing pass, 2026-12-22) ([[Log/2026-12-22]])
  - [x] Questions: Escape and Enter in the "Hold on!" dialog, and its colours from the theme (2026-12-28, seen on screen, [[Research/FakeNitro Hold On]])
  - [x] GameActivityToggle read and wrote the other signed-in account's "Share my activity" (two stores); now only the store read in the window's draw, and matching Discord writes nothing back (2026-12-18; [[Log/2026-12-18]])
  - [x] With two accounts signed in, Ignore Self used the last READY's id (the other account). Each event now gets its own client's account; MessageLogger keeps a log per account and draws for the account on screen (2026-12-18, [[Log/2026-12-18]])
  - [x] `gateway`'s client→account list never dropped a client after a logout or account removal (2026-12-28; unit test only, a real logout would sign an account out)
  - [x] The first click on the sticker button after a launch opened no picker (seen 2026-12-18 on 2.0.101652): doesn't happen on 2.0.101989, 8 launches of 8 opened it (2026-12-22, [[Log/2026-12-22]])
  - [x] SendTimestamps: the message bar's calendar button and Timestamp Picker (2026-12-22)
  - [x] The first message of a new thread goes through the plugins (2026-12-22)
  - [x] The same for forum and media posts: tested by the owner (said 2026-12-25)
  - [x] Translate with Google (2026-12-22), seen on screen ([[Research/Translate]])
  - [x] PlainFolderIcon (2026-12-22), seen on screen ([[Research/Folder Icon]])
  - [x] ReadAllNotificationsButton and ServerListIndicators (2026-12-22), seen on screen ([[Research/Server List]])
  - [x] WhoReacted (2026-12-22), seen on screen, forums too ([[Research/Who Reacted]])
  - [x] WhoReacted: Hide Blocked People, its own switch, needs no other plugin (2026-12-22); with someone really blocked: seen by the owner (said 2026-12-27)
  - [x] Translate: DeepL and Kagi (2026-12-23), seen on screen with a stand-in server and the real refusals ([[Research/Translate DeepL and Kagi]]). Not tested with a real key, and that stays so: nobody will use them (owner, 2026-12-23)
  - [x] MessageClickActions (2026-12-24), seen on screen; Backspace really held during a click is the owner's check ([[Research/Message Click Actions]])
  - [x] BetterFolders (2026-12-24), seen on screen ([[Research/Better Folders]])
  - [x] BetterFolders: right-click menus and drag and drop in the second list, tested by the owner (said 2026-12-25)
  - [x] BetterFolders: a fullscreen call and a real logout: seen by the owner (said 2026-12-27)
  - [x] PinDMs (2026-12-24), seen on screen ([[Research/Pin DMs]])
  - [x] Ten small ones (2026-12-24, [[Research/Easy Ports]]): ShowAllMessageButtons, DontRoundMyTimestamps, ColorSighted, NoTypingAnimation, AlwaysExpandRoles, LoadingQuotes, DisableCallIdle, NoF1, NoPendingCount, NoOnboardingDelay. FixCodeblockGap isn't needed
  - [x] Their onboarding cover, message request and offer counts and AFK move seen too; a crash when idle in a server's voice channel fixed (2026-12-24)
  - [x] Of these, not seen by Claude: DisableCallIdle's 5 hour limit and a real 10 minute idle on the final build, ColorSighted while streaming and in the status picker, NoTypingAnimation on forum cards, in a call's chat button and the member list, Cmd+Shift+H with NoF1: seen by the owner (said 2026-12-27)
  - [x] PinDMs: all DMs pinned, a muted group's menu, Alt+Shift+Up/Down, light theme, two windows: tested by the owner (said 2026-12-25)
  - [x] ReviewDB (2026-12-24), seen on screen against a stand-in server ([[Research/ReviewDB]])
  - [x] ReviewDB: the real login and its right-click menu items, tested by the owner (said 2026-12-25)
  - [x] ReviewDB: Shift+Enter in the box, light theme, two accounts: seen by the owner (said 2026-12-27)
  - [x] WhoReacted: Hide Blocked People asked with a session number instead of the account, so it hid nobody. Fixed 2026-12-24, seen on screen in chat, on a forum's gallery cards and in a forum's list, in a test build that took people as blocked for the real account ([[Research/Who Reacted]])
  - [x] ShowHiddenChannels, without names (2026-12-24), seen on screen ([[Research/Show Hidden Channels]])
  - [x] ShowHiddenChannels: Active Now, a voice channel you can see but not join, being moved into a hidden one: tested by the owner (said 2026-12-25)
  - [x] MessageLogger: kept deletes are red on an account with a custom Nitro theme too (2026-12-24, [[Log/2026-12-24]])
  - [x] Six right-click menu plugins (2026-12-25, [[Research/Menu Plugins]]): CopyEmojiMarkdown, CopyUserURLs, ReplaceGoogleSearch, ReverseImageSearch, ViewIcons and ViewRaw, seen on screen
  - [x] Of these, not seen by Claude: ViewIcons' large icon at a DM's start, default and animated avatars, a group without an icon, another person's large banner and Save in the viewer; the reaction picker's menu; a custom emoji that doesn't move; embeds and videos; menus with Developer Mode off: seen by the owner (said 2026-12-27)
  - [x] Eight message plugins ([[Research/Message Plugins]]): built and seen on screen 2026-12-25
  - [x] NoBlockedMessages: see it hide a blocked person's messages: seen by the owner (said 2026-12-27)
  - [x] Six profile and server plugins ([[Research/Profile and Server Plugins]]): built and seen on screen 2026-12-26
  - [x] Five media, call and sound plugins ([[Research/Media and Call Plugins]]): built and seen on screen 2026-12-27
  - [x] BlurNSFW in a really age-restricted channel; NotificationVolume by ear; CallTimer and BiggerStreamPreview in calls with other people: seen by the owner (said 2026-12-27)
  - [x] FriendInvites, SpotifyShareCommands ([[Research/Command Plugins]]), ShikiCodeblocks ([[Research/Code Plugins - Shiki]]), GifProviderSwitcher ([[Research/GIF Plugins - Provider]]): built and seen on screen 2026-12-27
  - [x] `/track` with a song really playing, and as a reply; GIF suggestions while typing: seen by the owner (said 2026-12-27)
  - [x] Last: ValidUser, NewGuildSettings (2026-12-27; what wasn't seen is in their notes)
  - [x] CustomCommands, PreviewMessage, HideMedia, JumpToTop, CharacterCounter, ReplyTimestamp, QuickReply, CustomIdle ([[Research/Hide Media]], [[Research/QuickReply CustomCommands ReplyTimestamp]], [[Research/Idle Counter Preview Jump]]): built and seen on screen 2026-12-27; the parts Claude had not seen were tested by the owner the same day
  - [x] StickerPaste, TypingTweaks, IrcColors, RevealAllSpoilers, iLoveSpam, NoUnblockToJump, VoiceChatDoubleClick, AlwaysTrust ([[Research/Eight More Plugins]]): built and seen on screen 2026-12-27, but for the next line
  - [x] BetterGifPicker, FavoriteEmojiFirst, MentionAvatars, NoServerEmojis, petpet, RoleColorEverywhere, UserVoiceShow, VcNarrator ([[Research/GIF Plugins - Favorites]], [[Research/Emoji Autocomplete]], [[Research/VcNarrator]], [[Research/UserVoiceShow]], [[Research/Petpet]], [[Research/MentionAvatars]], [[Research/RoleColorEverywhere]]): built and seen on screen 2026-12-28, but for the next line
  - [x] BetterRoleContext, BetterRoleDot, CopyFileContents, DirectFileDownload, ImageFilename, ImageLink, ValidReply, VoiceDownload ([[Research/BetterRoleContext]], [[Research/BetterRoleDot]], [[Research/CopyFileContents]], [[Research/DirectFileDownload]], [[Research/ImageFilename]], [[Research/ImageLink]], [[Research/ValidReply]], [[Research/VoiceDownload]]): built and seen on screen 2026-12-28, limits in each note
  - [x] AccountPanelServerProfile, BetterUploadButton, KeepCurrentChannel, NoMaskedUrlPaste, OnePingPerDM, OpenInApp, StreamerModeOnStream, SuperReactionTweaks (one note each in `Research/`): built and seen on screen 2026-12-28
  - [x] SortFriendRequests: seen on screen with made-up requests (2026-12-28, [[Research/SortFriendRequests]])
  - [x] BetterYouTubeEmbeds, ExpressionManager, FixImagesQuality, FullSearchContext, IgnoreActivities, ImageZoom, PictureInPicture, ShowHiddenThings, VoiceMessages (one note each in `Research/`): built and seen on screen 2026-12-29, limits in each note
  - [x] SpotifyControls: seen on screen and tested by the owner 2026-12-29 ([[Research/SpotifyControls]])
  - [x] The fifteen most important ones before the release work, the last five on 2026-12-29: AddAttachments, BetterSearch, EditUsers, Experiments, MusicRichPresence ([[Log/2026-12-29]])
  - [ ] Banners and avatar decorations: a simpler alternative of Vinny's own for each. Vencord's usrbg was taken out again and decor isn't ported (owner, 2026-12-29)
  - [ ] SortFriendRequests: "Show dates"; whether Discord gives real sent requests a date
  - [x] VcNarrator: heard, tested by the owner (said 2026-12-28)
  - [x] AlwaysTrust: tested by the owner (said 2026-12-28)
  - [x] ImageFilename: the bubble stayed after scrolling with the mouse still on the picture; no bubble on a rich embed's gallery; the wrong name after a picture before it was removed (2026-12-28, seen on screen, [[Research/ImageFilename]])
  - [x] MessageLogger: "Remove" on the last attachment left of a message without text, which the server refuses (2026-12-28, seen on screen)
  - [x] The Google Drive test (`drive::tests`, a real upload): run by the owner (said 2026-12-28)
  - [x] Seen since (2026-12-28): ImageFilename on a tenor link, an embed's gallery and a video (none, as in Vencord); ValidReply on a deleted original; BetterRoleContext with Developer Mode off (a role pill's menu); BetterRoleDot with Discord's role colours next to names and hidden; DirectFileDownload on a video
  - [x] ReplyTimestamp in another Discord language; a GIF and a JPEG in PreviewMessage: seen by the owner (said 2026-12-27)
  - [x] Eight name plugins ([[Research/Name Plugins]]): built 2026-12-25, seen on screen but for two
  - [x] ForceOwnerCrown in a server where Discord hides the crown; TypingIndicator with somebody else typing: seen by the owner (said 2026-12-27)
  - [x] The red bar "installation is corrupt": Discord couldn't find its voice program in Vinny.app; the launcher links it now (2026-12-25, [[Code]])
  - [x] Speak in a voice channel on an account whose voice runs as a program of its own (`media_mode` "oop" in `libdiscord.log`): seen by the owner (said 2026-12-27)
  - [x] Port to 2.0.102170 ([[Research/Port 2.0.102170]]): 2026-12-25, checked on screen; what wasn't seen is listed there
  - [x] The launcher said "Discord Phoenix isn't installed" when macOS refused it Discord's folder ([[Log/2026-12-23]]); it now says that macOS blocked the folder and where to allow it (2026-12-25)
  - [x] Message bar: Vinny's own button (SilentTyping's keyboard), hover, tooltip, instant redraw

## Plugins on own hooks (2026-12-13, see [[Handoff Plugins]])
- [x] SilentTyping: Discord's typing task ends without sending; "Is enabled" + "Show the keyboard button"; message bar quick switch
- [x] CustomRPC: own Rich Presence through Discord's `discord-ipc` socket; popup with filled text boxes, dropdowns, tabs, Reset all; Streaming allowed
- [x] GameActivityToggle: controller button next to mute, tooltips, SilentTyping-style settings (owner saw it work 2026-12-14)
- [x] Plugin popups: text boxes, dropdowns, tabs; LIVE plugins apply at once (D19)
- [x] Scrolling popups: never taller than the window, name and X stay put, a click beside the popup closes it (2026-12-17)
- [ ] Number settings in popups
- [x] Gateway rewriting (`gateway.parse`, `+0x7929d18`): change an event or turn it into another before Discord parses it (2026-12-14)
- [x] MessageLogger: deleted messages stay and are drawn red like Vencord (message row hook `+0x3bdb734`, 2026-12-15; seen by Claude and the owner)
- [x] MessageLogger: draw edit history between name and text (2026-12-15, see [[Handoff Plugins]]); own deletes stay too
- [x] MessageLogger: messages loaded from history (2026-12-22)
- [x] MessageLogger: deleted media gray, in colour while hovered (Vencord). Seen on screen 2026-12-19: images, GIFs, video, file cards, embed GIFs, edit-removed attachments. Also seen 21:40: Clear Message History drops kept attachments (`inject.rs`), no Remove on a deleted attachment (`deleted_remove.rs`), stickers and inline emoji gray; MessageLogger alone and off both checked. 2026-12-20: jumbo, reactions (gray at once on delete), reply preview, role icons, file cards in colour, the 150 ms fade and repeated Remove Attachment all seen right; not seen by Claude: voice messages, a delete by the other account, DeArrow/ValidUser with Remove or Suppress Embeds answers now rewritten ([[Log/2026-12-19]], [[Research/MessageLogger Media]]): seen by the owner (said 2026-12-27)
- [x] Native `Effect::Enqueue` through Discord's own local apply (`inject.rs`, 2026-12-19; seen with MessageLogger's Clear history. ValidUser doesn't use it any more. Dearrow doesn't any more: it changes what is drawn)
- [x] MessageLogger: Clear Message History / Clear Message Log in context menus (message, DM, group DM, channel, server; 2026-12-16, seen on screen), Vencord's deleted-message menu and Toggle Deleted Highlight
- [x] Every plugin on its own (2026-12-16, [[Decisions]] D25): Vinny learns your account from READY itself (Ignore Self without CustomRPC); CustomRPC's Streaming patch only while CustomRPC runs
- [x] MessageLogger: Up-arrow edit (and `s/old/new`) skips kept deletes; hover toolbar of a kept delete shows only "Clear history", and edited messages get that button (2026-12-16 night, seen on screen, [[Log/2026-12-16]])
- [x] MessageLogger: confirm Clear Message Log on a thread's own menu (message menus in threads owner-tested 2026-12-16): seen by the owner (said 2026-12-27)
- [ ] MessageLogger: switch on/off without a restart (not needed for parity: Vencord restarts for any plugin with patches, `pluginRequiresRestart`; would let its unit-tested `undo` be seen on screen)
- [x] Bulk deletes are kept (2026-12-22)
- [x] BetterSessions: the login list (`/auth/sessions`) read through Phoenix's own reader, a seen list kept across restarts (2026-12-18)
- [ ] BetterSessions: ask for the login list on Vinny's own timer (`checkInterval`), click to open Devices
- [ ] RelationshipNotifier: `notices`, click to open the profile
- [ ] Close the gaps in the feature audit ([[Vencord Parity]], "Feature audit"), starting with SilentTyping (`showIcon` default)
- [x] MessageLogger: messages from before Vinny started (2026-12-22, Discord's loaded copy)
- [x] Message row hook (draw-time colours, redraw a row from any thread)
- [x] Context menus: plugin items and taking Discord's out (`menus.rs`, 2026-12-16)
- [x] Slash commands (`commands.rs`, 2026-12-27, [[Research/Command Plugins]]) and profile sections (2026-12-26, [[Research/Profile and Server Plugins]])
- [ ] Next hooks: request layer (Discord's API)

## Build switcher (temporary)
- [x] Starting Discord closes it and asks "Which build do you want to open?": Discord Electron, Discord Phoenix, Vinny. It asks at every start (2026-12-25, `crates/launcher/src/switcher.rs`, [[Code]])
- [x] Taken out (2027-01-01), as planned: take it out again once Vinny is a menu that injects into Phoenix instead of an app of its own (owner, 2026-12-25)

## Vinny notifications
- [x] Stack plugin and updater cards in the bottom-right corner of Discord. Use **Updater → Test Notification** for a timed card or **Preview Update** for an available-release card.
- [x] Show a restart prompt after a successful install or rebuild. The × dismisses it without restarting.
- [x] Let plugins choose a timeout or keep a card visible until dismissed.
- [ ] Open the Updater page directly from the available-release card.
