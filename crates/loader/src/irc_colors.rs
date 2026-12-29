//! IrcColors (Vencord's `ircColors`): a colour of its own for each user's name,
//! `hsl(xxh64(id + seed) % 360, saturation%, lightness%)`. `show_name.rs` puts it on chat messages
//! and reply previews, `member_rows.rs` in member lists; this has the settings and the colour.
//!
//! Research: `vault/Research/IrcColors.md`.

use std::sync::Mutex;

/// The plugin's options.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings { lightness: u8, saturation: u8, list: bool, without: bool, dms: bool, seed: String }

/// `irc-colors:<lightness>:<saturation>:<memberListColors>:<withoutColor>:<inDms>:<seed>`. The
/// seed is last: it may hold colons.
pub fn settings(id: &str) -> Option<Settings> {
    let mut parts = id.strip_prefix("irc-colors:")?.splitn(6, ':');
    let mut next = || parts.next();
    Some(Settings {
        lightness: next()?.parse().ok()?,
        saturation: next()?.parse().ok()?,
        list: next()?.parse().ok()?,
        without: next()?.parse().ok()?,
        dms: next()?.parse().ok()?,
        seed: next()?.to_string(),
    })
}

/// A colour as Discord passes it: Rust's `Option<Hsla>`, the tag 1 and then h, s, l, a from 0 to 1.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour { pub tag: u32, pub hsla: [f32; 4] }

static SET: Mutex<Option<Settings>> = Mutex::new(None);
fn now() -> Option<Settings> { SET.lock().unwrap_or_else(|e| e.into_inner()).clone() }

/// Whether names get colours: IrcColors' or EditUsers'.
pub fn on() -> bool { crate::edit_users::coloured() || SET.lock().unwrap_or_else(|e| e.into_inner()).is_some() }

/// The plugin was switched on with these options, or off. Any thread.
pub fn set(settings: Option<Settings>) {
    {
        let mut set = SET.lock().unwrap_or_else(|e| e.into_inner());
        if *set == settings { return; }
        *set = settings;
    }
    if !on() { crate::name_facts::forget(); }
    // Member lists keep finished rows, so they are made anew.
    if let Some(app) = crate::message_row::any_app() { crate::window_refresh::rows_soon(app); }
}

fn of(s: &Settings, user: u64, private: bool, has_colour: bool) -> Option<Colour> {
    if user == 0 || (s.dms && !private) || (s.without && has_colour) { return None; }
    let hue = xxh64(format!("{user}{}", s.seed).as_bytes()) % 360;
    let part = |percent: u8| f32::from(percent.min(100)) / 100.0;
    Some(Colour { tag: 1, hsla: [hue as f32 / 360.0, part(s.saturation), part(s.lightness), 1.0] })
}

/// The colour for a name in chat; None: Discord's. `private`: in a DM or group.
pub fn chat(user: u64, private: bool, has_colour: bool) -> Option<Colour> { crate::edit_users::colour(user, has_colour).or_else(|| of(&now()?, user, private, has_colour)) }

/// The same for a member list's row.
pub fn list(user: u64, private: bool, has_colour: bool) -> Option<Colour> { crate::edit_users::colour(user, has_colour).or_else(|| of(&now().filter(|s| s.list)?, user, private, has_colour)) }

/// XXH64 with hash seed 0.
fn xxh64(data: &[u8]) -> u64 {
    const P: [u64; 5] = [0x9E37_79B1_85EB_CA87, 0xC2B2_AE3D_27D4_EB4F, 0x1656_67B1_9E37_79F9, 0x85EB_CA77_C2B2_AE63, 0x27D4_EB2F_1656_67C5];
    let word = |b: &[u8]| b.iter().rev().fold(0u64, |v, &x| v << 8 | u64::from(x));
    let round = |acc: u64, input: u64| acc.wrapping_add(input.wrapping_mul(P[1])).rotate_left(31).wrapping_mul(P[0]);
    let mut rest = data;
    let mut h = if data.len() >= 32 {
        let mut v = [P[0].wrapping_add(P[1]), P[1], 0, 0u64.wrapping_sub(P[0])];
        while rest.len() >= 32 {
            for (i, v) in v.iter_mut().enumerate() { *v = round(*v, word(&rest[i * 8..i * 8 + 8])); }
            rest = &rest[32..];
        }
        let start = v[0].rotate_left(1).wrapping_add(v[1].rotate_left(7)).wrapping_add(v[2].rotate_left(12)).wrapping_add(v[3].rotate_left(18));
        v.iter().fold(start, |h, &v| (h ^ round(0, v)).wrapping_mul(P[0]).wrapping_add(P[3]))
    } else { P[4] };
    h = h.wrapping_add(data.len() as u64);
    while rest.len() >= 8 {
        h = (h ^ round(0, word(&rest[..8]))).rotate_left(27).wrapping_mul(P[0]).wrapping_add(P[3]);
        rest = &rest[8..];
    }
    if rest.len() >= 4 {
        h = (h ^ word(&rest[..4]).wrapping_mul(P[0])).rotate_left(23).wrapping_mul(P[1]).wrapping_add(P[2]);
        rest = &rest[4..];
    }
    for &b in rest { h = (h ^ u64::from(b).wrapping_mul(P[4])).rotate_left(11).wrapping_mul(P[0]); }
    h = (h ^ h >> 33).wrapping_mul(P[1]);
    h = (h ^ h >> 29).wrapping_mul(P[2]);
    h ^ h >> 32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xxh64_published_vectors() {
        assert_eq!(xxh64(b""), 0xef46_db37_51d8_e999);
        assert_eq!(xxh64(b"a"), 0xd24e_c4f1_a98c_6e5b);
        assert_eq!(xxh64(b"abc"), 0x44bc_2cf5_ad77_0999);
        assert_eq!(xxh64(b"Nobody inspects the spammish repetition"), 0xfbce_a83c_8a37_8bf1);
    }

    #[test]
    fn options_decide_who_gets_a_colour() {
        let s = |id: &str| settings(id).unwrap();
        let all = s("irc-colors:70:100:true:false:false:");
        let c = of(&all, 123, false, true).unwrap();
        assert_eq!((c.tag, c.hsla), (1, [(xxh64(b"123") % 360) as f32 / 360.0, 1.0, 0.7, 1.0]));
        let seeded = s("irc-colors:70:100:true:false:false:a:b");
        assert_eq!(seeded.seed, "a:b");
        assert_eq!(of(&seeded, 123, false, true).unwrap().hsla[0], (xxh64(b"123a:b") % 360) as f32 / 360.0);
        let without = s("irc-colors:70:100:true:true:false:");
        assert!(of(&without, 1, false, true).is_none() && of(&without, 1, false, false).is_some());
        let dms = s("irc-colors:70:100:true:false:true:");
        assert!(of(&dms, 1, false, false).is_none() && of(&dms, 1, true, false).is_some());
        assert!(of(&all, 0, true, false).is_none(), "nobody");
        for bad in ["irc-colors:", "irc-colors:70:100:true:false:false", "irc-colors:x:1:true:true:true:", "no-f1"] { assert_eq!(settings(bad), None, "{bad}"); }
        assert_eq!(std::mem::size_of::<Colour>(), 20);
    }
}
