//! BetterRoleContext (port of Vencord's): more in the menu of a role in a profile, and a menu on a
//! role's header in the member list. The menus are the loader's (`better_role_context.rs` there).

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};
use crate::plugins::permissions_viewer::Role;

pub struct BetterRoleContext;

const FORMATS: [(&str, &str); 3] = [("png", "png"), ("webp", "webp"), ("jpg", "jpg")];

fn options() -> Vec<Opt> {
    vec![Opt { key: "roleIconFileFormat", title: "Role Icon File Format", description: "File format to use when viewing role icons", kind: OptKind::Select { options: &FORMATS, default: "png" } }]
}

/// Whether someone may edit roles: they own the server, or a role of theirs (@everyone's id is the
/// server's) has Administrator or Manage Roles.
pub fn may_edit_roles(owner: bool, server: u64, roles: &[Role], mine: &[u64]) -> bool {
    owner || roles.iter().filter(|r| r.id == server || mine.contains(&r.id)).any(|r| r.permissions & (1 << 3 | 1 << 28) != 0)
}

pub fn icon_url(role: u64, hash: &str, format: &str) -> String {
    format!("https://cdn.discordapp.com/role-icons/{role}/{hash}.{format}")
}

impl Plugin for BetterRoleContext {
    fn name(&self) -> &'static str { "BetterRoleContext" }
    fn description(&self) -> &'static str { "Adds options to copy role color / edit role / view role icon when right clicking roles in the user profile or in the member list" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("betterRoleContext") }
    fn options(&self) -> Vec<Opt> { options() }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let format = ctx.config.str("roleIconFileFormat").to_string();
        ctx.tweak(&format!("better-role-context:{format}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_may_edit_roles() {
        let role = |id, permissions| Role { id, permissions, ..Role::default() };
        let roles = [role(1, 0), role(2, 1 << 28), role(3, 1 << 3)];
        assert!(!may_edit_roles(false, 1, &roles, &[]));
        assert!(may_edit_roles(true, 1, &roles, &[]));
        assert!(may_edit_roles(false, 1, &roles, &[2]) && may_edit_roles(false, 1, &roles, &[3]));
        assert!(may_edit_roles(false, 2, &roles, &[]), "@everyone's");
    }
}
