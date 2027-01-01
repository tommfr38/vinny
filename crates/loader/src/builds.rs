//! Where Vinny's Discord functions and fields are, per Phoenix build.
//!
//! Each build has one table. At start Vinny picks the table whose Log Out
//! section matches the running Discord; every module then still checks the
//! code it uses against the hashes here, so a wrong table switches parts off
//! rather than crashing. A new build's table comes from the patch helper:
//! `vinny-locate <new> --rematch <old> <offsets>` finds the functions again, and
//! `vinny-locate <new> --hash <offsets>` gives the checks. Field offsets are not
//! found by the matcher (it ignores them on purpose) and need checking by hand.

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::settings_menu::MenuBuild;
use crate::settings_page::PageBuild;

/// The functions behind `ui`'s builders, as offsets from the executable's start.
pub struct UiBuild {
    /// `div_new`: () -> Div in x8.
    pub div_new: u64,
    /// (&Div) -> &mut its style.
    pub style_mut: u64,
    /// (&mut children, &AnyElement).
    pub push: u64,
    /// (&Div, &child Div) -> Div in x8.
    pub child_div: u64,
    /// (&Div, &Button) -> Div in x8.
    pub child_button: u64,
    /// (&Div) -> AnyElement in x8.
    pub into_any: u64,
    /// (id, id_len, &label) -> Button in x8.
    pub button_new: u64,
    /// Discord's settings row: (&title, &description, &Button) -> Div in x8.
    pub row: u64,
    /// (id, id_len, checked) -> Switch in x8.
    pub switch_new: u64,
    /// (&Switch) -> Div in x8.
    pub switch_into_div: u64,
    /// (&Div) -> &mut its Interactivity (listeners and the like).
    pub interactivity_mut: u64,
    /// (&mut Vec<Box<dyn Fn>>, data, vtable): adds a listener to such a list.
    pub listen: u64,
    /// (&Hitbox, &Window) -> whether the mouse is on it.
    pub hovered: u64,
    /// (app, window) -> a new single-line `Entity<TextInput>` in x8.
    pub input_new: u64,
    /// (&Entity<TextInput>) -> Discord's text field element in x8.
    pub field_new: u64,
    /// (&field) -> AnyElement in x8.
    pub field_into_any: u64,
    /// (&something with the input's id at 0xb0, app) -> its text, a SharedString in x8.
    pub field_text: u64,
    /// (ptr, len, app) -> Img in x8, showing the named thing.
    pub img_new: u64,
    /// (&Img) -> AnyElement in x8.
    pub img_into_any: u64,
    /// () -> Svg in x8.
    pub svg_new: u64,
    /// (&Svg, ptr, len) -> Svg in x8, drawing that one of Discord's own files.
    pub svg_path: u64,
    /// (&Svg) -> AnyElement in x8.
    pub svg_into_any: u64,
    /// (&SharedString) -> AnyElement in x8 (hash-checked by the settings page).
    pub text: u64,
    /// (start, end, FNV-1a) of the code above.
    pub check: [(u64, u64, u64); 22],
    /// Byte in an `Interactivity` saying how it blocks the mouse (1 blocks).
    pub hitbox_behavior: usize,
    /// Where an `Interactivity` keeps its element id, an `Option<ElementId>`
    /// (first byte 0xff: none; a name: a 2, then the string 8 bytes in). gpui
    /// only remembers how far a box is scrolled if it has one. 0: unknown on this
    /// build, Vinny's boxes don't scroll.
    pub element_id: usize,
    /// Where an Img keeps what it shows, in bytes.
    pub source: usize,
    /// Where an Svg keeps its `Option<Transformation>`: a u32 tag (non-zero:
    /// set), scale (2 f32), translate (2 f32), rotation (f32 radians, about
    /// the centre). Read from gpui's svg paint and `svg_new`. 0: unknown, icons aren't turned.
    pub svg_transform: usize,
    /// () -> a `StyleRefinement` with nothing set, 0x280 bytes in x8. 0: unknown,
    /// boxes get no hover style.
    pub style_default: u64,
    /// Where an `Interactivity` keeps its hover style, a `Box<StyleRefinement>`
    /// gpui lays over the base style while the mouse is on the box. 0: unknown.
    pub hover_style: usize,
    /// Where an `Interactivity` keeps its group name, an `Option<SharedString>`
    /// (first byte 0xff: none). 0: unknown.
    pub group: usize,
    /// Where it keeps its group hover style, an `Option<GroupStyle>`: the
    /// group's name, then a `Box<StyleRefinement>` laid over the base style
    /// while the mouse is on the box of that name. 0: unknown.
    pub group_hover: usize,
    /// `RichTextState::replace_text_in_range(&mut state, &Option<Range<usize>>
    /// (utf-16), text, len, window, &Context)`: what typing calls. 0: unknown,
    /// text boxes start empty.
    pub text_replace: u64,
    /// (&Entity) -> WeakEntity in x8: the handle's four words, its weak count up.
    pub downgrade: u64,
    /// Where the widgets themselves keep things.
    pub layout: Layout,
}

/// Where Discord's widgets keep what Vinny sets in them, in bytes. No matcher
/// finds these: a wrong one crashes, so read them again on every build.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// A Button's click handler, an `Option<Rc<dyn Fn>>`.
    pub button_click: usize,
    /// Which style a Button is (a byte): 0 blue, 1 grey, 2 red.
    pub button_variant: usize,
    /// A Switch's change handler, also an `Option<Rc<dyn Fn>>`.
    pub switch_change: usize,
    /// The style box in the `Interactivity` an Img or Svg starts with.
    pub picture_style: usize,
}

/// The builds before 2.0.101989, and tables saved before they had a layout.
const FIRST_LAYOUT: Layout = Layout { button_click: 0x2c0, button_variant: 0x32c, switch_change: 0x240, picture_style: 0x410 };

/// Discord's numbers for the icons Vinny uses: each one's place in its list of
/// icon names, which is in alphabetical order ("A Accessibility Achievements
/// ..." in the executable). A new icon moves every later one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Icons {
    /// Settings (the gear).
    pub settings: u16,
    /// PuzzlePiece.
    pub puzzle: u16,
    /// PaintbrushThick.
    pub paintbrush: u16,
    /// Download.
    pub download: u16,
    /// Refresh.
    pub refresh: u16,
    /// Wrench.
    pub wrench: u16,
    /// GameController.
    pub controller: u16,
    /// Slash.
    pub slash: u16,
    /// MagicWand.
    pub wand: u16,
}

/// Development 2026-12-12 and stable 687742 have the same list. Tables saved
/// before they had icons were made with these too.
const FIRST_ICONS: Icons = Icons { settings: 547, puzzle: 506, paintbrush: 431, download: 166, refresh: 524, wrench: 696, controller: 311, slash: 566, wand: 387 };

pub struct Build {
    pub name: &'static str,
    pub menu: MenuBuild,
    pub page: PageBuild,
    pub ui: UiBuild,
    /// Discord's `set_global` and colour lookup: (start, end, FNV-1a).
    pub theme: [(u64, u64, u64); 2],
    /// Where a theme record's colour table starts, and its size in bytes (the
    /// lookup's last offset + 4).
    pub colour_table: (usize, usize),
    pub icons: Icons,
}

pub static BUILDS: [Build; 5] = [
    // "Discord Development" 2.0.101321, the build Vinny was first made on (2026-12-12).
    Build {
        name: "Development 2026-12-12",
        menu: MenuBuild {
            row: 0x428c98,
            ctx: 0x4c3b94,
            push: 0x36aea0,
            logout_id: 0xbd753c4,
            list_from_slot: 0x170 - 0x10d0,
            check: (0x36f3b8, 0x36f4c8, 0x9bf11d1f61b70ec2),
        },
        page: PageBuild {
            content: 0x41f548,
            page_at: 0x63d,
            section_page: 24,
            sidebar: 0x454204,
            title: 0x50a8a98,
            set_page: 0x356cf0,
            notify: 0x67536e4,
            notify_table: 0x570,
            check: [
                (0x41f548, 0x41f5f8, 0x6352aaae3a320999),
                (0x359058, 0x35a750, 0x098c437b518024cc),
                (0x67cded0, 0x67ce0a0, 0x16f1dd532e96d645),
                (0x454204, 0x4542a4, 0x311fa4686967dc99),
                (0x356cf0, 0x356d44, 0x161a1cd96b8dfc7f),
                (0x67536e4, 0x6753fd8, 0xb584e4840b5effc8),
                (0x50a8a98, 0x50a9020, 0xd1b7832339b29b97),
            ],
            layer: (0x4146340, 0x4147368, 0x0aab66cd72019c41),
            scroll: (0x40fc060, 0x40fc7d4, 0x7259d47a7ff585da),
            next_frame: (0x5f7e8e4, 0x5f7e970, 0xe9a5be9e00b3f7a6),
        },
        ui: UiBuild {
            div_new: 0x688e108,
            style_mut: 0x68a1ec0,
            push: 0x682e544,
            child_div: 0x6831e84,
            child_button: 0x4687af0,
            into_any: 0x67ce0a0,
            button_new: 0x53bc7fc,
            row: 0x42d314,
            switch_new: 0x44b8d44,
            switch_into_div: 0x2f9d64,
            interactivity_mut: 0x68a2d48,
            listen: 0x410096c,
            hovered: 0x6757374,
            input_new: 0x435600,
            field_new: 0x5636ee0,
            field_into_any: 0x57e97ec,
            field_text: 0x5efb078,
            img_new: 0x6065b38,
            img_into_any: 0x64e5e88,
            svg_new: 0x688e258,
            svg_path: 0x5ff9154,
            svg_into_any: 0x625f9c0,
            text: 0x67cded0,
            check: [
                (0x688e108, 0x688e258, 0x94ff1ed99dca12bf),
                (0x68a1ec0, 0x68a1f00, 0xc9527cd0fd9307a3),
                (0x435600, 0x435718, 0x1e3224060303e556),
                (0x5636ee0, 0x5636fb0, 0x9687bf178b3d355a),
                (0x57e97ec, 0x57e9864, 0x42aae053c46319f4),
                (0x5efb078, 0x5efb1e4, 0x4093cd97fe0614ac),
                (0x68a2d48, 0x68a2d94, 0x42c176fce4791fce),
                (0x410096c, 0x41009bc, 0x75f72ab5ec995aac),
                (0x6757374, 0x6757434, 0x62ec4f5edf5461cd),
                (0x682e544, 0x682e75c, 0x5d3dc14410c62235),
                (0x6831e84, 0x6831f0c, 0x61d1b77ee9e0a6a5),
                (0x4687af0, 0x4687b24, 0x886fa36613017000),
                (0x67ce0a0, 0x67ce2b8, 0xa362a6bb83ac8653),
                (0x53bc7fc, 0x53bc908, 0xcf58e1b3ec660761),
                (0x42d314, 0x42d4b8, 0xfbf39a6405b07b16),
                (0x44b8d44, 0x44b8d98, 0xb25e1acee8d3e4e2),
                (0x2f9d64, 0x2f9ddc, 0x2f7333f75f1f3618),
                (0x6065b38, 0x6065c34, 0x45a37623a7c08260),
                (0x64e5e88, 0x64e5eec, 0xb59816820311f60f),
                (0x688e258, 0x688e2cc, 0x8218954da52dde77),
                (0x5ff9154, 0x5ff922c, 0x9ce3f1ba47e377a2),
                (0x625f9c0, 0x625fa08, 0x3686a2d28706db8c),
            ],
            hitbox_behavior: 0x4df,
            // The box's layout request (+0x6865e24) loads [+0x390] as its id.
            element_id: 0x390,
            source: 0x4e8,
            svg_transform: 0x4e8,
            // No Development build to read them from since Stable: no hover style.
            style_default: 0,
            hover_style: 0,
            group: 0,
            group_hover: 0,
            text_replace: 0,
            downgrade: 0,
            layout: FIRST_LAYOUT,
        },
        theme: [(0x5e40f54, 0x5e410bc, 0x9b98b75ce7726978), (0x6667974, 0x666c154, 0x149d1200695032b5)],
        colour_table: (48, 3000),
        icons: FIRST_ICONS,
    },
    // Stable 687742, Phoenix 2.0.101321 (Discord's own install, no Sunbird), 2026-12-13.
    // Moved from the Development table with the patch helper; checked by hand:
    // push (the builder's own call), list_from_slot (frame shifted by 0x10),
    // page_at (set_page writes 0x65c), section_page ("Phoenix" page added at 16,
    // so "Phoenix Dev" is 25), colour_table, hitbox_behavior and source (Interactivity grew by
    // 8 bytes after its style box at 0x410).
    Build {
        name: "Stable 687742",
        menu: MenuBuild {
            row: 0x3c8e58,
            ctx: 0x453880,
            push: 0x3381c4,
            logout_id: 0xa1f02ce,
            list_from_slot: 0x170 - 0x10c0,
            check: (0x33ce2c, 0x33cf3c, 0x189561d7a81a0e2c),
        },
        page: PageBuild {
            content: 0x3c2c30,
            page_at: 0x65c,
            section_page: 25,
            sidebar: 0x3f14c4,
            title: 0x53af238,
            set_page: 0x329e10,
            notify: 0x6af6d4c,
            notify_table: 0x570,
            check: [
                (0x3c2c30, 0x3c2ce0, 0x6e08b50d80d0f728),
                (0x32bf7c, 0x32d4e4, 0x80d0c838d625462e),
                (0x6b78150, 0x6b78320, 0xd6ddaed6ac180bd7),
                (0x3f14c4, 0x3f1564, 0xca70633b36ef3cf6),
                (0x329e10, 0x329e64, 0x5d49c03307d9ad9a),
                (0x6af6d4c, 0x6af7640, 0xe34cac5a87c6876b),
                (0x53af238, 0x53af7b4, 0x4d241a4ff92e4119),
            ],
            layer: (0x3e93f08, 0x3e94f80, 0x4c7520d99e5704cc),
            scroll: (0x3f67e4c, 0x3f685d0, 0xe14f659f0c58723f),
            next_frame: (0x653c0a8, 0x653c140, 0x809f0247c5ce5c43),
        },
        ui: UiBuild {
            div_new: 0x6c51208,
            style_mut: 0x6c63964,
            push: 0x6be31b0,
            child_div: 0x6be6bd8,
            child_button: 0x4a00444,
            into_any: 0x6b78320,
            button_new: 0x583d8d4,
            row: 0x3cfacc,
            switch_new: 0x476f9b0,
            switch_into_div: 0x2df488,
            interactivity_mut: 0x6c647f8,
            listen: 0x3f6f088,
            hovered: 0x6afa934,
            input_new: 0x13a0358,
            field_new: 0x5a691f4,
            field_into_any: 0x5c062ac,
            field_text: 0x626fd38,
            img_new: 0x63b361c,
            img_into_any: 0x686e2b0,
            svg_new: 0x6c51358,
            svg_path: 0x615e688,
            svg_into_any: 0x63516c0,
            text: 0x6b78150,
            check: [
                (0x6c51208, 0x6c51358, 0x2853c411e1dac470),
                (0x6c63964, 0x6c639a0, 0xffacf1abf975ac3b),
                (0x13a0358, 0x13a0470, 0xeaa3bd71fd757e40),
                (0x5a691f4, 0x5a692c4, 0xc9dcca6a4fb12479),
                (0x5c062ac, 0x5c06334, 0x2095d2fb10ed35dc),
                (0x626fd38, 0x626fea4, 0xa19d1b03b7df6b8b),
                (0x6c647f8, 0x6c64854, 0x2cba4710f327a3b6),
                (0x3f6f088, 0x3f6f0d8, 0x11f5d40613f23cea),
                (0x6afa934, 0x6afa9f4, 0xef29db78c7667a22),
                (0x6be31b0, 0x6be33c8, 0x11f8903f465c78a1),
                (0x6be6bd8, 0x6be6c60, 0x7e6fd6f938d58795),
                (0x4a00444, 0x4a00478, 0x884d06bc68bd76e1),
                (0x6b78320, 0x6b78538, 0xf2f50633957c6ea9),
                (0x583d8d4, 0x583d9e0, 0xcf58e1b3ec660761),
                (0x3cfacc, 0x3cfc64, 0x8404ee9b184abc1c),
                (0x476f9b0, 0x476fa04, 0x3959e2ad8ef9c335),
                (0x2df488, 0x2df508, 0x281da3ad6f2efbd3),
                (0x63b361c, 0x63b3714, 0x72a0b090f32b99fd),
                (0x686e2b0, 0x686e32c, 0x7f7dc313d0e3bf78),
                (0x6c51358, 0x6c513bc, 0xe9282da531ae24bb),
                (0x615e688, 0x615e760, 0x0334f30ecc8e0ad8),
                (0x63516c0, 0x6351708, 0x6cecff17464f879b),
            ],
            hitbox_behavior: 0x4e7,
            // No 687742 left to read it from: its boxes don't scroll.
            element_id: 0,
            source: 0x4f0,
            svg_transform: 0x4f0,
            // gpui's compute_style lays [+0x460] over the base style when the
            // hovered hitbox is this box's; Discord's hover setter at +0x5e139cc
            // boxes a +0x6c6a5a0 default there.
            style_default: 0x6c6a5a0,
            hover_style: 0x460,
            // Paint pushes [+0x3b8] as a group when its first byte isn't 0xff;
            // compute_style looks [+0x3d0]'s name up and lays [+0x3e8] over.
            group: 0x3b8,
            group_hover: 0x3d0,
            // Seen with lldb: typing a letter in a text box goes through
            // +0x624a318 (the entity update's closure) to +0x63284c4.
            text_replace: 0x63284c4,
            downgrade: 0x6ad8c9c,
            layout: FIRST_LAYOUT,
        },
        theme: [(0x636a728, 0x636a860, 0x5ca21db1a34277bb), (0x6a16a3c, 0x6a1b0e8, 0x8fa4cd2c3f7f69e6)],
        // The record's header doubled (colours at +96, seen in set_global's
        // argument) and three colours were added (last at +3000).
        colour_table: (96, 3004),
        icons: FIRST_ICONS,
    },
    // Stable 2.0.101652 (2026-12-17). Found by reading the code, not by the matcher:
    // each address, the code that proves it and how to find it again are in the
    // vault, "Port UI". Several look-alikes there would crash or lose rows.
    Build {
        name: "Stable 2.0.101652",
        menu: MenuBuild {
            row: 0x12ee6c,
            ctx: 0x4d3b3f8,
            // The sidebar's own push is inlined here. This is another list's push
            // of 0xa8-byte items: same contract, and it doesn't look inside them.
            push: 0xd2bcff0,
            logout_id: 0xe22897b,
            list_from_slot: 0x1c8 - 0x1100,
            check: (0x2fdd94, 0x2fdea0, 0x935935c8a963648e),
        },
        page: PageBuild {
            content: 0x1227f4,
            page_at: 0x614,
            section_page: 25,
            sidebar: 0x159630,
            title: 0x87421c0,
            set_page: 0x2e7950,
            notify: 0xa0eb220,
            notify_table: 0x570,
            check: [
                (0x1227f4, 0x1228d8, 0x0390d5067bdb7a96),
                (0x2ea888, 0x2eba28, 0x6325c459eb993fc6),
                (0x9f19c14, 0x9f19de4, 0x0367cbe3da877e61),
                (0x159630, 0x159768, 0xa298ab192abfe62e),
                (0x2e7950, 0x2e79b0, 0x235245c3d9bf8e3a),
                (0xa0eb220, 0xa0ebb04, 0x9d11e27373acea45),
                (0x87421c0, 0x8742888, 0x7695d974a965f62f),
            ],
            layer: (0x6135efc, 0x613771c, 0x238b2406e1d88c18),
            scroll: (0x60ce93c, 0x60cf36c, 0x8bb56a61887ec25c),
            next_frame: (0x97dd668, 0x97dd700, 0xd3189a623f6df19e),
        },
        ui: UiBuild {
            div_new: 0x9fe8108,
            style_mut: 0x9ffaaf4,
            push: 0x9f55cfc,
            child_div: 0x9f59414,
            child_button: 0x756e0d8,
            into_any: 0x9f19de4,
            button_new: 0x8aceefc,
            row: 0x13c09c,
            switch_new: 0x71f7bb0,
            switch_into_div: 0x126650,
            interactivity_mut: 0x9ffb30c,
            // gpui's own is inlined here: another crate's push of a boxed closure,
            // with the same contract.
            listen: 0xcfa131c,
            hovered: 0xa0f0998,
            input_new: 0x47e9e04,
            field_new: 0x8d8f4d0,
            field_into_any: 0x8f5d870,
            field_text: 0x9512198,
            img_new: 0x9658d28,
            img_into_any: 0x9b43ad0,
            svg_new: 0xa1240c4,
            svg_path: 0x93ff688,
            svg_into_any: 0x95f2520,
            text: 0x9f19c14,
            check: [
                (0x9fe8108, 0x9fe8268, 0xf23ba13ebfc977c5),
                (0x9ffaaf4, 0x9ffab30, 0xf1287059cef00b72),
                (0x47e9e04, 0x47ea064, 0x079a1f422bd4802c),
                (0x8d8f4d0, 0x8d8f5a0, 0xe569a5a542851ba9),
                (0x8f5d870, 0x8f5d8f8, 0xc45bfbfa3387b733),
                (0x9512198, 0x95122d8, 0xbd2e337c031eaeb1),
                (0x9ffb30c, 0x9ffb348, 0x82a59fcf6dc3d06b),
                (0xcfa131c, 0xcfa1398, 0xcc76ad463c21290c),
                (0xa0f0998, 0xa0f0a58, 0x3a650064fcdbaa97),
                (0x9f55cfc, 0x9f55f14, 0xdc9cdb53fbc63a7c),
                (0x9f59414, 0x9f5949c, 0x5f73158e13567101),
                (0x756e0d8, 0x756e160, 0x60b813c0b9cf8e2e),
                (0x9f19de4, 0x9f19ff4, 0x5e776132c19d2b1a),
                (0x8aceefc, 0x8acf008, 0xcf58e1b3ec660761),
                (0x13c09c, 0x13c300, 0xdc96d853fdbdbd2f),
                (0x71f7bb0, 0x71f7c78, 0xd57e5d52af23619f),
                (0x126650, 0x126708, 0xd0ba27f046e4d104),
                (0x9658d28, 0x9658e20, 0x79348f05d9d4fb35),
                (0x9b43ad0, 0x9b43b14, 0x2303dda57caf2189),
                (0xa1240c4, 0xa124100, 0x9dced0056d092cb0),
                (0x93ff688, 0x93ff760, 0xd4000fa4cb257d3b),
                (0x95f2520, 0x95f2568, 0x04525d924082f156),
            ],
            hitbox_behavior: 0x4e7,
            // The box's layout request (+0x9fac990) loads [+0x390] as its id.
            element_id: 0x390,
            source: 0x4f0,
            svg_transform: 0x4f0,
            style_default: 0xa139030,
            hover_style: 0x460,
            group: 0x3b8,
            group_hover: 0x3d0,
            text_replace: 0x95cae40,
            downgrade: 0xa0d8db4,
            layout: FIRST_LAYOUT,
        },
        // The lookup that returns the colour's address. Its twin at +0x9d26170
        // returns (found, colour) instead.
        theme: [(0x960fe84, 0x960ffbc, 0xf6a218b73bc88a89), (0x9d30020, 0x9d39ee4, 0x0e7519734065ed29)],
        // One more colour than 687742 (last at +3004).
        colour_table: (96, 3008),
        // Seven new Experimental* icons, so everything from Eye on is 7 further.
        icons: Icons { settings: 554, puzzle: 513, paintbrush: 438, download: 166, refresh: 531, wrench: 703, controller: 318, slash: 573, wand: 394 },
    },
    // Stable 2.0.101989 (2026-12-22). Read in the code like the one before; evidence and
    // look-alikes are in the vault, "Port 989 UI". Widgets and `Interactivity` grew and
    // were reordered here.
    Build {
        name: "Stable 2.0.101989",
        menu: MenuBuild {
            row: 0x21feac,
            ctx: 0x39f5330,
            // Another list's push of 0xa8-byte items, as on 2.0.101652.
            push: 0xde6dc74,
            logout_id: 0x109b7b76,
            list_from_slot: 0x1b0 - 0x1540,
            check: (0x1b40cc, 0x1b41dc, 0x079a90d8f79c65a5),
        },
        page: PageBuild {
            content: 0x215584,
            page_at: 0x3e8,
            section_page: 25,
            sidebar: 0x23fb54,
            title: 0x90c84f4,
            set_page: 0x18d0a0,
            notify: 0xa9e8e0c,
            notify_table: 0x578,
            check: [
                (0x215584, 0x215668, 0x39bfa3a8c7edf770),
                (0x190394, 0x1910f8, 0xaef5e010fda9573d),
                (0xaa694f8, 0xaa696f4, 0xe670f4b5d78203fe),
                (0x23fb54, 0x23fc8c, 0xca239fa8f0fd55b9),
                (0x18d0a0, 0x18d28c, 0xaf816cb28fe3975e),
                (0xa9e8e0c, 0xa9e9438, 0x843e186f7f39e559),
                (0x90c84f4, 0x90c8bbc, 0x42b44f80c46b382a),
            ],
            layer: (0x70408c4, 0x704257c, 0x8083a92319035cfe),
            scroll: (0x6fdb888, 0x6fdc428, 0x584eb4fa712191b8),
            // Takes only the window now.
            next_frame: (0xaa0c0f8, 0xaa0c138, 0xa3686a10d9ef1355),
        },
        ui: UiBuild {
            div_new: 0xab67214,
            style_mut: 0xab73f2c,
            push: 0xaae4288,
            child_div: 0xaae6ab8,
            child_button: 0x8020694,
            into_any: 0xaa696f4,
            button_new: 0x95f5260,
            row: 0x5f1da34,
            // Not +0x696e8dc: nearly the same code, but another widget.
            switch_new: 0x7c4cea0,
            switch_into_div: 0x115abc,
            interactivity_mut: 0xab74b48,
            // Another crate's push of a boxed closure, as on 2.0.101652.
            listen: 0xdc0fcf8,
            hovered: 0xa9ede7c,
            input_new: 0x47c1408,
            field_new: 0x980b8d4,
            field_into_any: 0x99f1470,
            field_text: 0xa102474,
            img_new: 0x9e25c00,
            img_into_any: 0xa5b2b4c,
            svg_new: 0xab6778c,
            svg_path: 0x9db04d0,
            svg_into_any: 0x9f9cc7c,
            text: 0xaa694f8,
            check: [
                (0xab67214, 0xab67364, 0xc28c3c2b97b86837),
                (0xab73f2c, 0xab73f9c, 0xd5f692e9d8d55718),
                (0x47c1408, 0x47c1668, 0x4aaa2601fb388c9c),
                (0x980b8d4, 0x980b9a4, 0x22ee14be464823c4),
                (0x99f1470, 0x99f1520, 0x0bb581253a98df69),
                (0xa102474, 0xa10260c, 0x2d2b7583b1238952),
                (0xab74b48, 0xab74ba4, 0x8fad338f6856d064),
                (0xdc0fcf8, 0xdc0fd74, 0x344e7e61cdeed240),
                (0xa9ede7c, 0xa9edf3c, 0x863983e2a81cd66e),
                (0xaae4288, 0xaae44a0, 0x4444466c035079db),
                (0xaae6ab8, 0xaae6b40, 0xfc7f2413d42feda6),
                (0x8020694, 0x802071c, 0x33fb766171f219c3),
                (0xaa696f4, 0xaa69904, 0x6144b39a75479889),
                (0x95f5260, 0x95f537c, 0xcab7610b59d05c8e),
                (0x5f1da34, 0x5f1dc98, 0x2f102d1befe03230),
                (0x7c4cea0, 0x7c4cfd8, 0xc23d7e9f4e210818),
                (0x115abc, 0x115b74, 0x37d66c3f95f8a7b7),
                (0x9e25c00, 0x9e25cfc, 0xeba33aa4709435d7),
                (0xa5b2b4c, 0xa5b2b90, 0x7dbb1c824eb9935a),
                (0xab6778c, 0xab677cc, 0xaadb86a818c8a102),
                (0x9db04d0, 0x9db05a8, 0x798ca880c4b0294c),
                (0x9f9cc7c, 0x9f9ccc4, 0x340569a41e8197e9),
            ],
            // Whether a box needs a hitbox (+0xab32ce8) reads this, group, hover_style and group_hover.
            hitbox_behavior: 0x4ef,
            // The box's layout request (+0xab2ffbc) loads [+0x3c8] as its id.
            element_id: 0x3c8,
            source: 0x4f8,
            // An icon's transformation is 0x58 bytes now, with its tag inside: not read.
            svg_transform: 0,
            style_default: 0xaa3e1a4,
            hover_style: 0x498,
            group: 0x3f0,
            group_hover: 0x408,
            text_replace: 0xa232b4c,
            downgrade: 0xab29d18,
            layout: Layout { button_click: 0x2e8, button_variant: 0x357, switch_change: 0x248, picture_style: 0x448 },
        },
        // Its twin at +0xa7297e8 returns (found, colour) instead of the address.
        theme: [(0x9fd13d0, 0x9fd1508, 0x7f32db5b07b13194), (0xa733698, 0xa73d55c, 0xc239851f3b9d7e25)],
        colour_table: (96, 3008),
        icons: Icons { settings: 554, puzzle: 513, paintbrush: 438, download: 166, refresh: 531, wrench: 703, controller: 318, slash: 573, wand: 394 },
    },
    Build {
        name: "Stable 2.0.102170",
        menu: MenuBuild {
            row: 0x21feac,
            ctx: 0x39f5330,
            // Another list's push of 0xa8-byte items, as on 2.0.101652.
            push: 0xde6e6b4,
            logout_id: 0x109b8786,
            list_from_slot: 0x1b0 - 0x1540,
            check: (0x1b40cc, 0x1b41dc, 0x75c0977ec9e8e686),
        },
        page: PageBuild {
            content: 0x215584,
            page_at: 0x3e8,
            section_page: 25,
            sidebar: 0x23fb54,
            title: 0x90c84f4,
            set_page: 0x18d0a0,
            notify: 0xa9e8e0c,
            notify_table: 0x578,
            check: [
                (0x215584, 0x215668, 0x1024306e10ba61bf),
                (0x190394, 0x1910f8, 0xcb3140662b1f0376),
                (0xaa694f8, 0xaa696f4, 0x6ea5d95f84f57704),
                (0x23fb54, 0x23fc8c, 0xb6ff7d6b01a76cf5),
                (0x18d0a0, 0x18d28c, 0x9785b44999d5d5dc),
                (0xa9e8e0c, 0xa9e9438, 0xae773ede3239888a),
                (0x90c84f4, 0x90c8bbc, 0x279a6855d3bf6491),
            ],
            layer: (0x70408c4, 0x704257c, 0xf800628b323426ca),
            scroll: (0x6fdb888, 0x6fdc428, 0xee7e79c4a9f0fcb8),
            // Takes only the window now.
            next_frame: (0xaa0c0f8, 0xaa0c138, 0xffe2e749017cdc94),
        },
        ui: UiBuild {
            div_new: 0xab67214,
            style_mut: 0xab73f2c,
            push: 0xaae4288,
            child_div: 0xaae6ab8,
            child_button: 0x80206b8,
            into_any: 0xaa696f4,
            button_new: 0x95f5260,
            row: 0x5f1da34,
            // Not +0x696e8dc: nearly the same code, but another widget.
            switch_new: 0x7c4cec4,
            switch_into_div: 0x115abc,
            interactivity_mut: 0xab74b48,
            // Another crate's push of a boxed closure, as on 2.0.101652.
            listen: 0xdc10738,
            hovered: 0xa9ede7c,
            input_new: 0x47c1408,
            field_new: 0x980b8d4,
            field_into_any: 0x99f1470,
            field_text: 0xa102474,
            img_new: 0x9e25c00,
            img_into_any: 0xa5b2b4c,
            svg_new: 0xab6778c,
            svg_path: 0x9db04d0,
            svg_into_any: 0x9f9cc7c,
            text: 0xaa694f8,
            check: [
                (0xab67214, 0xab67364, 0xe7c57fc5e1ceaece),
                (0xab73f2c, 0xab73f9c, 0xd6ea955dea112fe2),
                (0x47c1408, 0x47c1668, 0x2360a4f6d26aa512),
                (0x980b8d4, 0x980b9a4, 0x465dd7b2b8dae991),
                (0x99f1470, 0x99f1520, 0x19b001c3d84a4077),
                (0xa102474, 0xa10260c, 0xc2878d5fad2aecea),
                (0xab74b48, 0xab74ba4, 0x6302e14a7c23e645),
                (0xdc10738, 0xdc107b4, 0xd02d2da183d6b4ea),
                (0xa9ede7c, 0xa9edf3c, 0x863983e2a81cd66e),
                (0xaae4288, 0xaae44a0, 0x2c6a2516a10e5233),
                (0xaae6ab8, 0xaae6b40, 0xf5541523612a072a),
                (0x80206b8, 0x8020740, 0x80f4883edb42af45),
                (0xaa696f4, 0xaa69904, 0x8aac5befd2698fe9),
                (0x95f5260, 0x95f537c, 0xcab7610b59d05c8e),
                (0x5f1da34, 0x5f1dc98, 0x53f6b8939fc568c4),
                (0x7c4cec4, 0x7c4cffc, 0x0ba08ba55d050d79),
                (0x115abc, 0x115b74, 0xb5dad2a87a788a85),
                (0x9e25c00, 0x9e25cfc, 0x24d72f78f61cef9d),
                (0xa5b2b4c, 0xa5b2b90, 0xac79e87cb75cfba9),
                (0xab6778c, 0xab677cc, 0xaadb86a818c8a102),
                (0x9db04d0, 0x9db05a8, 0x5e5108a418a869c2),
                (0x9f9cc7c, 0x9f9ccc4, 0xcc8fb80d6edf8fbf),
            ],
            // Whether a box needs a hitbox (+0xab32ce8) reads this, group, hover_style and group_hover.
            hitbox_behavior: 0x4ef,
            // The box's layout request (+0xab2ffbc) loads [+0x3c8] as its id.
            element_id: 0x3c8,
            source: 0x4f8,
            // An icon's transformation is 0x58 bytes now, with its tag inside: not read.
            svg_transform: 0,
            style_default: 0xaa3e1a4,
            hover_style: 0x498,
            group: 0x3f0,
            group_hover: 0x408,
            text_replace: 0xa232b4c,
            downgrade: 0xab29d18,
            layout: Layout { button_click: 0x2e8, button_variant: 0x357, switch_change: 0x248, picture_style: 0x448 },
        },
        // Its twin at +0xa7297e8 returns (found, colour) instead of the address.
        theme: [(0x9fd13d0, 0x9fd1508, 0x40e586e72f089a86), (0xa733698, 0xa73d55c, 0x88409c551c4789b0)],
        colour_table: (96, 3008),
        icons: Icons { settings: 554, puzzle: 513, paintbrush: 438, download: 166, refresh: 531, wrench: 703, controller: 318, slash: 573, wand: 394 },
    },
];

static CHOSEN: AtomicUsize = AtomicUsize::new(usize::MAX);

/// Vinny's own tables, then reviewed ones from `builds/*.json` in its folder.
fn tables() -> &'static [&'static Build] {
    static T: std::sync::OnceLock<Vec<&'static Build>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut out: Vec<&'static Build> = BUILDS.iter().collect();
        if let Some(dir) = crate::data_dir().map(|d| d.join("builds")) {
            for (path, b) in load_dir(&dir) {
                if out.iter().any(|o| o.menu.check == b.menu.check) { continue; }
                crate::log(&format!("builds: loaded {} from {}", b.name, path.file_name().map_or(String::new(), |f| f.to_string_lossy().into_owned())));
                out.push(Box::leak(Box::new(b)));
            }
        }
        out
    })
}

/// The reviewed tables in `dir`. Drafts (not `"reviewed": true`) and broken
/// files are skipped with a log line: a draft never switches anything on.
pub fn load_dir(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Build)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        let name = path.file_name().map_or(String::new(), |f| f.to_string_lossy().into_owned());
        let parsed = std::fs::read_to_string(&path).map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).map_err(|e| e.to_string()))
            .and_then(|v| if v["reviewed"] == true { from_json(&v) } else { Err("a draft (not reviewed yet)".into()) });
        match parsed {
            Ok(b) => out.push((path, b)),
            Err(e) => crate::log(&format!("builds: skipped {name}: {e}")),
        }
    }
    out
}

/// The table for the running build (the first one until [`choose`] found one).
pub fn get() -> &'static Build {
    let t = tables();
    t.get(CHOSEN.load(Ordering::Relaxed)).copied().unwrap_or(t[0])
}

// ---- Tables as JSON: numbers as hex text, ranges as [start, end, hash]. ----

use serde_json::{Value, json};

fn h(v: u64) -> Value { Value::String(format!("{v:#x}")) }
fn t3(t: (u64, u64, u64)) -> Value { json!([h(t.0), h(t.1), h(t.2)]) }

pub fn to_json(b: &Build) -> Value {
    let (m, p, u) = (&b.menu, &b.page, &b.ui);
    let l = &u.layout;
    let layout = json!({ "button_click": h(l.button_click as u64), "button_variant": h(l.button_variant as u64),
                         "switch_change": h(l.switch_change as u64), "picture_style": h(l.picture_style as u64) });
    json!({
        "format": 1,
        "name": b.name,
        "menu": { "row": h(m.row), "ctx": h(m.ctx), "push": h(m.push), "logout_id": h(m.logout_id), "list_from_slot": m.list_from_slot, "check": t3(m.check) },
        "page": { "content": h(p.content), "page_at": h(p.page_at), "section_page": p.section_page, "sidebar": h(p.sidebar), "title": h(p.title),
                  "set_page": h(p.set_page), "notify": h(p.notify), "notify_table": h(p.notify_table), "check": p.check.iter().map(|&c| t3(c)).collect::<Vec<_>>(),
                  "layer": t3(p.layer), "next_frame": t3(p.next_frame), "scroll": t3(p.scroll) },
        "ui": { "div_new": h(u.div_new), "style_mut": h(u.style_mut), "push": h(u.push), "child_div": h(u.child_div), "child_button": h(u.child_button),
                "into_any": h(u.into_any), "button_new": h(u.button_new), "row": h(u.row), "switch_new": h(u.switch_new), "switch_into_div": h(u.switch_into_div),
                "interactivity_mut": h(u.interactivity_mut), "listen": h(u.listen), "hovered": h(u.hovered), "input_new": h(u.input_new), "field_new": h(u.field_new),
                "field_into_any": h(u.field_into_any), "field_text": h(u.field_text), "img_new": h(u.img_new), "img_into_any": h(u.img_into_any), "svg_new": h(u.svg_new),
                "svg_path": h(u.svg_path), "svg_into_any": h(u.svg_into_any), "text": h(u.text), "check": u.check.iter().map(|&c| t3(c)).collect::<Vec<_>>(),
                "hitbox_behavior": h(u.hitbox_behavior as u64), "element_id": h(u.element_id as u64), "source": h(u.source as u64), "svg_transform": h(u.svg_transform as u64),
                "style_default": h(u.style_default), "hover_style": h(u.hover_style as u64),
                "group": h(u.group as u64), "group_hover": h(u.group_hover as u64),
                "text_replace": h(u.text_replace), "downgrade": h(u.downgrade),
                "layout": layout },
        "theme": [t3(b.theme[0]), t3(b.theme[1])],
        "colour_table": [b.colour_table.0, b.colour_table.1],
        "icons": { "settings": b.icons.settings, "puzzle": b.icons.puzzle, "paintbrush": b.icons.paintbrush, "download": b.icons.download,
                   "refresh": b.icons.refresh, "wrench": b.icons.wrench, "controller": b.icons.controller, "wand": b.icons.wand, "slash": b.icons.slash },
    })
}

pub fn from_json(v: &Value) -> Result<Build, String> {
    if v["format"] != 1 { return Err("unknown table format".into()); }
    fn num(v: &Value, key: &str) -> Result<u64, String> {
        match v {
            Value::String(s) => u64::from_str_radix(s.trim_start_matches("0x"), 16).map_err(|_| format!("{key}: not a hex number")),
            Value::Number(n) => n.as_u64().ok_or(format!("{key}: not a whole number")),
            _ => Err(format!("{key} is missing")),
        }
    }
    let n = |o: &Value, k: &str| num(&o[k], k);
    let nz = |o: &Value, k: &str| n(o, k).and_then(|x| if x == 0 { Err(format!("{k} wasn't found (0)")) } else { Ok(x) });
    let tri = |x: &Value, k: &str| -> Result<(u64, u64, u64), String> {
        let a = x.as_array().filter(|a| a.len() == 3).ok_or(format!("{k}: needs [start, end, hash]"))?;
        Ok((num(&a[0], k)?, num(&a[1], k)?, num(&a[2], k)?))
    };
    fn many<const N: usize>(x: &Value, k: &str, tri: &dyn Fn(&Value, &str) -> Result<(u64, u64, u64), String>) -> Result<[(u64, u64, u64); N], String> {
        let a = x.as_array().filter(|a| a.len() == N).ok_or(format!("{k}: needs {N} ranges"))?;
        let v: Vec<_> = a.iter().map(|e| tri(e, k)).collect::<Result<_, _>>()?;
        v.try_into().map_err(|_| format!("{k}: needs {N} ranges"))
    }
    let (m, p, u) = (&v["menu"], &v["page"], &v["ui"]);
    let ct = v["colour_table"].as_array().filter(|a| a.len() == 2).ok_or("colour_table: needs [record, size]")?;
    Ok(Build {
        name: Box::leak(v["name"].as_str().ok_or("name is missing")?.to_string().into_boxed_str()),
        menu: MenuBuild {
            row: nz(m, "row")?, ctx: nz(m, "ctx")?, push: nz(m, "push")?, logout_id: nz(m, "logout_id")?,
            list_from_slot: m["list_from_slot"].as_i64().ok_or("list_from_slot is missing")?,
            check: tri(&m["check"], "menu check")?,
        },
        page: PageBuild {
            content: nz(p, "content")?, page_at: nz(p, "page_at")?,
            section_page: u8::try_from(n(p, "section_page")?).map_err(|_| "section_page too big")?,
            sidebar: nz(p, "sidebar")?, title: nz(p, "title")?, set_page: nz(p, "set_page")?, notify: nz(p, "notify")?,
            // Newer than format 1's first tables: missing means the first builds' place.
            notify_table: if p["notify_table"].is_null() { 0x570 } else { nz(p, "notify_table")? },
            check: many::<7>(&p["check"], "page check", &tri)?,
            layer: tri(&p["layer"], "layer")?, next_frame: tri(&p["next_frame"], "next_frame")?, scroll: tri(&p["scroll"], "scroll")?,
        },
        ui: UiBuild {
            div_new: nz(u, "div_new")?, style_mut: nz(u, "style_mut")?, push: nz(u, "push")?, child_div: nz(u, "child_div")?, child_button: nz(u, "child_button")?,
            into_any: nz(u, "into_any")?, button_new: nz(u, "button_new")?, row: nz(u, "row")?, switch_new: nz(u, "switch_new")?, switch_into_div: nz(u, "switch_into_div")?,
            interactivity_mut: nz(u, "interactivity_mut")?, listen: nz(u, "listen")?, hovered: nz(u, "hovered")?, input_new: nz(u, "input_new")?, field_new: nz(u, "field_new")?,
            field_into_any: nz(u, "field_into_any")?, field_text: nz(u, "field_text")?, img_new: nz(u, "img_new")?, img_into_any: nz(u, "img_into_any")?, svg_new: nz(u, "svg_new")?,
            svg_path: nz(u, "svg_path")?, svg_into_any: nz(u, "svg_into_any")?, text: nz(u, "text")?,
            check: many::<22>(&u["check"], "ui check", &tri)?,
            hitbox_behavior: nz(u, "hitbox_behavior")? as usize, source: nz(u, "source")? as usize, svg_transform: n(u, "svg_transform")? as usize,
            // Newer than format 1's first tables: missing means unknown.
            element_id: n(u, "element_id").unwrap_or(0) as usize,
            style_default: n(u, "style_default").unwrap_or(0), hover_style: n(u, "hover_style").unwrap_or(0) as usize,
            group: n(u, "group").unwrap_or(0) as usize, group_hover: n(u, "group_hover").unwrap_or(0) as usize,
            text_replace: n(u, "text_replace").unwrap_or(0), downgrade: n(u, "downgrade").unwrap_or(0),
            layout: if u["layout"].is_null() { FIRST_LAYOUT } else {
                let at = |k: &str| nz(&u["layout"], k).map(|x| x as usize);
                Layout { button_click: at("button_click")?, button_variant: at("button_variant")?, switch_change: at("switch_change")?, picture_style: at("picture_style")? }
            },
        },
        theme: many::<2>(&v["theme"], "theme", &tri)?,
        colour_table: (num(&ct[0], "colour_table")? as usize, num(&ct[1], "colour_table")? as usize),
        // Newer than format 1's first tables: missing means the first builds' numbers.
        icons: if v["icons"].is_null() { FIRST_ICONS } else {
            let icon = |k: &str| nz(&v["icons"], k).and_then(|x| u16::try_from(x).map_err(|_| format!("icon {k}: too big")));
            Icons { settings: icon("settings")?, puzzle: icon("puzzle")?, paintbrush: icon("paintbrush")?, download: icon("download")?,
                    refresh: icon("refresh")?, wrench: icon("wrench")?, controller: icon("controller")?, slash: icon("slash")?,
                    // Tables saved before there was a wand show the puzzle piece.
                    wand: if v["icons"]["wand"].is_null() { icon("puzzle")? } else { icon("wand")? } }
        },
    })
}

/// A function Vinny calls or hooks: what it is for, and its offset.
pub struct Place { pub name: &'static str, pub at: u64 }

/// Every function in a table, named for the Patch Helper. Field offsets, page
/// numbers and ids aren't functions: [`by_hand`] lists those.
pub fn places(b: &Build) -> Vec<Place> {
    let (m, p, u) = (&b.menu, &b.page, &b.ui);
    let mut out = vec![
        Place { name: "Settings sidebar: builds a row", at: m.row },
        Place { name: "Settings sidebar: a row's context", at: m.ctx },
        Place { name: "Settings sidebar: adds a row", at: m.push },
        Place { name: "Settings page: draws the content", at: p.content },
        Place { name: "Settings page: the sidebar", at: p.sidebar },
        Place { name: "Settings page: the title", at: p.title },
        Place { name: "Settings page: switches page", at: p.set_page },
        Place { name: "Settings page: redraws a view", at: p.notify },
        Place { name: "Settings page: the screen's layer", at: p.layer.0 },
        Place { name: "Settings page: the sidebar's scroll", at: p.scroll.0 },
        Place { name: "Settings page: asks for a frame", at: p.next_frame.0 },
        Place { name: "Builder: a box", at: u.div_new },
        Place { name: "Builder: a box's style", at: u.style_mut },
        Place { name: "Builder: adds a child", at: u.push },
        Place { name: "Builder: box in a box", at: u.child_div },
        Place { name: "Builder: button in a box", at: u.child_button },
        Place { name: "Builder: box to element", at: u.into_any },
        Place { name: "Builder: a button", at: u.button_new },
        Place { name: "Builder: a settings row", at: u.row },
        Place { name: "Builder: a switch", at: u.switch_new },
        Place { name: "Builder: switch in a box", at: u.switch_into_div },
        Place { name: "Builder: a box's clicks", at: u.interactivity_mut },
        Place { name: "Builder: listens for a click", at: u.listen },
        Place { name: "Builder: hover", at: u.hovered },
        Place { name: "Builder: a text box's state", at: u.input_new },
        Place { name: "Builder: a text box", at: u.field_new },
        Place { name: "Builder: text box to element", at: u.field_into_any },
        Place { name: "Builder: reads a text box", at: u.field_text },
        Place { name: "Builder: a picture", at: u.img_new },
        Place { name: "Builder: picture to element", at: u.img_into_any },
        Place { name: "Builder: an icon", at: u.svg_new },
        Place { name: "Builder: an icon's file", at: u.svg_path },
        Place { name: "Builder: icon to element", at: u.svg_into_any },
        Place { name: "Builder: text", at: u.text },
        Place { name: "Builder: an empty style", at: u.style_default },
        Place { name: "Builder: puts text in a text box", at: u.text_replace },
        Place { name: "Builder: a weak handle", at: u.downgrade },
        Place { name: "Theme: sets the colours", at: b.theme[0].0 },
        Place { name: "Theme: looks a colour up", at: b.theme[1].0 },
    ];
    out.retain(|p| p.at != 0);
    out
}

/// What the matcher can't find: numbers inside Discord's data, checked by reading code.
pub fn by_hand(b: &Build) -> Vec<(&'static str, String)> {
    vec![
        ("Log Out row's id", format!("{:#x}", b.menu.logout_id)),
        ("Where the sidebar keeps its list, from a row", b.menu.list_from_slot.to_string()),
        ("Where a page keeps its number", format!("{:#x}", b.page.page_at)),
        ("Vinny's page number", b.page.section_page.to_string()),
        ("A box's hover flag", format!("{:#x}", b.ui.hitbox_behavior)),
        ("Where a box keeps its element id", format!("{:#x}", b.ui.element_id)),
        ("Where a picture keeps its file", format!("{:#x}", b.ui.source)),
        ("Where an icon keeps its turn", format!("{:#x}", b.ui.svg_transform)),
        ("Where a box keeps its hover style", format!("{:#x}", b.ui.hover_style)),
        ("Where a box keeps its group, and its group hover style", format!("{:#x}, {:#x}", b.ui.group, b.ui.group_hover)),
        ("Where buttons, switches and pictures keep what Vinny sets", format!("{:x?}", b.ui.layout)),
        ("Where notify keeps the views to redraw, in the app", format!("{:#x}", b.page.notify_table)),
        ("Theme record size, colour table size", format!("{}, {}", b.colour_table.0, b.colour_table.1)),
        ("Icon numbers, by place in Discord's list of icon names", format!("{:?}", b.icons)),
    ]
}

/// All known tables.
pub fn all() -> &'static [&'static Build] { tables() }

/// Picks the table whose Log Out section matches this executable.
pub fn choose(m: &vinny_hook::macho::MachO) -> Option<&'static Build> {
    let t = tables();
    let i = t.iter().position(|b| crate::settings_menu::section_hash(m, b.menu.check) == Some(b.menu.check.2))?;
    CHOSEN.store(i, Ordering::Relaxed);
    Some(t[i])
}

/// The table [`choose`] found for the running Discord, if any.
pub fn chosen() -> Option<&'static Build> {
    tables().get(CHOSEN.load(Ordering::Relaxed)).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_tables_survive_json() {
        for b in &BUILDS {
            let mut v = to_json(b);
            v["reviewed"] = true.into();
            let back = from_json(&v).unwrap();
            assert_eq!(to_json(&back), to_json(b), "{}", b.name);
        }
    }

    #[test]
    fn icons_survive_json_and_old_tables_keep_the_first_numbers() {
        let mut v = to_json(&BUILDS[2]);
        assert_eq!(from_json(&v).unwrap().icons, BUILDS[2].icons);
        v.as_object_mut().unwrap().remove("icons");
        assert_eq!(from_json(&v).unwrap().icons, FIRST_ICONS, "saved before tables had icons");
        v["icons"] = json!({ "settings": 547 });
        assert!(from_json(&v).is_err(), "some but not all");
    }

    #[test]
    fn tables_without_a_layout_keep_the_first_one() {
        let mut v = to_json(&BUILDS[2]);
        v["ui"].as_object_mut().unwrap().remove("layout");
        v["page"].as_object_mut().unwrap().remove("notify_table");
        let old = from_json(&v).unwrap();
        assert_eq!((old.ui.layout, old.page.notify_table), (FIRST_LAYOUT, 0x570));
        v["ui"]["layout"] = json!({ "button_click": "0x2c0" });
        assert!(from_json(&v).is_err(), "some but not all");
    }

    /// Needs the frozen copies of both stable builds: each picks its own table, whose
    /// every guard matches and whose hooked functions can be hooked.
    #[test]
    #[ignore]
    fn the_frozen_builds_match_their_tables() {
        let home = std::env::var("HOME").unwrap();
        for b in &BUILDS[2..] {
            let version = b.name.trim_start_matches("Stable ");
            let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-{version}/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
            let m = vinny_hook::macho::MachO::parse(&file).unwrap();
            let matching: Vec<&str> = BUILDS.iter().filter(|b| crate::settings_menu::section_hash(&m, b.menu.check) == Some(b.menu.check.2)).map(|b| b.name).collect();
            assert_eq!(matching, [b.name]);
            let (p, u) = (&b.page, &b.ui);
            for r in p.check.iter().chain(&u.check).chain(&b.theme).chain([&p.layer, &p.scroll, &p.next_frame]) {
                assert_eq!(crate::settings_menu::section_hash(&m, *r), Some(r.2), "{}: {:#x}", b.name, r.0);
            }
            // Everything hooked: the menu's row, the page's functions, the theme.
            for at in [b.menu.row, p.content, p.sidebar, p.title, p.layer.0, p.scroll.0, b.theme[0].0] {
                assert_eq!(vinny_hook::points::hookable(&m, m.text_base + at), Ok(()), "{}: {at:#x}", b.name);
            }
            for place in places(b) {
                assert_eq!(m.function_of(m.text_base + place.at), Some(m.text_base + place.at), "{}: {}", b.name, place.name);
            }
        }
    }

    #[test]
    fn drafts_and_holes_are_refused() {
        let mut v = to_json(&BUILDS[1]);
        v["ui"]["div_new"] = "0x0".into();
        assert!(from_json(&v).err().unwrap().contains("div_new"));
        let dir = std::env::temp_dir().join(format!("vinny-builds-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut draft = to_json(&BUILDS[1]);
        std::fs::write(dir.join("draft.json"), draft.to_string()).unwrap();
        assert!(load_dir(&dir).is_empty(), "a draft never loads");
        draft["reviewed"] = true.into();
        std::fs::write(dir.join("draft.json"), draft.to_string()).unwrap();
        assert_eq!(load_dir(&dir).len(), 1);
    }
}
