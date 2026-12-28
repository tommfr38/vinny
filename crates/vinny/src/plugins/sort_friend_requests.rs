//! SortFriendRequests (port of Vencord's). `vault/Research/SortFriendRequests.md`.

use crate::core::{Category, Ctx, Plugin};

pub struct SortFriendRequests;

impl Plugin for SortFriendRequests {
    fn name(&self) -> &'static str { "SortFriendRequests" }
    fn description(&self) -> &'static str { "Sorts friend requests by date of receipt" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("sortFriendRequests") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("sort-friend-requests") }
}
