# Vinny

A client mod for **Discord Phoenix** (Discord's native Rust client), written **100% in Rust**. It gets into Phoenix with **its own launcher, loader and hook engine**; no Sunbird needed.

**Vinny is made mostly with AI** (Anthropic's Claude). Most plugins are ports of plugins from [Vencord](https://github.com/Vendicated/Vencord), by Vendicated and contributors; the ideas and original code are theirs.

- **Vinny Settings** inside Discord's own settings: Vinny, Plugins, My Plugins, Themes, Updater, Backup & Restore and Patch Helper. Plugins can also be searched, switched and set up from the terminal.
- **133 plugins** (all work, see [Plugin settings](#plugin-settings)), 132 of them ports of Vencord's: AccountAge, AccountPanelServerProfile, AddAttachments, AlwaysAnimate, AlwaysExpandRoles, AlwaysTrust, AnonymiseFileNames, AutoDNDWhilePlaying, BetterFolders, BetterGifAltText, BetterGifPicker, BetterRoleContext, BetterRoleDot, BetterSearch, BetterSessions, BetterUploadButton, BetterYouTubeEmbeds, BiggerStreamPreview, BlurNSFW, CallTimer, CharacterCounter, ClearURLs, ColorSighted, CopyEmojiMarkdown, CopyFileContents, CopyUserURLs, CustomCommands, CustomIdle, CustomRPC, Dearrow, DirectFileDownload, DisableCallIdle, DontRoundMyTimestamps, EditUsers, Experiments, ExpressionManager, FakeNitro, FakeProfileThemes, FavoriteEmojiFirst, FixImagesQuality, ForceOwnerCrown, FriendInvites, FullSearchContext, GameActivityToggle, GifPaste, GifProviderSwitcher, HideMedia, IgnoreActivities, iLoveSpam, ImageFilename, ImageLink, ImageZoom, IrcColors, JumpToTop, KeepCurrentChannel, LoadingQuotes, MemberCount, MentionAvatars, MessageClickActions, MessageLatency, MessageLinkEmbeds, MessageLogger, MoreQuickReactions, MusicRichPresence, MutualGroupDMs, NewGuildSettings, NoBlockedMessages, NoF1, NoMaskedUrlPaste, NoOnboardingDelay, NoPendingCount, NoProfileThemes, NoReplyMention, NoServerEmojis, NotificationVolume, NoTypingAnimation, NoUnblockToJump, OnePingPerDM, OpenInApp, PermissionsViewer, petpet, PictureInPicture, PinDMs, PlainFolderIcon, PlatformIndicators, PreviewMessage, QuickMention, QuickReply, ReadAllNotificationsButton, RelationshipNotifier, ReplaceGoogleSearch, ReplyTimestamp, RevealAllSpoilers, ReverseImageSearch, ReviewDB, RoleColorEverywhere, SecretRingToneEnabler, SendTimestamps, ServerInfo, ServerListIndicators, ShikiCodeblocks, ShowAllMessageButtons, ShowConnections, ShowHiddenChannels, ShowHiddenThings, ShowMeYourName, ShowTimeoutDuration, SilentMessageToggle, SilentTyping, SortFriendRequests, SpotifyControls, SpotifyShareCommands, StickerPaste, StreamerModeOnStream, SuperReactionTweaks, TextReplace, Translate, TypingIndicator, TypingTweaks, Unindent, UnsuppressEmbeds, UserMessagesPronouns, UserVoiceShow, ValidReply, ValidUser, VcNarrator, ViewIcons, ViewRaw, VoiceChatDoubleClick, VoiceDownload, VoiceMessages, VolumeBooster, WhoReacted. Progress on all 168 of Vencord's plugins is tracked in `vault/Vencord Parity.md`.
- **Plugins by anybody**: add a `.wasm` file under My Plugins. They run in a closed box, without files, internet or your login. Make your own with the [Vinny Plugin Guide](docs/Vinny%20Plugin%20Guide.md).
- **Your branding**: `icons/` are the sources; `cargo xtask icons` removes the black background and writes `icons/out/` plus the small copies embedded in the plugin.

> Client mods break Discord's Terms of Service. Phoenix is staff-only and unreleased. Use at your own risk.

## Setup
Vinny builds with rustup's stable toolchain (macOS on Apple Silicon):
```sh
brew install rustup
rustup toolchain install stable                    # rust-toolchain.toml pins this
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"   # xtask also finds it on its own
```

## Develop
```sh
cargo xtask test      # core/plugin tests, hook engine tests, native core check
cargo xtask install   # the loader and the `vinny` launcher → ~/Library/Application Support/Vinny
cargo xtask installer # "Vinny Installer.app" and its zip → dist/
```
Start Discord with Vinny using `"$HOME/Library/Application Support/Vinny/vinny"`. The first time, it puts Vinny in the Phoenix that Discord downloaded (`vinny patch`), and Discord asks you to sign in once more. `/Applications/Discord.app` isn't changed. To get Discord's own Phoenix back, run `vinny unpatch`.

While Vinny is in it, Phoenix has Vinny's signature instead of Discord's: Krisp noise suppression is off, Discord's updates download in full, and Discord can tell that the app was changed.

### macOS permissions

Discord keeps the macOS permissions it already had. To request microphone, camera and screen sharing permissions, quit Vinny and run

```sh
"$HOME/Library/Application Support/Vinny/vinny" --request-permissions
```

This requests consent without starting a recording. If you already declined a prompt, open **System Settings → Privacy & Security** and enable **Discord** under the relevant category. macOS may require you to reopen Vinny after granting screen recording access.

## Plugin settings

Plugin settings are in Discord: User Settings → Vinny Settings → Plugins.

For the terminal menu, run `cargo run -p vinny-launcher -- menu` from the repo or use `vinny menu` after installing the updated launcher. Enter one command per line. Each command also works directly as `vinny <command>`.

```text
plugins privacy
settings RelationshipNotifier
enable RelationshipNotifier
set RelationshipNotifier friends off
reset RelationshipNotifier friends
quit
```

Search matches names, categories and descriptions. Use `settings NAME` to see keys, defaults and valid choices. For multiline values, pass a quoted argument to `vinny set` from the shell. The updated loader picks up saved changes within its normal two-second polling cycle.

**On** records your preference. **Available** means the plugin can start on the native host. All 78 are. `vinny plugins` shows the current list.

LoadingQuotes shows only when Discord has a loading screen, which it skips when it can start from its cache. FixCodeblockGap isn't ported: this Discord has no such gap.

PinDMs puts DMs and group DMs in categories of your own above "Direct Messages": right click a DM, then Pin DMs. A category can be renamed, coloured, moved, collapsed and deleted from its header. Pins stay on this Mac, separate for each account.

ShowHiddenChannels lists the channels you can't view as "No Access". Discord no longer sends their names, so neither Vencord nor Vinny can show them, and a click opens a locked page, never messages. The page shows what Discord does send: the channel's type, category, creation date and, for a voice channel, who is connected.

Start command details: (`--probe` to count calls at Vinny's hook points). Logs: `~/Library/Application Support/Vinny/loader.log`.

Vinny is **not** a Sunbird plugin: it gets into Phoenix with its own loader and hooks (`crates/launcher`, `crates/loader`, `crates/hook`). Its features are being moved onto those hooks one at a time; see `vault/Roadmap.md`.

## Layout
- `wit/sunbird.wit`: Sunbird's plugin interface (`sunbird:plugin@0.1.0`), recovered by merging the WIT embedded in all 70 of Sunbird's published plugins
- `crates/vinny/src/core.rs`: plugin runtime behind a `Host` trait (tested natively)
- `crates/launcher/src/`: `main.rs` makes and starts the Vinny copy of Discord, `settings.rs` handles the terminal menu and settings commands
- `crates/loader/src/`: the part that runs inside Discord. `settings_menu.rs` and `settings_page.rs` draw Vinny Settings; most other files are one hook or feature each (see `vault/Code.md`)
- `crates/installer/src/`: the window that installs and uninstalls Vinny
- `crates/hook/src/`: finds Discord's functions and hooks them
- `crates/vinny/src/plugins/`: built-in plugins; register new ones in `mod.rs`
- `crates/vinny/src/menu.rs`, `themes.rs`: the Vinny menu and theme settings (pure, tested)
- `crates/xtask/` runs tests, installs the launcher and loader, and processes icons
- `crates/loader/src/check.rs` checks gateway delivery outside Discord
- `vault/`: design notes in Markdown (start at `Home.md`)

## Writing a plugin
```rust
use crate::core::{Config, Ctx, Decoration, Plugin, Slot};

pub struct Example;
impl Plugin for Example {
    fn name(&self) -> &'static str { "Example" }
    fn description(&self) -> &'static str { "..." }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.decorate(0, Slot::AuthorName, 0) // removed automatically on stop
    }
    fn render(&self, _tag: u16, user: u64, _now_ms: u64, _cfg: &Config) -> Option<Decoration> {
        Some(Decoration { text: format!("#{}", user % 100), color: None })
    }
}
```

Hooks a plugin can use through `Ctx`: `decorate`, `hook_send`, `intercept`, `command` (with async Discord requests via `Outcome::Request`; menu and message actions can do the same with `Effect::Request`), `menu_action`, `message_action`, `message_clicks`, `subscribe` (gateway events), `tweak`. Settings come from `options()` and show up in the Vinny menu automatically. Everything a plugin registers is released when it's turned off.

## Cannot add

- Unlocked streaming quality to FakeNitro
