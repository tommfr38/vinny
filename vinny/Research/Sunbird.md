# Sunbird: the Phoenix loader on this machine

Sunbird (`tools.sunbird.launcher`, site `assets.sunbird.tools`) is installed at `/Applications/Sunbird.app`. Taking it apart shows it is **already a Vencord-style mod platform for Phoenix**. That makes it both our host and the reference design.

## How the launcher works (`Sunbird.app/Contents/MacOS/sunbird`, a shell script)
1. Reads `launcher.conf` from `~/Library/Application Support/libdiscord/sunbird/` (update channel stable/prerelease, auto_update).
2. Fetches `version.json` and downloads `libphoenix-macos-<arch>.dylib`, checking it with a CRC. A `discord_loaders` map pins older loader releases to older Discord builds, which is how they handle Discord updating faster than they do.
3. Makes an **APFS clone** of `Discord Development.app` at `~/Library/Application Support/Sunbird/Sunbird.app`, strips xattrs, and rebrands the name and icon. The bundle id stays Discord's so login and data keep working.
4. Sets `LSEnvironment.DYLD_INSERT_LIBRARIES = .../libphoenix.dylib` in the copy's Info.plist.
5. **Ad-hoc re-signs** the copy *without the hardened runtime* (otherwise dyld would refuse the injected library).
6. Rebuilds the copy when Discord's binary changes. It kills any non-Sunbird Discord that is running, then `open -a` on the copy.

## What `libphoenix.dylib` contains (version 2026.12.10.1147)
Rust, built with Nix (`phoenix-loader` crate). Its strings show:
- **sunhook**: their own inline function hooker ("cannot be hooked", "is hooked already", "shorter than sunhook's N bytes", a cap on hook count). `sunbird_native_early` runs at load.
- **locators.json**: signatures/offsets used to find Discord functions in each build.
- **JS plugin runtime** on **rquickjs** (QuickJS), with a `phoenix` global: `phoenix.discord`, `phoenix.gateway`, `phoenix.log`, `phoenix.sleep`.
- **wasmtime**: a WebAssembly runtime, probably for sandboxed or compiled plugins.
- **Native plugins** too, behind a scary consent prompt ("Native code can do anything Discord can...").
- Plugin repo, `plugins/` folder, reload-all, **Safe Mode** (start with every plugin off).
- **Sunbird DevTools**: a web console (a local HTTP UI) that runs JS in the plugin runtime and inspects network traffic.
- Themes ("mana theme", `themes.json`). It hooks GPUI theme values, not CSS.
- Settings injected into Discord: staff unlock, developer mode, updates, prerelease channel, patch health.

## What this means for Vinny
Sunbird has already done the hard, fragile part: injection, hooking, and per-build locators. See [[Decisions]] D1.
