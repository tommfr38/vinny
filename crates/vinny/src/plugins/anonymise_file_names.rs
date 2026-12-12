//! AnonymiseFileNames (port of Vencord's): renames your uploads before they're sent.

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin, RequestInfo, RequestVerdict, Route};

const CHARS: &[u8] = b"0123456789bdfhjkmnpqrstvwxz";

/// The extension Vencord keeps: ".tar.gz"-style double extensions, else the last ".ext".
pub fn extension(name: &str) -> &str {
    let lower = name.to_ascii_lowercase();
    if let Some(i) = lower.rfind(".tar.") { return &name[i..]; }
    name.rfind('.').filter(|&i| i > 0).map_or("", |i| &name[i..])
}

/// A small xorshift PRNG; the seed comes from the clock and the upload's position.
fn random_chars(len: usize, mut seed: u64) -> String {
    seed |= 1;
    (0..len)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            CHARS[(seed % CHARS.len() as u64) as usize] as char
        })
        .collect()
}

pub fn anonymise(name: &str, index: usize, now_ms: u64, cfg: &Config) -> String {
    let ext = extension(name);
    match cfg.str("method") {
        "consistent" => format!("{}{ext}", cfg.str("consistent")),
        "timestamp" => format!("{}{ext}", now_ms + index as u64),
        _ => {
            let len = cfg.num("length").clamp(1.0, 64.0) as usize;
            format!("{}{ext}", random_chars(len, now_ms.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (index as u64 + 1)))
        }
    }
}

pub struct AnonymiseFileNames;

impl Plugin for AnonymiseFileNames {
    fn name(&self) -> &'static str { "AnonymiseFileNames" }
    fn description(&self) -> &'static str { "Anonymise uploaded file names" }
    fn category(&self) -> Category { Category::Privacy }
    fn vencord(&self) -> Option<&'static str> { Some("anonymiseFileNames") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt {
                key: "method",
                title: "Anonymising method",
                description: "",
                kind: OptKind::Select { options: &[("random", "Random Characters"), ("consistent", "Consistent"), ("timestamp", "Timestamp")], default: "random" },
            },
            Opt { key: "length", title: "Random characters length", description: "", kind: OptKind::Number(7.0) },
            Opt { key: "consistent", title: "Consistent filename", description: "", kind: OptKind::Text("image") },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.intercept(0, Route::SendMessage) }
    fn on_request(&self, _: u16, route: Route, req: &RequestInfo, cfg: &Config) -> RequestVerdict {
        if route != Route::SendMessage || req.upload_names.is_empty() { return RequestVerdict::Keep; }
        RequestVerdict::RenameUploads(req.upload_names.iter().enumerate().map(|(i, n)| Some(anonymise(n, i, req.now_ms, cfg))).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(method: &str) -> Config {
        let mut c = Config::default();
        c.set("method", method.into());
        c.set("length", 7.into());
        c.set("consistent", "image".into());
        c
    }

    #[test]
    fn keeps_extensions() {
        assert_eq!(extension("a.png"), ".png");
        assert_eq!(extension("backup.TAR.gz"), ".TAR.gz");
        assert_eq!(extension("noext"), "");
        assert_eq!(extension(".bashrc"), "");
    }

    #[test]
    fn methods() {
        assert_eq!(anonymise("me.jpg", 0, 5, &cfg("consistent")), "image.jpg");
        assert_eq!(anonymise("me.jpg", 1, 5, &cfg("timestamp")), "6.jpg");
        let r = anonymise("me.jpg", 0, 5, &cfg("random"));
        assert_eq!(r.len(), 7 + 4);
        assert!(r[..7].bytes().all(|b| CHARS.contains(&b)));
        assert_ne!(anonymise("a.jpg", 0, 5, &cfg("random")), anonymise("b.jpg", 1, 5, &cfg("random")), "uploads differ");
    }

    #[test]
    fn renames_every_upload() {
        let req = RequestInfo { upload_names: vec!["a.png".into(), "b.txt".into()], now_ms: 1, ..Default::default() };
        let RequestVerdict::RenameUploads(names) = AnonymiseFileNames.on_request(0, Route::SendMessage, &req, &cfg("consistent")) else { panic!() };
        assert_eq!(names, [Some("image.png".into()), Some("image.txt".into())]);
        assert_eq!(AnonymiseFileNames.on_request(0, Route::SendMessage, &RequestInfo::default(), &cfg("random")), RequestVerdict::Keep);
    }
}
