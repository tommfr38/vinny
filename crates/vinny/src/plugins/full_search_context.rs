//! FullSearchContext (port of Vencord's, by Ven and Aria): the full message menu in search results.
//!
//! All of it is the loader's (`full_search_context.rs`): it swaps the menu while the plugin runs.

use crate::core::{Category, Ctx, Plugin};

pub struct FullSearchContext;

impl Plugin for FullSearchContext {
    fn name(&self) -> &'static str { "FullSearchContext" }
    fn description(&self) -> &'static str { "Makes the message context menu in message search results have all options you'd expect" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("fullSearchContext") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("full-search-context") }
}
