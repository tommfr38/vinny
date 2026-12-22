# Drive upload: how the media shows in chat

Research for [[Research/FakeNitro Drive Upload]] (step 7, "Shown as media"). Written 2026-12-20 by an agent: web reading plus `curl` against public Drive files (strangers' files found on GitHub; their ids and names are left out on purpose).

> [!warning] Nothing here was seen in Discord yet
> Google's side was measured with `curl` from this Mac. What Discord's fetcher gets from Google, and what Discord draws, is **not** seen. Every "Discord embeds X" line is [G] until the main session posts the test cases at the end.

Tags: **[V]** read in a source or measured with `curl` (Google's side only); **[G]** a guess.

## 1. How Discord decides a link is a picture or a video

From Discord's developer docs, "Link previews" (docs.discord.com/developers/link-previews/overview, read 2026-12-20; the page has no date and says "Link previews are subject to change"):
- A URL that points straight at an image file gives the image alone, with no text. No metadata is needed. [V]
- Image formats: `.png .gif .jpg .jpeg .webp .avif`. [V]
- A direct audio file gives an inline audio player. [V]
- Video, for a **web page**: `og:video` pointing straight at the file, `og:type` `video`/`video.*` (or `twitter:card` `player`), and an `og:image` (the preview frame). Formats `.mp4 .webm .mov`; `og:video:type` only `video/mp4`, `video/webm`, `video/quicktime`. Served over https. If Discord can't measure the file and no size is given, the video is dropped and you get a plain link card. [V]
- **Direct video links are not described in the docs.** That a bare `.mp4` link plays inline is common experience, so [G] for the rule it uses (extension or `Content-Type`).
- Limits, documented for the page fetch: at most 5 redirects, a 2xx answer, at most 50 MB of data, the whole fetch (measuring images and video included) within 10 seconds. [V] That the same 50 MB / 10 s apply to a bare media URL is [G].
- Discord caches a preview for about 30 minutes; a new query string (`?v=2`) refetches. [V] So a link posted before the file is shared or processed may stay a plain link for 30 minutes [G].
- codec-wiki, "Embedding the Un-Embeddable" (published 2023-10-29, updated 2024-08-17): a 50 MiB embed limit for direct video links, no video above 3840×2160, the container must be MP4/MOV/WebM, and "Cloud services like Google Drive or OneDrive will not work". [V that it says so; G that it is true today] **This conflicts with Google's answers below** (a small Drive video is served as plain `video/mp4`), so it is test 1.
- An old support thread ("Make discord recognize gifs without .gif in the image link", support.discord.com/hc/…/360054887811, undated, ~2020): a GIF link with no `.gif` showed only its first frame. [V that it was reported] Drive URLs have no extension, so animated GIFs may show still [G].
- Discord has no Drive integration. A 2021 feature request ("Google Drive videos to auto-play in Discord like YouTube", support.discord.com/hc/en-us/community/posts/1500000677982) quotes Discord saying so in 2019. [V] A Discord community post ("integration of google drive and discord links", …/360070234312) says a Drive GIF link stayed a link. [V that it says so]

## 2. Drive URL forms (measured 2026-12-20)

All with no cookies, from a home connection, once as Discord's crawler user agent (`Discordbot/2.0`) and once plain; the answers were the same. `ID` = the file id.

| URL | What Google answers | Picture inline? | Video inline? |
|---|---|---|---|
| `drive.google.com/file/d/ID/view` | 200 `text/html`, the Drive viewer page. Its tags: `og:title` (the **file name**), `og:type article`, `og:site_name Google Docs`. **No `og:image`, no `og:video`.** [V] | No: a title-only card with the file name [G from the tags] | No |
| `drive.google.com/uc?export=view&id=ID` (and `uc?id=ID`) | 303 → `drive.usercontent.google.com/download?id=ID&export=view` (1 redirect) [V] | Same as the next row [G] | Same as the next row [G] |
| `drive.usercontent.google.com/download?id=ID&export=view` | Small file: 200, the real `Content-Type` (`image/jpeg`, `image/png`, `image/gif`, `video/mp4`), `Content-Disposition: inline`, `Accept-Ranges: bytes` (206 for ranges), `Access-Control-Allow-Origin: *`, **`Cross-Origin-Resource-Policy: same-site`**, `X-Content-Type-Options: nosniff`, `Cache-Control: private, max-age=0`. Original bytes. HEAD works. [V] | Likely for small images [G] | **The best candidate**: plain `video/mp4`, ranges work [G that Discord takes it] |
| `…/download?id=ID&export=download` (and `uc?export=download`) | Same, but `Content-Disposition: attachment; filename="<name>"`. [V] | Maybe; "attachment" may stop it [G] | Maybe [G] |
| Big file, either `export=` | **The virus-scan page**: 200 `text/html`, "Google Drive can't scan this file for viruses. <name> (76M) is too large…", a form with `confirm=t` and a `uuid`. Seen at 76 MB, 179 MB, 225 MB; **not** at 44 MB. So the limit lies between 44 and 76 MB (Google's help used to say 100 MB). [V] | No: an HTML page with no tags → plain link [G] | No [G] |
| `…/download?id=ID&export=view&confirm=t` | Skips the scan page: 206 with the file. On a big **zip** it came back `application/octet-stream` and `attachment`. For a big **mp4**, not tested (no public big mp4 found). [V for zip] | — | Unknown: needs a big mp4 [G] |
| `lh3.googleusercontent.com/d/ID` | **Images:** 200 with the image, `inline;filename="<name>"`, `Cache-Control: private, max-age=86400`, CORS `*`, **no** CORP header. Re-rendered to at most 1600 px on the long side (a 1800 px GIF came back 1600 px, still animated, and *bigger*). **Videos: a JPEG still frame** (1600×900), not the video. **Other files: 404.** No redirect. [V] | **Yes, likely** [G] | No: a still only |
| `lh3.googleusercontent.com/d/ID=s0` | The original bytes, byte-identical. [V] | Likely [G] | No |
| `lh3.googleusercontent.com/d/ID=w1000` (`=sN`, `=wN-hN`) | Resized (a GIF stays animated). [V] | Likely, small and fast [G] | No (still frame) |
| `drive.google.com/thumbnail?id=ID&sz=w1000` | 302 → `lh3.googleusercontent.com/d/ID=w1000`. [V] | As lh3 [G] | No |
| `lh3…/d/ID=dv`, `=m18`, `=m37` | 404 (Photos' video suffixes don't work for Drive). [V] | — | No |
| `lh3…/d/ID.jpg` | 400. A hint after `?` or `#` (`?x=.jpg`) is ignored by Google: 206 with the image. Same for `usercontent…&f=.mp4`. [V] | Test: an extension hint may help Discord [G] | Test [G] |

Other facts:
- **Sharing.** All of this needs "anyone with the link can view" [V, every source]. Old files shared before Google's 2021 resource-key change need `&resourcekey=…` [V: the lh3 link-generator note]; a file Vinny uploads now has none [G].
- **Popular-file quota.** A much-opened public file gets "Too many users have viewed or downloaded this file recently" for up to 24 h; Google publishes no number (Google Drive Help "Download a file", answer 2423534, read 2026-12-20; forum reports 2019–2023). [V that it exists] Discord's proxy caches images, so viewers don't each hit Google [G]; a video played from the original URL would [G].
- **Since 2024 Google keeps changing this.** AppSheet's help (answer 14453216) says from 2024-01-02 Google changed how Drive files are reached and `drive.google.com` URLs aren't supported for showing images; forum threads from 2024 report `uc?export=view` breaking and `thumbnail?id=` / lh3 working; a Google Groups thread from 2026-02 says lh3 is "no longer supported" by Google. [V that they say so] None of these forms is a documented API. Expect breakage [G].
- **Processing lag.** A video's lh3 still and a fresh upload's thumbnail are made by Drive after the upload; how long it takes wasn't measured [G].

## 3. Video

- No Drive URL gives an `og:video` page. The only direct video is `drive.usercontent.google.com/download?id=ID&export=view` (and only below the scan limit, 44–76 MB). [V]
- So for people without Vinny, a video plays inline only if Discord unfurls that bare URL as a video. Unknown: codec-wiki says Drive doesn't work, but the answer is a plain `video/mp4`. Test 1. [G]
- Above ~50 MB Discord likely refuses anyway (its 50 MB fetch limit), and above the scan limit Google gives HTML. The feature only fires for files **over** the user's upload limit (10 MB without Nitro), so many videos will be in the 10–50 MB band, and some above. [G]
- **What Vinny could do for Vinny users** (all [G], not traced in the binary):
  - Phoenix can draw video: gpui-pre's `elements/video.rs`, the chat tile ids `video`, `embed-player`, `hidden-player`, `chat-video` `+0x553d478`; video embeds go through `embed-player` ([[Research/MessageLogger Media]] § Elements, stable 2.0.101652).
  - A message's embeds are the list at message `+0xc0` (count `+0xc8`, 0x3a8 bytes each; type `String` at `+0x30`, link at `+0x390`) ([[Research/FakeNitro Transform]]). The embed's `video` and `thumbnail` fields are not mapped yet.
  - **Option A (preferred): add an embed.** Write a `video` embed (video URL = the Drive `export=view` URL, thumbnail = the lh3 still) into Discord's cached message, the way `crates/loader/src/link_stickers.rs` adds stickers: once, in the main preparer, on the main thread, from Discord's allocator, old list left alone. Edits send only the text, so an added embed is not sent back. [V for edits sending the text: link_stickers.rs; G that embeds are never sent back]
  - **Option B: rewrite Discord's own embed.** If Discord makes an image embed (lh3 still) or a link card, change it into a video embed. Same writing rules.
  - **Not an attachment.** Discord's "Remove Attachment" sends back the attachment list of your own cached message ([[Research/MessageLogger Media]]), so a fake attachment could be sent to the server.
  - Unknown: whether Phoenix plays a non-Discord URL directly, or only Discord's `media.discordapp.net` proxy URL (which Vinny can't sign). Whether the player needs range requests (Google gives them). Whether `Cross-Origin-Resource-Policy: same-site` matters to a native player (it shouldn't: it's a browser rule) [G].
  - Privacy: a Vinny user's client would fetch from Google directly, so Google sees their IP. Discord's proxy hides it for everyone else. Say so in the setting.
  - Size: a 2 GB video streamed from Google with range requests is fine for a native player [G]; but above the scan limit the plain URL gives HTML, so Vinny's drawn player needs `&confirm=t` [V that it skips the page].
- **D25:** this drawing must live in the Drive upload feature itself. It must not need `transformEmojis` or `transformStickers` on, nor FakeNitro's emoji bypass.

## 4. Recommendation (to confirm with the tests)

What to put in the message, per kind [G until tested]:
- **Image (PNG/JPEG/WebP):** a bare `https://lh3.googleusercontent.com/d/ID` link. Google answers it directly (no redirect) with the image, and Discord hides a lone image link's text when it draws the picture ([[Research/FakeNitro Transform]]: "A lone image link's text is hidden by Discord when its picture is drawn"). If Discord refuses big originals, use `=s2048` (resized, small).
- **GIF:** `lh3…/d/ID=s0` (original) or plain `/d/ID`; check whether it animates without a `.gif` in the URL.
- **Video:** a bare `https://drive.usercontent.google.com/download?id=ID&export=view` link (direct, `inline`, `video/mp4`). If Discord won't play it, people without Vinny see a link (or a still, with the lh3 form); Vinny users get the player Vinny draws (§ 3). Above the scan limit add `&confirm=t`.
- **Other files:** `https://drive.google.com/file/d/ID/view`: a card with the file name, the best a non-Vinny user can get.
- **Bare URL, not a masked link.** A lone bare media link gets its text hidden by Discord, so non-Vinny users see just the picture. A masked link (`[name](url)`, like FakeNitro's `useHyperLinks`) shows the name *and* still gets the embed [G for Drive]; it's nicer for "other files" and as a fallback for video. Two traps: a file name ending in `.mov`, `.zip` and other real top-level domains may turn the label itself into a link [G], and a masked link with a name that looks like a URL may be refused by Discord [G]. Never `<url>`: that turns embeds off.
- **Timing:** post only after the upload is done **and** the sharing permission is set; a failed unfurl is cached ~30 min. Vinny could edit the message to a new query string (`&v=2`) to refetch [G].

## Test cases for the main session

Upload **your own** test files to a Drive you control, share each "anyone with the link can view", and post in #test-channel only. For each: what the regular Discord (no Vinny) shows, whether the embed appears, whether it **plays/animates** (a separate check from "an embed appeared"), and whether the link text is hidden. Note also the embed's type from the client if visible.

| # | URL form | File | Size |
|---|---|---|---|
| 1 | `drive.usercontent.google.com/download?id=ID&export=view` | MP4 (H.264) | ~5 MB |
| 2 | same | MP4 | ~20 MB |
| 3 | same | MP4 | ~45 MB |
| 4 | same | MP4 | 60–80 MB (scan page expected) |
| 5 | same + `&confirm=t` | MP4 | 60–80 MB and >100 MB |
| 6 | same + `&f=.mp4` | MP4 | ~20 MB |
| 7 | `…&export=download` | MP4 | ~20 MB |
| 8 | `drive.google.com/uc?export=view&id=ID` (one redirect) | MP4 | ~20 MB |
| 9 | `lh3.googleusercontent.com/d/ID` | MP4 (expect a still) | ~20 MB |
| 10 | `drive.google.com/file/d/ID/view` | MP4 | ~20 MB (expect a title card) |
| 11 | `lh3.googleusercontent.com/d/ID` | JPEG | ~1 MB, and >10 MB |
| 12 | `lh3…/d/ID=s0` | JPEG | >10 MB |
| 13 | `lh3…/d/ID=s2048` | JPEG | >10 MB |
| 14 | `drive.usercontent…&export=view` | JPEG / PNG | >10 MB, and ~30 MB |
| 15 | `lh3…/d/ID` and `=s0` | animated GIF | >10 MB (animates?) |
| 16 | `drive.usercontent…&export=view` and `…&f=.gif` | animated GIF | >10 MB |
| 17 | `drive.google.com/file/d/ID/view` | JPEG | any (title card expected) |
| 18 | `[photo.jpg](lh3…/d/ID)` and `[clip.mp4](usercontent…)` | JPEG, MP4 | small; check label and embed |
| 19 | Best image form, posted at once after upload vs a minute later | JPEG | >10 MB |
| 20 | Best video form, posted at once vs a minute later | MP4 | ~20 MB |

## Sources
- Discord developer docs, Link previews overview, docs.discord.com/developers/link-previews/overview (and `.md`), read 2026-12-20, undated.
- codec-wiki, "Embedding the Un-Embeddable", codec-wiki.pages.dev/blog/embedding-the-un-embeddable, 2023-10-29, updated 2024-08-17.
- Discord support community: "Google Drive videos to auto-play in Discord like YouTube" (…/1500000677982, 2021); "integration of google drive and discord links" (…/360070234312); "Make discord recognize gifs without .gif in the image link" (…/360054887811).
- Google Drive Help, "Download a file" (answer 2423534), read 2026-12-20.
- AppSheet Help (answer 14453216): the 2024-01-02 Drive access change.
- Google Groups, google-apps-script-community (2026-02): lh3 recommended, and called unsupported.
- `modde-sources` crate source (docs.rs, `gdrive/mod.rs`): `drive.usercontent.google.com/download?…&confirm=t` skips the scan page.
- MS Fabric and Google dev forum threads (2024): `uc?export=view` → `drive.usercontent` redirect, `thumbnail?id=…&sz=w1000` working.
- `curl` measurements of Google's side, 2026-12-20 (this note, § 2).
