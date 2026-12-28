//! BetterRoleDot (port of Vencord's): a click on a role's dot copies its colour. The hooks are the
//! loader's (`better_role_dot.rs` there).

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct BetterRoleDot;

fn options() -> Vec<Opt> {
    let option = |key, title, description| Opt { key, title, description, kind: OptKind::Bool(false) };
    vec![
        option("bothStyles", "Both Styles", "Show both role dot and coloured names"),
        option("copyRoleColorInProfilePopout", "Copy Role Color In Profile Popout", "Allow click on role dot in profile popout to copy role color"),
    ]
}

impl Plugin for BetterRoleDot {
    fn name(&self) -> &'static str { "BetterRoleDot" }
    fn description(&self) -> &'static str { "Copy role colour on RoleDot (accessibility setting) click. Also allows using both RoleDot and coloured names simultaneously" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("betterRoleDot") }
    fn options(&self) -> Vec<Opt> { options() }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.tweak("better-role-dot")?;
        if ctx.config.bool("bothStyles") { ctx.tweak("better-role-dot-both")?; }
        if ctx.config.bool("copyRoleColorInProfilePopout") { ctx.tweak("better-role-dot-profile")?; }
        Ok(())
    }
}
