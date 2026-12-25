//! ViewIcons (port of Vencord's, by Ven, TheKodeToad, Nuckyz and nyx): people's avatars and
//! decorations, servers' icons and banners and groups' icons, opened in Discord's media viewer.
//! The host reads the picture and opens it (`view_icons.rs`).

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

const CDN: &str = "https://cdn.discordapp.com";
/// `?size=` of the address that is copied, opened in the browser and saved.
const ORIGINAL_SIZE: &str = "4096";

/// A picture Discord knows, by what its address is made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picture {
    Avatar { user: u64, hash: String },
    /// One of Discord's own, by number.
    DefaultAvatar(u64),
    ServerAvatar { server: u64, user: u64, hash: String },
    Decoration(String),
    ServerIcon { server: u64, hash: String },
    ServerBanner { server: u64, hash: String },
    /// A user's profile banner; in a server, their banner there.
    Banner { user: u64, server: Option<u64>, hash: String },
    GroupIcon { channel: u64, hash: String },
}

impl Picture {
    /// Its address: with the settings, and the largest there is.
    pub fn urls(&self, format: &str, size: &str) -> (String, String) {
        // Vencord's default for each, in case nothing is set.
        let (format, size) = (if format.is_empty() { "webp" } else { format }, if size.is_empty() { "1024" } else { size });
        let (path, hash) = match self {
            Self::Avatar { user, hash } => (format!("avatars/{user}/{hash}"), hash.as_str()),
            // There are only PNGs of these.
            Self::DefaultAvatar(n) => return (format!("{CDN}/embed/avatars/{n}.png?size={size}"), format!("{CDN}/embed/avatars/{n}.png?size={ORIGINAL_SIZE}")),
            Self::ServerAvatar { server, user, hash } => (format!("guilds/{server}/users/{user}/avatars/{hash}"), hash.as_str()),
            Self::Decoration(asset) => (format!("avatar-decoration-presets/{asset}"), ""),
            Self::ServerIcon { server, hash } => (format!("icons/{server}/{hash}"), hash.as_str()),
            Self::ServerBanner { server, hash } => (format!("banners/{server}/{hash}"), hash.as_str()),
            Self::Banner { user, server: None, hash } => (format!("banners/{user}/{hash}"), hash.as_str()),
            Self::Banner { user, server: Some(server), hash } => (format!("guilds/{server}/users/{user}/banners/{hash}"), hash.as_str()),
            Self::GroupIcon { channel, hash } => (format!("channel-icons/{channel}/{hash}"), hash.as_str()),
        };
        let animated = hash.starts_with("a_");
        let format = if animated { "webp" } else { format };
        let more = if animated { "&animated=true" } else if matches!(self, Self::Decoration(_)) { "&passthrough=true" } else { "" };
        let url = |size| format!("{CDN}/{path}.{format}?size={size}{more}");
        (url(size), url(ORIGINAL_SIZE))
    }

    /// Points it is shown at: Vencord's 512 by 512, or 1024 wide for a banner.
    pub fn size(&self) -> (u32, Option<u32>) {
        if matches!(self, Self::ServerBanner { .. } | Self::Banner { .. }) { (1024, None) } else { (512, Some(512)) }
    }
}

/// The same for the address of a picture on screen, as Vencord makes it from an image's `src`.
/// `None` if it isn't one of Discord's pictures on the web.
pub fn shown(address: &str, format: &str, size: &str) -> Option<(String, String)> {
    let (path, query) = address.split_once('?').unwrap_or((address, ""));
    let (host, rest) = path.strip_prefix("https://")?.split_once('/')?;
    if !["discordapp.com", "discordapp.net", "discord.com"].iter().any(|d| host == *d || host.strip_suffix(d).is_some_and(|h| h.ends_with('.'))) { return None; }
    let stem = path.rsplit_once('.').filter(|(_, ext)| !ext.contains('/')).map_or(path, |(stem, _)| stem);
    let animated = query.split('&').any(|q| q == "animated=true") || stem.rsplit('/').next().is_some_and(|hash| hash.starts_with("a_"));
    // There are only PNGs of Discord's own.
    let format = if rest.starts_with("embed/") { "png" } else if animated { "webp" } else if format.is_empty() { "webp" } else { format };
    let url = |size: &str| format!("{stem}.{format}?size={size}{}", if animated { "&animated=true" } else { "" });
    Some((url(if size.is_empty() { "1024" } else { size }), url(ORIGINAL_SIZE)))
}

/// Points the picture at `address` is shown at, as [`Picture::size`].
pub fn shown_size(address: &str) -> (u32, Option<u32>) { if address.contains("/banners/") { (1024, None) } else { (512, Some(512)) } }

/// Which of Discord's own avatars someone without one has.
pub fn default_avatar(user: u64, discriminator: &str) -> u64 {
    match discriminator.parse::<u64>() {
        Ok(n) if n != 0 => n % 5,
        Ok(_) if discriminator == "0000" => 0,
        _ => (user >> 22) % 6,
    }
}

pub struct ViewIcons;

impl Plugin for ViewIcons {
    fn name(&self) -> &'static str { "ViewIcons" }
    fn description(&self) -> &'static str { "Makes avatars and banners in user profiles clickable, adds View Icon/Banner/Avatar Decoration entries in the user, server and group channel context menu." }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("viewIcons") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "format", title: "Format", description: "Choose the image format to use for non-animated images. Animated images will always use .webp", kind: OptKind::Select { options: &[("webp", "webp"), ("png", "png"), ("jpg", "jpg")], default: "webp" } },
            Opt { key: "imgSize", title: "Image Size", description: "The image size to use", kind: OptKind::Select { options: &[("128", "128"), ("256", "256"), ("512", "512"), ("1024", "1024"), ("2048", "2048"), ("4096", "4096")], default: "1024" } },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("view-icons") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_as_vencord_makes_them() {
        let still = Picture::Avatar { user: 5, hash: "abc".into() };
        assert_eq!(still.urls("png", "256"), ("https://cdn.discordapp.com/avatars/5/abc.png?size=256".into(), "https://cdn.discordapp.com/avatars/5/abc.png?size=4096".into()));
        // Animated ones are WebP whatever is chosen.
        let moving = Picture::ServerAvatar { server: 7, user: 5, hash: "a_abc".into() };
        assert_eq!(moving.urls("png", "").0, "https://cdn.discordapp.com/guilds/7/users/5/avatars/a_abc.webp?size=1024&animated=true");
        // A decoration's name starts with "a_" too, and isn't an animated picture's.
        assert_eq!(Picture::Decoration("a_abc".into()).urls("jpg", "1024").1, "https://cdn.discordapp.com/avatar-decoration-presets/a_abc.jpg?size=4096&passthrough=true");
        assert_eq!(Picture::DefaultAvatar(3).urls("webp", "128").0, "https://cdn.discordapp.com/embed/avatars/3.png?size=128");
        assert_eq!(Picture::ServerBanner { server: 7, hash: "x".into() }.urls("", "").0, "https://cdn.discordapp.com/banners/7/x.webp?size=1024");
        assert_eq!(Picture::Banner { user: 5, server: Some(7), hash: "x".into() }.urls("", "").0, "https://cdn.discordapp.com/guilds/7/users/5/banners/x.webp?size=1024");
        assert_eq!((still.size(), Picture::ServerBanner { server: 7, hash: "x".into() }.size()), ((512, Some(512)), (1024, None)));
    }

    #[test]
    fn a_picture_on_screen_gets_the_settings() {
        let of = |a: &str| shown(a, "png", "512").map(|(url, _)| url);
        assert_eq!(of("https://cdn.discordapp.com/avatars/5/abc.webp?size=80&passthrough=false").as_deref(), Some("https://cdn.discordapp.com/avatars/5/abc.png?size=512"));
        assert_eq!(of("https://cdn.discordapp.com/banners/5/a_bc.png?size=600").as_deref(), Some("https://cdn.discordapp.com/banners/5/a_bc.webp?size=512&animated=true"));
        assert_eq!(shown("https://cdn.discordapp.com/embed/avatars/3.png", "jpg", "").unwrap().1, "https://cdn.discordapp.com/embed/avatars/3.png?size=4096");
        for not in ["group_dms/icon3.png", "local-source://1", "https://example.com/avatars/5/a.png", "https://notdiscordapp.com/a.png", ""] { assert_eq!(of(not), None, "{not}"); }
        assert_eq!((shown_size("https://cdn.discordapp.com/banners/5/a.png"), shown_size("https://cdn.discordapp.com/avatars/5/a.png")), ((1024, None), (512, Some(512))));
    }

    #[test]
    fn default_avatars_as_discord_numbers_them() {
        let user = 80351110224678912;
        assert_eq!((default_avatar(user, "1337"), default_avatar(user, "0000")), (2, 0));
        for none in ["", "0"] { assert_eq!(default_avatar(user, none), (user >> 22) % 6); }
    }
}
