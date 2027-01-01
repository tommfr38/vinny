# Vinny Installer
`cargo xtask installer` makes `dist/Vinny Installer.app` and `dist/Vinny-Installer.zip`; `cargo xtask release` adds the zip to the release. Code: `crates/installer`.

- One window in the website's colours, with its wordmark and buttons. The page is HTML in macOS's own web view, without scripts or internet. The colours are copied from `site/style.css` (the site isn't in the repo): change both.
- The app carries the loader and the `vinny` command, so nothing is downloaded. Install puts them in Vinny's folder and runs `vinny patch`; Uninstall runs `vinny unpatch` and removes them. Settings and the kept copies of Discord stay. See [[Official Phoenix]].
- Installing removes `source.json`, since that Vinny wasn't built from source. `cargo xtask install` writes it again.

## Getting into Discord's folder
macOS refuses other apps that folder ("Operation not permitted", without asking). An app may enter a folder its user picks in an open panel, and so may the programs it starts **[V, macOS 27.3]**. So the installer opens the panel in the right folder and the user presses Allow. The path comes from the user's home folder, so it's right for everybody. Full Disk Access is only explained if that isn't enough.

## Checked (2027-01-01)
- On a practice copy: install, install again, uninstall (Discord's own signature is valid again), a blocked folder, no Discord, and Discord still open.
- On the real Discord, by the owner: choosing the folder, uninstall and install. The patched app is the same as before, down to its signature.
- Not checked: a Mac that downloaded the zip, and Full Disk Access.

## Before the public release
The app is signed ad hoc, so macOS blocks a downloaded copy until its user allows it under Privacy & Security. Only a Developer ID with Apple's notarization prevents that; the signature then shows the owner's real name.
