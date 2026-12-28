//! BetterYouTubeEmbeds (port of Vencord's): no ads in YouTube's embedded player, and videos whose
//! owner blocks embedding play. The loader hands the scripts to Discord's player page
//! (`crates/loader/src/youtube_embeds.rs`). `vault/Research/BetterYouTubeEmbeds.md`.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct BetterYouTubeEmbeds;

impl Plugin for BetterYouTubeEmbeds {
    fn name(&self) -> &'static str { "BetterYouTubeEmbeds" }
    fn description(&self) -> &'static str { "Block ads & bypass UMG blocks" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("betterYoutubeEmbeds.desktop") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "fixBlockedEmbeds", title: "Fix Blocked Embeds", description: "Restore videos blocked from displaying in Discord, for example by UMG", kind: OptKind::Bool(true) },
            Opt { key: "blockAds", title: "Block Ads", description: "Blocks ads in YouTube embeds. Video may take some seconds to load, due to YouTube's anti-ad measures", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        if ctx.config.bool("fixBlockedEmbeds") { ctx.tweak("youtube-fix-blocked")?; }
        if ctx.config.bool("blockAds") { ctx.tweak("youtube-block-ads")?; }
        Ok(())
    }
}

/// Vencord's `playerFilter.js`: takes the ads out of what YouTube answers its own player.
pub const FILTER: &str = r#"/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

(() => {
    // Vinny: Vencord's extension manifest names these pages.
    if (!/^https:\/\/www\.youtube(?:-nocookie)?\.com\/embed\//.test(location.href)) {
        return;
    }

    const installed = Symbol.for("Vencord.YoutubeAdblock");
    if (window[installed]) {
        return;
    }
    window[installed] = true;

    const playerUrl = `${location.origin}/youtubei/v1/player`;
    const resolveUrl = `${location.origin}/youtubei/v1/navigation/resolve_url`;
    const adFields = ["adPlacements", "playerAds", "adSlots"];
    const readText = Response.prototype.text;
    const readJson = Response.prototype.json;

    function matchesEndpoint(url, endpoint) {
        return url === endpoint || url.startsWith(`${endpoint}?`);
    }

    function isPlayerResponse(url) {
        return matchesEndpoint(url, playerUrl) || matchesEndpoint(url, resolveUrl);
    }

    function removeAds(data) {
        // resolve_url prefetches the player response inside the watch endpoint
        const prefetchedPlayer = data?.endpoint?.watchEndpoint?.unserializedPrefetchData?.playerResponse;
        if (prefetchedPlayer) {
            return removeAdFields(prefetchedPlayer);
        }

        return removeAdFields(data);
    }

    function removeAdFields(data) {
        if (!data || typeof data !== "object") {
            return false;
        }

        let changed = false;
        for (const field of adFields) {
            if (Object.hasOwn(data, field)) {
                delete data[field];
                changed = true;
            }
        }
        return changed;
    }

    Response.prototype.text = async function () {
        const text = await readText.call(this);
        if (!isPlayerResponse(this.url)) {
            return text;
        }

        try {
            const data = JSON.parse(text);
            if (removeAds(data)) {
                return JSON.stringify(data);
            }
        } catch {
            // Let the player handle errors in the original response.
        }

        return text;
    };

    Response.prototype.json = async function () {
        const data = await readJson.call(this);
        if (isPlayerResponse(this.url)) {
            removeAds(data);
        }
        return data;
    };
})();"#;

/// Vencord's `recoverEmbed.js`: a video that may not be embedded is opened on youtube-nocookie.com.
pub const RECOVER: &str = r#"/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

(() => {
    // Vinny: Vencord's native.ts asks for these pages, and runs this once they have loaded.
    if (!/^https:\/\/www\.youtube(?:-nocookie)?\.com\/embed\/[\w-]{11}(?:[?#]|$)/.test(location.href)) {
        return;
    }
    addEventListener("load", () => {
        const embed = window.ytcfg?.get("PLAYER_VARS")?.embedded_player_response;
        if (typeof embed !== "string") {
            return;
        }

        let playability;
        try {
            playability = JSON.parse(embed).previewPlayabilityStatus;
        } catch {
            return;
        }

        const identityDenied = playability?.errorCode === "PLAYABILITY_ERROR_CODE_EMBEDDER_IDENTITY_DENIED";
        if (location.hostname === "www.youtube-nocookie.com") {
            // Avoid infinite reload loops by only reloading if the referrer is the main YouTube site from below
            if (identityDenied && document.referrer.startsWith("https://www.youtube.com/")) {
                // Vinny: Vencord reloads. Chromium then names this page as the referrer, WebKit needn't; this does in both.
                location.replace(location.href);
            }
            return;
        }

        const interstitial = playability?.errorScreen?.playerInterstitialRenderer?.content?.interstitialViewModel;
        const embeddingBlocked =
            playability?.status === "UNPLAYABLE" && interstitial?.description?.content?.includes("feature=emb_err_woyt");
        if (identityDenied || embeddingBlocked) {
            const url = new URL(location.href);
            url.hostname = "www.youtube-nocookie.com";
            location.replace(url);
        }
    }, { once: true });
})();"#;

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a script in macOS's own JavaScript engine, in a made-up page; the answer is what `check` gives.
    fn run(page: &str, script: &str, check: &str) -> String {
        let code = format!("var window = globalThis, loaded = [], went = [];
            var addEventListener = (kind, f) => {{ if (kind === 'load') loaded.push(f); }};
            function at(href, referrer) {{
                const [, hostname] = href.split('/').filter(Boolean);
                globalThis.document = {{ referrer: referrer || '' }};
                globalThis.location = {{ href, hostname, origin: 'https://' + hostname, replace: u => went.push(String(u.href || u)), reload: () => went.push('reload') }};
            }}
            globalThis.URL = class {{ constructor(h) {{ this.h = h; }} set hostname(n) {{ this.h = this.h.replace(/\\/\\/[^/]+/, '//' + n); }} get href() {{ return this.h; }} }};
            globalThis.Response = class {{ constructor(url, body) {{ this.url = url; this.body = body; }} async text() {{ return this.body; }} async json() {{ return JSON.parse(this.body); }} }};
            {page}
            {script}
            (async () => {{ {check} }})().then(print, e => print('threw ' + e));");
        let out = std::process::Command::new("/System/Library/Frameworks/JavaScriptCore.framework/Versions/Current/Helpers/jsc").args(["-e", &code]).output().unwrap();
        assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    const BODY: &str = r#"'{"adPlacements":[1],"playerAds":[],"adSlots":[],"videoDetails":{"a":1}}'"#;

    #[test]
    fn ads_go_out_of_the_players_answers_only() {
        let page = "at('https://www.youtube.com/embed/abcdefghijk?autoplay=1');";
        let read = |url: &str, how: &str| run(page, FILTER, &format!("const a = await new Response('{url}', {BODY}).{how}(); return typeof a === 'string' ? a : JSON.stringify(a);"));
        for how in ["text", "json"] {
            assert_eq!(read("https://www.youtube.com/youtubei/v1/player?key=1", how), r#"{"videoDetails":{"a":1}}"#);
            assert!(read("https://www.youtube.com/youtubei/v1/next", how).contains("adSlots"));
            assert!(read("https://www.youtube.com/youtubei/v1/players", how).contains("adSlots"));
        }
        let early = run(page, FILTER, "return JSON.stringify(await new Response('https://www.youtube.com/youtubei/v1/navigation/resolve_url', '{\"endpoint\":{\"watchEndpoint\":{\"unserializedPrefetchData\":{\"playerResponse\":{\"adSlots\":[],\"b\":2}}}}}').json());");
        assert!(early.contains(r#""playerResponse":{"b":2}"#), "{early}");
        assert_eq!(run(page, FILTER, "return new Response('https://www.youtube.com/youtubei/v1/player', 'not json').text();"), "not json");
    }

    #[test]
    fn other_pages_are_left_alone() {
        for url in ["https://discord.com/", "https://www.youtube.com/watch?v=abcdefghijk", "https://www.youtube.com.example.com/embed/abcdefghijk", "https://www.tiktok.com/embed/abcdefghijk"] {
            let page = format!("at('{url}'); const text = Response.prototype.text;");
            assert_eq!(run(&page, &format!("{FILTER}{RECOVER}"), "return [Response.prototype.text === text, loaded.length].join();"), "true,0", "{url}");
        }
    }

    #[test]
    fn a_blocked_video_goes_to_the_other_host_once() {
        const DENIED: &str = "{ previewPlayabilityStatus: { errorCode: 'PLAYABILITY_ERROR_CODE_EMBEDDER_IDENTITY_DENIED' } }";
        const BLOCKED: &str = "{ previewPlayabilityStatus: { status: 'UNPLAYABLE', errorScreen: { playerInterstitialRenderer: { content: { interstitialViewModel: { description: { content: 'x feature=emb_err_woyt' } } } } } } }";
        const GONE: &str = "{ previewPlayabilityStatus: { status: 'UNPLAYABLE' } }";
        let (normal, other) = ("https://www.youtube.com/embed/abcdefghijk?autoplay=1", "https://www.youtube-nocookie.com/embed/abcdefghijk?autoplay=1");
        let went = |at: &str, from: &str, answer: &str| run(&format!("at('{at}', '{from}'); var ytcfg = {{ get: () => ({{ embedded_player_response: JSON.stringify({answer}) }}) }};"), RECOVER, "loaded.forEach(f => f()); return went.join();");
        assert_eq!(went(normal, "https://discord.com/", DENIED), other);
        assert_eq!(went(normal, "https://discord.com/", BLOCKED), other);
        assert_eq!(went(normal, "https://discord.com/", GONE), "");
        assert_eq!(went(normal, "https://discord.com/", "{}"), "");
        // Still refused there: asked once more, now from that host itself, and then never again.
        assert_eq!(went(other, "https://www.youtube.com/", DENIED), other);
        assert_eq!(went(other, "https://www.youtube-nocookie.com/", DENIED), "");
        assert_eq!(went(other, "https://www.youtube.com/", BLOCKED), "");
        assert_eq!(went("https://www.youtube.com/embed/videoseries?list=1", "https://discord.com/", DENIED), other.replace("abcdefghijk?autoplay=1", "videoseries?list=1"), "eleven letters too, as in Vencord");
        assert_eq!(went("https://www.youtube.com/embed/live_stream_of?x=1", "https://discord.com/", DENIED), "");
    }
}
