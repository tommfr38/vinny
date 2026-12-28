//! FakeProfileThemes' part of its settings: how to set your own colours, two pickers and
//! "Copy 3y3". The colours of profiles are changed in `profile_themes.rs`.

#![allow(unsafe_op_in_unsafe_fn)]

use std::sync::atomic::{AtomicU64, Ordering};

use vinny::core::Effect;
use vinny::plugins::fake_profile_themes::{encode, Colours};

use crate::category_dialog::{colour, hex, parse, swatch, SWATCHES};
use crate::ui;

const TAG: u64 = 0x4650_5448_0000_0000;
const COPY: u64 = TAG | 0x1_0000;
/// Plus 0x100 for the accent, plus the swatch's number.
const SWATCH: u64 = TAG | 0x2_0000;

/// The colours in your own bio when your profile was last drawn, as `1 << 48 | primary << 24 | accent`.
static MINE: AtomicU64 = AtomicU64::new(0);

/// Your own profile was asked for, with these colours in its bio.
pub(crate) fn seen_mine(colours: Option<Colours>) {
    MINE.store(colours.map_or(0, |[a, b]| 1 << 48 | (a as u64) << 24 | b as u64), Ordering::Relaxed);
}

/// What the two boxes start with, as Vencord: your bio's colours, or black.
pub(crate) fn start_with(which: usize) -> String {
    let mine = MINE.load(Ordering::Relaxed);
    hex((mine >> if which == 0 { 24 } else { 0 }) as u32 & 0xff_ffff)
}

/// The names the two boxes are kept under.
pub(crate) const BOXES: [&str; 2] = ["FakeProfileThemes primary", "FakeProfileThemes accent"];

pub(crate) fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// `boxes`: the two text boxes, if they could be made.
pub(crate) fn clicked(action: u64, args: [u64; 3], boxes: Option<[ui::Entity; 2]>) {
    let Some(boxes) = boxes else { return };
    let [_, window, app] = args;
    let i = (action & 0xffff) as usize;
    match action & !0xffff {
        // The boxes' states are Discord's; this is a click on its UI thread, with its window and app.
        COPY => {
            let [a, b] = boxes.map(|b| parse(&unsafe { ui::field_text(&b, app) }));
            let (Some(a), Some(b)) = (a, b) else { return };
            crate::native::effects(vec![Effect::Copy(encode([a, b])), Effect::Toast("Copied to clipboard!".into())]);
        }
        SWATCH => if let (Some(b), Some(&rgb)) = (boxes.get(i >> 8), SWATCHES.get(i & 0xff)) {
            unsafe { ui::set_field_text(b, app, window, &hex(rgb)) };
        },
        _ => return,
    }
    crate::settings_page::redraw(args);
}

/// Vencord's "Usage" and "Color pickers".
///
/// # Safety
/// From a draw, on Discord's UI thread; `boxes` as for [`clicked`].
pub(crate) unsafe fn settings_block(boxes: Option<[ui::Entity; 2]>, app: Option<u64>) -> ui::Div {
    use crate::question::{line, outline};
    let mut block = ui::column(8.0);
    ui::style(&mut block).width_fraction(1.0);
    line(&mut block, "Usage", |s| { s.medium().text_size(16.0); });
    line(&mut block, "After enabling this plugin, you will see custom colors in the profiles of other people using compatible plugins.", |s| { s.text_size(14.0); });
    line(&mut block, "To set your own profile theme colors:", |s| { s.bold().text_size(14.0); });
    for text in [
        "\u{2014} Use the color pickers below to choose your colors",
        "\u{2014} Click the \"Copy 3y3\" button",
        "\u{2014} Paste the invisible text anywhere in your bio",
    ] { line(&mut block, text, |s| { s.text_size(14.0); }); }
    line(&mut block, "Color pickers", |s| { s.medium().text_size(16.0); });
    let (Some(boxes), Some(app)) = (boxes, app) else {
        line(&mut block, "Can't be edited here on this Discord yet", |s| { s.text_size(14.0); });
        return block;
    };
    let mut good = true;
    for (i, (name, input)) in ["Primary", "Accent"].into_iter().zip(&boxes).enumerate() {
        let chosen = parse(&ui::field_text(input, app));
        good &= chosen.is_some();
        line(&mut block, name, |s| { s.text_size(12.0); });
        let mut row = ui::div();
        ui::style(&mut row).flex_row().center().gap(8.0).width_fraction(1.0);
        let mut shown = ui::div();
        let style = ui::style(&mut shown);
        style.size(40.0, 40.0).radius(8.0).border(1.0, outline());
        if let Some(rgb) = chosen { style.background(colour(rgb)); }
        ui::add_div(&mut row, shown);
        let mut place = ui::column(0.0);
        ui::style(&mut place).width(120.0);
        ui::add_field(&mut place, input, "#000000");
        ui::add_div(&mut row, place);
        let mut lines = ui::column(4.0);
        for (r, colours) in SWATCHES.chunks(10).enumerate() {
            let mut line = ui::div();
            ui::style(&mut line).flex_row().gap(4.0);
            for (c, &rgb) in colours.iter().enumerate() {
                let n = r * 10 + c;
                ui::add_div(&mut line, swatch(SWATCH | (i as u64) << 8 | n as u64, rgb, 18.0, 18.0, (chosen == Some(rgb)).then_some(12.0), outline()));
            }
            ui::add_div(&mut lines, line);
        }
        ui::add_div(&mut row, lines);
        ui::add_div(&mut block, row);
    }
    if good {
        ui::add_button(&mut block, ui::secondary(ui::button("vinny-copy-3y3", "Copy 3y3", COPY)));
    } else {
        line(&mut block, "A colour is six digits, such as #5865F2.", |s| { s.text_size(14.0); });
    }
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_boxes_start_with_your_own_colours() {
        assert_eq!([0, 1].map(start_with), ["#000000", "#000000"]);
        seen_mine(Some([0x1234, 0xabcdef]));
        assert_eq!([0, 1].map(start_with), ["#001234", "#ABCDEF"]);
        seen_mine(None);
        assert_eq!(start_with(0), "#000000");
        assert!(owns(SWATCH | 0x113) && !owns(5) && !crate::auto_dnd::owns(COPY) && !crate::question::owns(COPY));
    }
}
