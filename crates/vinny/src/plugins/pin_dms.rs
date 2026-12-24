//! PinDMs (port of Vencord's, by Ven and Aria): private channels pinned to the top of the DM
//! list, in categories of your own.
//!
//! The host draws the list, the headers, the menus and the popup, and changes the categories as
//! the user clicks. What stands where is decided here ([`Pinned::layout`], [`Pinned::keys`]).
//! The categories are kept as Vencord keeps them: per account, as the setting
//! `userBasedCategoryList`.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::core::{Category as Section, Config, Ctx, Opt, OptKind, Plugin};

/// The colour a new category starts with, and the ones offered.
pub const DEFAULT_COLOUR: u32 = 10070709;
pub const SWATCHES: [u32; 20] = [
    1752220, 3066993, 3447003, 10181046, 15277667, 15844367, 15105570, 15158332, 9807270, 6323595,
    1146986, 2067276, 2123412, 7419530, 11342935, 12745742, 11027200, 10038562, 9936031, 5533306,
];

const ORDER: &str = "pinOrder";
const CAN_COLLAPSE: &str = "canCollapseDmSection";
/// The two settings the host changes ([`Pinned::saved`]).
pub const COLLAPSED: &str = "dmSectionCollapsed";
pub const CATEGORIES: &str = "userBasedCategoryList";

/// Its `Debug` leaves the names and channels out (D15).
#[derive(Clone, PartialEq, Eq)]
pub struct Category {
    pub id: String,
    pub name: String,
    pub colour: u32,
    /// In the order they were pinned or moved to.
    pub channels: Vec<u64>,
    pub collapsed: bool,
}
impl std::fmt::Debug for Category {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Category({} channels, collapsed: {})", self.channels.len(), self.collapsed) }
}

/// Everything about pins, for every account ([`crate::core::Host::pin_dms`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pinned {
    /// Pins stand in the order the user gave them, not by their last message.
    pub custom_order: bool,
    /// A click on Discord's own header collapses the DMs that aren't pinned.
    pub can_collapse: bool,
    pub collapsed: bool,
    accounts: BTreeMap<u64, Vec<Category>>,
}

/// A category as it stands in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// Its place among the account's categories.
    pub category: usize,
    pub rows: Vec<u64>,
    /// Nothing is pinned in it: Vencord leaves the room of one row under its header.
    pub gap: bool,
}

/// The DM list under Discord's fixed rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub groups: Vec<Group>,
    /// Discord's own header. Gone once every DM is pinned.
    pub header: bool,
    pub rest: Vec<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step { Up, Down }

impl Step {
    /// The place next to `i` in this direction, if there is one.
    fn from(self, i: usize, len: usize) -> Option<usize> {
        match self { Step::Up => i.checked_sub(1), Step::Down => Some(i + 1).filter(|&i| i < len) }
    }
}

impl Pinned {
    /// `me`: the account on screen.
    pub fn categories(&self, me: u64) -> &[Category] { self.accounts.get(&me).map_or(&[], Vec::as_slice) }
    fn all(&mut self, me: u64) -> &mut Vec<Category> { self.accounts.entry(me).or_default() }

    /// Where a channel is pinned: the category, and the place in it.
    pub fn place(&self, me: u64, channel: u64) -> Option<(usize, usize)> {
        self.categories(me).iter().enumerate().find_map(|(c, cat)| Some((c, cat.channels.iter().position(|&x| x == channel)?)))
    }

    pub fn new_name(&self, me: u64) -> String { format!("Pin Category {}", self.categories(me).len() + 1) }

    /// A new category with one channel in it. `id` must be new.
    pub fn create(&mut self, me: u64, id: String, name: String, colour: u32, channel: u64) {
        // The popup can stay open while the channel gets pinned elsewhere.
        if name.is_empty() || self.place(me, channel).is_some() { return; }
        self.all(me).push(Category { id, name, colour, channels: vec![channel], collapsed: false });
    }
    pub fn edit(&mut self, me: u64, id: &str, name: String, colour: u32) {
        if name.is_empty() { return; }
        if let Some(c) = self.all(me).iter_mut().find(|c| c.id == id) { (c.name, c.colour) = (name, colour); }
    }
    pub fn delete(&mut self, me: u64, id: &str) { self.all(me).retain(|c| c.id != id); }
    /// Opens or collapses a category.
    pub fn toggle(&mut self, me: u64, id: &str) {
        if let Some(c) = self.all(me).iter_mut().find(|c| c.id == id) { c.collapsed = !c.collapsed; }
    }

    pub fn pin(&mut self, me: u64, id: &str, channel: u64) {
        if self.place(me, channel).is_some() { return; }
        if let Some(c) = self.all(me).iter_mut().find(|c| c.id == id) { c.channels.push(channel); }
    }
    pub fn unpin(&mut self, me: u64, channel: u64) {
        for c in self.all(me) { c.channels.retain(|&x| x != channel); }
    }

    /// Where a category would move to.
    pub fn category_step(&self, me: u64, id: &str, step: Step) -> Option<(usize, usize)> {
        let all = self.categories(me);
        let at = all.iter().position(|c| c.id == id)?;
        Some((at, step.from(at, all.len())?))
    }
    pub fn move_category(&mut self, me: u64, id: &str, step: Step) {
        if let Some((a, b)) = self.category_step(me, id, step) { self.all(me).swap(a, b); }
    }
    /// Where a pinned channel would move to: its category, from, to. Only in the user's own order.
    pub fn channel_step(&self, me: u64, channel: u64, step: Step) -> Option<(usize, usize, usize)> {
        if !self.custom_order { return None; }
        let (cat, at) = self.place(me, channel)?;
        Some((cat, at, step.from(at, self.categories(me)[cat].channels.len())?))
    }
    pub fn move_channel(&mut self, me: u64, channel: u64, step: Step) {
        if let Some((cat, a, b)) = self.channel_step(me, channel, step) { self.all(me)[cat].channels.swap(a, b); }
    }

    /// The channels of a category in the order shown. `recent`: the open DMs by last message. A
    /// pinned DM that is closed stays pinned but isn't there.
    fn shown(&self, category: &Category, recent: &[u64]) -> Vec<u64> {
        if self.custom_order {
            category.channels.iter().copied().filter(|c| recent.contains(c)).collect()
        } else {
            recent.iter().copied().filter(|c| category.channels.contains(c)).collect()
        }
    }
    fn unpinned(&self, me: u64, recent: &[u64]) -> Vec<u64> { recent.iter().copied().filter(|&c| self.place(me, c).is_none()).collect() }

    /// The list. A collapsed category still shows the DM that is open; Discord's own section doesn't.
    pub fn layout(&self, me: u64, recent: &[u64], selected: Option<u64>) -> Layout {
        let groups = self.categories(me).iter().enumerate().map(|(i, c)| {
            let mut rows = self.shown(c, recent);
            if c.collapsed { rows.retain(|&r| Some(r) == selected); }
            Group { category: i, rows, gap: c.channels.is_empty() && !c.collapsed }
        }).collect();
        let rest = self.unpinned(me, recent);
        Layout { groups, header: !rest.is_empty(), rest: if self.can_collapse && self.collapsed { vec![] } else { rest } }
    }

    /// The DMs the next and previous channel keys go through: the pins of open categories, then the
    /// rest, collapsed or not.
    pub fn keys(&self, me: u64, recent: &[u64]) -> Vec<u64> {
        let pins = self.categories(me).iter().filter(|c| !c.collapsed).flat_map(|c| self.shown(c, recent));
        pins.chain(self.unpinned(me, recent)).collect()
    }

    /// The categories as they are saved, in [`CATEGORIES`].
    pub fn saved(&self) -> String {
        let accounts: serde_json::Map<String, Value> = self.accounts.iter().filter(|(_, l)| !l.is_empty()).map(|(me, list)| {
            let list = list.iter().map(|c| json!({
                "id": c.id, "name": c.name, "color": c.colour, "collapsed": c.collapsed,
                "channels": c.channels.iter().map(u64::to_string).collect::<Vec<_>>(),
            })).collect();
            (me.to_string(), Value::Array(list))
        }).collect();
        if accounts.is_empty() { String::new() } else { Value::Object(accounts).to_string() }
    }

    fn read(config: &Config) -> Result<Self, String> {
        let text = config.str(CATEGORIES);
        let mut accounts = BTreeMap::new();
        if !text.is_empty() {
            let saved: Value = serde_json::from_str(text).map_err(|_| "the saved categories can't be read")?;
            for (me, list) in saved.as_object().ok_or("the saved categories can't be read")? {
                let Ok(me) = me.parse() else { continue };
                let mut seen = std::collections::HashSet::new();
                let list = list.as_array().into_iter().flatten().filter_map(|c| Some(Category {
                    id: c["id"].as_str()?.into(),
                    name: c["name"].as_str()?.into(),
                    colour: c["color"].as_u64().filter(|&c| c <= 0xffffff).map_or(DEFAULT_COLOUR, |c| c as u32),
                    // A channel is in one category only.
                    channels: c["channels"].as_array().into_iter().flatten().filter_map(|c| c.as_str()?.parse().ok()).filter(|&c| seen.insert(c)).collect(),
                    collapsed: c["collapsed"].as_bool().unwrap_or(false),
                })).collect();
                accounts.insert(me, list);
            }
        }
        Ok(Self { custom_order: config.str(ORDER) == "custom", can_collapse: config.bool(CAN_COLLAPSE), collapsed: config.str(COLLAPSED) == "true", accounts })
    }
}

pub struct PinDms;

impl Plugin for PinDms {
    fn name(&self) -> &'static str { "PinDMs" }
    fn description(&self) -> &'static str { "Allows you to pin private channels to the top of your DM list. To pin/unpin or re-order pins, right click DMs" }
    fn category(&self) -> Section { Section::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("pinDms") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: ORDER, title: "Pin Order", description: "Which order should pinned DMs be displayed in?", kind: OptKind::Select {
                options: &[("lastMessage", "Most recent message"), ("custom", "Custom (right click channels to reorder)")], default: "lastMessage" } },
            Opt { key: CAN_COLLAPSE, title: "Can Collapse DM Section", description: "Allow uncategorised DMs section to be collapsable", kind: OptKind::Bool(false) },
            Opt { key: COLLAPSED, title: "DM Section Collapsed", description: "Collapse DM section", kind: OptKind::Hidden("false") },
            Opt { key: CATEGORIES, title: "Categories", description: "The pinned DMs of each account", kind: OptKind::Hidden("") },
        ]
    }
    /// The host has already changed what it shows when it saves these.
    fn live_option(&self, key: &str) -> bool { matches!(key, COLLAPSED | CATEGORIES) }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let pinned = Pinned::read(ctx.config)?;
        ctx.pin_dms(pinned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u64 = 1;

    /// "a" holds 10 and 11, "b" holds 12.
    fn two() -> Pinned {
        let mut p = Pinned::default();
        p.create(ME, "a".into(), "A".into(), 1, 10);
        p.pin(ME, "a", 11);
        p.create(ME, "b".into(), "B".into(), 2, 12);
        p
    }
    fn config(p: &Pinned) -> Config {
        let mut c = Config::new(&PinDms.options(), None);
        c.set(CATEGORIES, p.saved().into());
        c
    }

    #[test]
    fn pins_leave_the_list_and_stand_in_their_category() {
        let l = two().layout(ME, &[20, 12, 11, 21, 10], None);
        assert_eq!(l.groups.iter().map(|g| (g.category, g.rows.clone(), g.gap)).collect::<Vec<_>>(), [(0, vec![11, 10], false), (1, vec![12], false)], "by last message");
        assert_eq!((l.header, l.rest), (true, vec![20, 21]));
        let custom = Pinned { custom_order: true, ..two() };
        assert_eq!(custom.layout(ME, &[20, 12, 11, 21, 10], None).groups[0].rows, [10, 11], "as the user put them");
        let other = two().layout(2, &[10, 20], None);
        assert_eq!((other.groups.len(), other.rest), (0, vec![10, 20]), "another account has its own");
    }

    #[test]
    fn discords_header_goes_once_all_are_pinned() {
        assert!(!two().layout(ME, &[10, 11, 12], None).header);
        let closed = Pinned { can_collapse: true, collapsed: true, ..two() }.layout(ME, &[10, 20], Some(20));
        assert_eq!((closed.header, closed.rest), (true, vec![]), "collapsed: the header stays, the open DM doesn't");
        let not_allowed = Pinned { collapsed: true, ..two() }.layout(ME, &[10, 20], None);
        assert_eq!(not_allowed.rest, [20], "only if it can be collapsed");
    }

    #[test]
    fn a_collapsed_category_keeps_the_open_dm() {
        let mut p = two();
        p.toggle(ME, "a");
        assert_eq!(p.layout(ME, &[10, 11, 12], Some(11)).groups[0].rows, [11]);
        assert_eq!(p.layout(ME, &[10, 11, 12], Some(12)).groups[0].rows, [0u64; 0]);
        p.toggle(ME, "a");
        assert_eq!(p.layout(ME, &[10, 11, 12], None).groups[0].rows, [10, 11]);
    }

    #[test]
    fn a_closed_dm_stays_pinned() {
        for custom_order in [false, true] {
            let p = Pinned { custom_order, ..two() };
            let l = p.layout(ME, &[11, 20], None);
            assert_eq!((l.groups[0].rows.clone(), l.groups[1].rows.clone(), l.groups[1].gap), (vec![11], vec![], false));
            assert!(p.place(ME, 10).is_some());
        }
    }

    #[test]
    fn an_empty_category_keeps_its_room_unless_collapsed() {
        let mut p = two();
        p.unpin(ME, 12);
        assert!(p.layout(ME, &[], None).groups[1].gap);
        p.toggle(ME, "b");
        assert!(!p.layout(ME, &[], None).groups[1].gap);
    }

    #[test]
    fn the_keys_go_through_open_categories_first() {
        let mut p = two();
        assert_eq!(p.keys(ME, &[20, 12, 11, 10]), [11, 10, 12, 20]);
        p.toggle(ME, "a");
        assert_eq!(p.keys(ME, &[20, 12, 11, 10]), [12, 20], "not to what is collapsed");
        let p = Pinned { can_collapse: true, collapsed: true, ..two() };
        assert_eq!(p.keys(ME, &[20, 10]), [10, 20], "Vencord goes on into its collapsed DMs");
    }

    #[test]
    fn a_channel_is_pinned_once() {
        let mut p = two();
        p.pin(ME, "b", 10);
        p.create(ME, "c".into(), "C".into(), 3, 10);
        assert_eq!((p.place(ME, 10), p.categories(ME).len()), (Some((0, 0)), 2));
    }

    #[test]
    fn moving_stops_at_the_ends() {
        let mut p = Pinned { custom_order: true, ..two() };
        assert_eq!(p.category_step(ME, "a", Step::Up), None);
        assert_eq!(p.category_step(ME, "b", Step::Down), None);
        p.move_category(ME, "a", Step::Down);
        assert_eq!(p.categories(ME)[0].id, "b");
        p.move_channel(ME, 10, Step::Up);
        assert_eq!(p.categories(ME)[1].channels, [10, 11]);
        p.move_channel(ME, 10, Step::Down);
        assert_eq!(p.categories(ME)[1].channels, [11, 10]);
        assert_eq!(two().channel_step(ME, 10, Step::Down), None, "only in the user's own order");
    }

    #[test]
    fn categories_change_by_id() {
        let mut p = two();
        assert_eq!(p.new_name(ME), "Pin Category 3");
        p.edit(ME, "a", "New".into(), 7);
        p.edit(ME, "b", String::new(), 7);
        assert_eq!(p.categories(ME).iter().map(|c| (c.name.as_str(), c.colour)).collect::<Vec<_>>(), [("New", 7), ("B", 2)], "a name can't be empty");
        p.delete(ME, "a");
        assert_eq!(p.layout(ME, &[10, 11, 12], None).rest, [10, 11], "its DMs are back in the list");
    }

    #[test]
    fn what_is_saved_is_read_back() {
        let mut p = two();
        p.toggle(ME, "b");
        assert_eq!(Pinned::read(&config(&p)).unwrap(), p);
        assert_eq!(Pinned::default().saved(), "");
        let mut broken = config(&p);
        broken.set(CATEGORIES, "[".into());
        assert!(Pinned::read(&broken).is_err(), "kept, not overwritten");
        let mut twice = config(&p);
        twice.set(CATEGORIES, r#"{"1":[{"id":"a","name":"A","color":99999999,"channels":["5","5","x"]},{"id":"b","name":"B","channels":["5","6"]}]}"#.into());
        let read = Pinned::read(&twice).unwrap();
        assert_eq!(read.categories(ME).iter().map(|c| (c.colour, c.channels.clone())).collect::<Vec<_>>(), [(DEFAULT_COLOUR, vec![5]), (DEFAULT_COLOUR, vec![6])]);
    }

    #[test]
    fn debug_says_nothing_personal() {
        let mut p = Pinned::default();
        p.create(77, "a".into(), "SECRET".into(), 1, 424242);
        let text = format!("{:?}", p.categories(77));
        assert!(!text.contains("SECRET") && !text.contains("424242"));
    }
}
