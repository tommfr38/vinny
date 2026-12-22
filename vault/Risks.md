# Risks

- **Discord ToS**: client mods break Discord's Terms of Service, as they always have for Vencord. Account action is rare but possible. Vinny avoids self-botting, API abuse, and anything that automates the account. Say so plainly in the README.
- **Staff-gated client**: Phoenix isn't public yet. Running it through unlockers is a grey area beyond normal client mods, and Discord can change or revoke access at any time.
- **Breakage**: every Phoenix update can move hooked functions. Keep the API layer stable and the hooks few. Addresses are per build (`builds/`), found again with the Patch Helper; more string finders are planned.
- **Security**: a mod loader runs inside an app that holds the user's token. Plugins are compiled in, there are no native plugins, and downloads are signed. The ad-hoc signing without hardened runtime weakens macOS protections for that copy of Discord, and users should be told.
- **Host dependency**: gone since 2026-12-13. Vinny runs without Sunbird ([[Decisions]] D18).
- **Patched instructions**: Vinny changes one instruction in Phoenix's Rich Presence check (Streaming), only while CustomRPC runs, and puts it back when CustomRPC stops ([[Decisions]] D25). It's checked before patching ([[Decisions]] D20), but while on it does let through a type Discord's own check didn't allow. Switching happens at runtime (a page remap of one instruction).
- **Rich Presence socket**: CustomRPC talks to Discord's local `discord-ipc` socket like any game would. Only Vinny's own Discord's socket is used (matched by process id).
- **Changing Discord's state**: MessageLogger turns deletes into edits, keeps your own deletes from being dropped, removes messages from Discord's cache (`forget.rs`, on a Vinny thread, because Discord's cache lock aborts on a wrong lock order) and edits Discord's menus (items taken out go through Discord's own drop). Each relies on Discord's types as they are in this build; a hash guard turns the hook off if the function changed.
- **Personal data in Discord's own strings**: menu element ids can contain usernames (`row-mute--<name>`), so menu logs hold counts only ([[Decisions]] D23).
- **Kept messages live in memory**: deleted messages and old versions are held by Vinny while it runs and are gone after a restart, as in Vencord. Deleted message ids (ids only) go to `deleted-messages.json`.
