//! SecretRingToneEnabler (port of Vencord's `secretRingTone`): `crates/loader/src/secret_ringtone.rs`.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct SecretRingTone;

impl Plugin for SecretRingTone {
    fn name(&self) -> &'static str { "SecretRingToneEnabler" }
    fn description(&self) -> &'static str { "Always play the secret version of the discord ringtone (except during special ringtone events)" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("secretRingTone") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "onlySnow", title: "Only Snow", description: "Only play the Snow Halation Theme", kind: OptKind::Bool(false) }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        if ctx.config.bool("onlySnow") { ctx.tweak("secret-ringtone-snow")?; }
        ctx.tweak("secret-ringtone")
    }
}
