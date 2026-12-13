# Claude handoff · 13 December 2026

**Start here.** Vinny 0.2.0 is installed on macOS 27.2.1, running on stable Discord Phoenix 687742 without Sunbird. The outstanding question is whether a real screen share works after the permissions fix.

## Screen sharing

**macOS granted screen recording to `com.tommfr38.vinny`.** At 17:14:24 local time, multiple macOS privacy service records for this specific ID and `kTCCServiceScreenCapture` returned `Allowed (System Set)`. The earlier `screen recording allowed=false` in Vinny’s loader log came from the initial request at 17:08:21. Microphone and camera both returned true in the loader log. No live stream was started to test delivery or system sound.

1. Ask whether the owner can now see the windows and screens in Discord’s sharing picker. Let the owner choose what to broadcast and to whom. If it works, leave permissions alone.
2. If the picker still reports denial, check the running app’s ID and current macOS permission result. Quit and reopen **Vinny** after a grant when the owner is ready. Restarting disconnects calls.
3. Preserve regular Discord’s permissions. The owner explicitly declined removing Discord’s entry. The separate Keystroke Receiving prompt concerns Input Monitoring. We recommended Deny for screen sharing. The owner’s selection is unknown.

### Why the change was needed

The old clone reused the owner's own client with a different signature. macOS rejected it against Discord’s saved screen recording requirement. Even the app picker initially wrote a grant against Discord’s ID. The launcher now gives the clone its own bundle ID and code signing identifier, checks its signature before replacement and includes the ID in the rebuild stamp. Keep this identity stable. The original Discord app remains untouched.

The Desktop shortcut points to `~/Library/Application Support/Vinny/Vinny.app`. For a normal launch with the Phoenix version check, run

```sh
"$HOME/Library/Application Support/Vinny/vinny"
```

If permission setup is needed again, quit Vinny first and append `--request-permissions` to that command. The launcher sets `VINNY_REQUEST_PERMISSIONS=1` for one launch. See `crates/launcher/src/main.rs`, `crates/loader/src/lib.rs`, and `crates/loader/src/permissions.rs`. AVFoundation asks for mic and camera sequentially, then CoreGraphics checks and requests screen access. This starts no recording. The owner may need to approve prompts directly.

## Notifications and updater

- Cards belong **inside Discord**, 16 points from the bottom and right edges of its window. Verified the available card in Vinny and tested resizing in the standalone AppKit check. The desktop preview was removed. Use **Vinny Settings → Updater → Preview Update** for the persistent available card, or **Test Notification** for a five-second example.
- `crates/loader/src/notifications.rs` and `notifications/mac.rs` manage the main-thread AppKit stack. Up to three cards appear at once. The updater has the bottom slot. `Effect::Notify` takes `timeout: Option<Duration>`. None waits for dismissal. Toast lasts three seconds. See [[Handoff Plugins]] for individual settings.
- Startup checks are on, auto-install is off. A newer release shows “A Vinny update is available” with directions to Updater. Only a successful signed install or source rebuild shows **Vinny has updated!** / **Click me to restart**. The body restarts Discord. × dismisses without restarting. No timeout. The available card does not navigate yet.
- Recent GitHub checks returned 404. The request to the latest release endpoint is unauthenticated and the repository is private or lacks a visible release. Source checks and rebuilds use local Git separately. The preview does not verify a live release installation.

## Working tree and checks

**Changes are local and uncommitted** on `master`, based on `ed9027a`. Preserve the working tree. Run `git status --short -uall` before reviewing. A plain diff omits new files, including `crates/loader/examples/notification_check.rs`, `src/notifications.rs`, `src/notifications/mac.rs` and `src/permissions.rs` under the loader. Dependencies and Cargo.lock changed. Keep Obsidian’s own plugin files ignored.

```sh
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
cargo xtask test
cargo run -p vinny-loader --example notification_check
```

The notification build passed 181 tests and five native checks. The window test passed with simulated restart. After the permission changes, the launcher and loader suites passed again (46 passed, one signed-release test ignored), and the release build installed and started. No push or release was made.

## Project context

Latest runtime log reports **4 of 58** started. [[Vencord Parity]] counts 57 Vencord ports. BetterSessions, RelationshipNotifier, SilentTyping and CustomRPC work natively. **No CustomRPC profiles** by owner choice. Keep one status and Reset all. Longer settings popups still need scrolling. See [[Home]], [[Roadmap]], [[Handoff Settings Pages]], [[Decisions]] and [[Log/2026-12-13]].

Avoid driving the owner’s Discord UI while they are using it. An earlier session may have changed two Discord notification preferences. See the day log before touching those settings.
