# FakeNitro: Drive upload (the original plan; built 2026-12-20)

Owner's design, 2026-12-20. **Built and tested on screen the same day**, on a paid and a free account ([[Log/2026-12-20]], [[Roadmap]]). How it was built: [[Research/Drive Upload Google]], [[Research/Drive Upload Phoenix]], [[Research/Drive Upload Embeds]]. The plan below is kept as written. Vinny-only (Vencord has nothing like it). Vinny is a consumer product, so this is built for every user, not for the owner's account.

## What the user sees

1. **Settings.** FakeNitro's settings get a button **"Connect my Drive"**. The user signs in to Google; the button then says **"Disconnect"**.
2. **Too big.** The user attaches a file over their upload limit. Discord's own "too big" popup appears as usual.
3. **Extra button.** Only while a Drive is connected, that popup gets one more button: **"Upload and Send from Drive"**.
4. **Upload starts.** Pressing it starts uploading the file to the user's Drive. The popup waits for the first answer from Google that isn't an error (at most 5 seconds), then closes.
5. **Back to the message.** The user can still edit the message and the file, then send.
6. **Queued.** If the upload hasn't finished when they press send, the message waits in a queue and goes out once the upload is done.
7. **Shown as media.** Photos and videos show in the chat as the picture or video itself, so nobody has to click a Drive link. Other files go as a link.

## Open questions for when this starts

- **Embedding.** Discord only shows a picture or video inline for a direct media link. A Drive share link shows a preview card, not the media. Find out:
  - whether a Drive direct-download link embeds in Discord (likely not for videos, nor for big files);
  - whether Vinny should draw the media itself for Vinny users (as `transformEmojis` does for emoji links);
  - what people without Vinny see.
- **Google sign-in for a public app.**
  - Vinny needs its own Google Cloud project and OAuth client. The owner creates these, as only they can accept Google's terms.
  - Use the desktop sign-in flow with PKCE.
  - Ask only for `drive.file` (Vinny sees only the files it uploaded).
  - Check what Google's app review asks for before release (brand verification; scope review).
- **Sharing.** Each upload needs "anyone with the link can view", or nobody in the chat can open it. Say so in the settings so users know.
- **Where the token lives.** Keep it in the macOS Keychain, never in `storage.json`. "Disconnect" revokes the token at Google and deletes it.
- **Discord's side.** Find hooks for:
  - Discord's "too big" popup (to add the button);
  - the attachment's file path (to upload it);
  - holding a send until the upload finishes. The send hook can already hold a message; see "Hold on!" in [[Research/FakeNitro Hold On]].
- **Limits.** Handle these:
  - large files (resumable uploads);
  - an upload that fails after the popup closed (tell the user, and keep the message);
  - quitting Vinny while a message is queued.
- **On its own.** Per D25, it lives inside FakeNitro's settings. It must work with FakeNitro's emoji and sticker bypasses switched off.
