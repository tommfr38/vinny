# Loading into the official Phoenix

2027-01-01, stable 2.0.102170. Code: `crates/launcher/src/official.rs`, `crates/loader/src/discord_updates.rs`. Decision: [[../Decisions]] D36. **[V]** read in the files, **[L]** seen running, **[G]** a guess.

## How Discord installs and starts it
- `/Applications/Discord.app` is a small launcher. Phoenix is in `~/Library/Application Support/discord/phoenix-<version>/Discord.app`, Electron in `app-<version>`. **[V]**
- The launcher starts Phoenix in its own process (exec), so `LSEnvironment` in Phoenix's Info.plist never applies: `DYLD_INSERT_LIBRARIES` put there did not arrive. **[L]** `Vinny.app`'s method can't work here.
- `open --env KEY=VALUE -a Discord --args --distribution=phoenix` does reach Phoenix. The research `VINNY_*` variables use that. **[L]** `--distribution` is for one start: `launcher_settings.toml` keeps the user's choice. **[L]**
- Phoenix has the hardened runtime and no exception for foreign libraries, so nothing loads into it without signing it again. **[V]**

## What `vinny patch` does
1. Checks that the app is complete and signed by Discord; keeps an untouched copy in `reference/stable-<version>` and checks that copy too.
2. On a copy: adds `LC_LOAD_WEAK_DYLIB` with Vinny's library to the executable, writes `Contents/Resources/vinny-patched`, signs without the hardened runtime.
3. Swaps the copy in. `vinny unpatch` swaps Discord's own build back (every `phoenix-*`).

Weak: with the library gone, Discord starts plain. **[L]** Both commands work while Discord is open; the change shows at its next start. **[L]** (`unpatch` was seen while open, `patch` of a new build too.)

## Discord's updates
Tested with a real one, from 2.0.101989 (patched) to 2.0.102170: **[L]**
- The small delta doesn't fit the patched files. Discord's updater says "the engine's delta failed to install; taking the full package" and downloads all of it (307 MB instead of 7.5 MB). Every update costs that.
- Vinny, running inside Discord, looks for a new `phoenix-*` every 5 s and runs `vinny patch --wait`. It took 4 s. The next start was the new build with Vinny.
- A LaunchAgent can't do this: macOS refuses it Discord's folder ("Operation not permitted").
- **Gaps:** an update that arrives while Vinny isn't running, or a restart within those seconds, starts without Vinny. `vinny` puts it back. Discord's own "restart to update" button wasn't tried.

## What it costs
- **You sign in once more.** Discord keeps the sign-in in a keychain group only apps signed by Discord can read. The old sign-in stays there: after `unpatch` Discord was signed in again. **[L]**
- **Krisp is off**: "host not verified as signed by Discord", so Noise Suppression offers Standard. **[L]**
- macOS keeps the permissions Discord already had: see below.
- **Without a Developer ID** Vinny makes a certificate on that Mac, once, and signs every patch with it (`crates/launcher/src/identity.rs`, files in `signing/` in Vinny's folder). The keychain then sees the same app each time.
  - Tried in a throwaway keychain with prompts off: signed ad hoc, a second build is refused (`-25293`); with the same certificate it reads the item. **[L]** Two patches of a practice copy had the same requirement. **[L]**
  - Not tried: a real sign-in kept through a Discord update on such a Mac. **[G]**
  - An ad hoc signature with a fixed requirement also works, but any app could then claim to be Discord. Not used.

## Discord can tell
Phoenix has code that sorts installs into `injected`, `repackaged`, `renamed`, `signer_unknown`, `sideloaded` and `tampered`, knows other mods by name, and names foreign libraries (`integrity_outside_names`). The strings around it belong to crash reports. **[V]** Whether it is sent at other times, or has consequences for an account, isn't known. It doesn't stop Discord from starting. **[L]** `Vinny.app` is equally visible. Vinny doesn't hide from it. See [[../Risks]].

## Signed in (2027-01-01, evening)
- Both accounts sign in and stay signed in across two restarts; Vinny's settings pages and its Plugins page are there. **[L]**
- **A keychain prompt:** signed in, Phoenix asks macOS for "discord Safe Storage", the Electron client's key, made by the app Discord signed. macOS asks the user, because this app has another signature. Both accounts were connected before it was answered. **[L]** What Phoenix wants it for is probably its copy of Electron's settings (`electron-sync`). **[G]** Whether everything works after Deny isn't known.
  The owner chose Always Allow; it didn't come back at the next start. **[L]**
- **"Relaunch Discord" works.** **[L]** It clashed with the build switcher, which closed the restarted Discord; the switcher is taken out.
- **Plugins seen:** ClearURLs (a tracker taken out of a sent link), MessageLogger (a deleted message stays, red), ReadAllNotificationsButton, ServerListIndicators, PinDMs, GameActivityToggle. All 20 that are on start. **[L]**
- **Voice:** joins, and the microphone hears (Discord's log: levels move, `vadSpeaking` true). No audio packet went out; probably because nobody else was in the channel. **[G]** Standard noise suppression, Krisp off. **[L]**
- **Permissions:** macOS counts this Phoenix as `/Applications/Discord.app` (the "responsible" program in its log), because Discord's launcher started it, so Discord's old grants count. Microphone: allowed without a question. Screen recording: allowed, and the picker shows other windows; a macOS pop-up came up at the same moment and was left to the owner. **[L]**

## Not seen yet
A call with somebody else, the camera, an actual screen share, and what happens without the keychain key (Deny).

## Vencord puts Discord back on Electron
Vencord's required plugin BlockPhoenix calls `selectLauncherDistribution("app")` at every Electron start, unless "Block Discord Phoenix" is off in Vencord's settings (it is on by default). So with Vencord in Electron, choosing Phoenix in Discord's settings doesn't last. **[G]** (read in its source; the launcher's setting was `"app"` after each start) `vinny` still works: it passes `--distribution=phoenix`. Electron must be closed first, or macOS only brings it forward; `vinny` says so since 2027-01-01. The build switcher hid this until it was taken out.
