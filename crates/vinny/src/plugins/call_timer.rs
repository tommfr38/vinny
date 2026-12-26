//! CallTimer (port of Vencord's): how long you have been in a call, in the voice panel, and how
//! long someone else has, on the card their row in a voice channel shows. The loader reads the
//! start from Discord and draws both (`call_timer.rs`); this has the settings and the format.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

/// Vencord's `formatDuration`, from whole seconds: "30d 23:00:42", or `human` "30d 23h 0m 42s".
pub fn format_duration(seconds: u64, human: bool) -> String {
    let (days, hours, minutes, seconds) = (seconds / 86400, seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
    let with_hours = days != 0 || hours != 0;
    let mut out = if days != 0 { format!("{days}d ") } else { String::new() };
    if human {
        if with_hours { out += &format!("{hours}h "); }
        if with_hours || minutes != 0 { out += &format!("{minutes}m "); }
        out + &format!("{seconds}s")
    } else {
        if with_hours { out += &format!("{hours:02}:"); }
        out + &format!("{minutes:02}:{seconds:02}")
    }
}

pub struct CallTimer;

impl Plugin for CallTimer {
    fn name(&self) -> &'static str { "CallTimer" }
    fn description(&self) -> &'static str { "Adds a timer to vcs" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("callTimer") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "format", title: "Format", description: "The timer format. This can be any valid moment.js format",
                kind: OptKind::Select { options: &[("stopwatch", "30d 23:00:42"), ("human", "30d 23h 00m 42s")], default: "stopwatch" } },
            Opt { key: "showInHoverCard", title: "Show In Hover Card", description: "Show how long a user has been connected when hovering over them in a voice channel", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        if ctx.config.str("format") == "human" { ctx.tweak("call-timer-human")?; }
        if ctx.config.bool("showInHoverCard") { ctx.tweak("call-timer-card")?; }
        ctx.tweak("call-timer")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Config;

    #[test]
    fn formats_as_vencord_does() {
        for (seconds, stopwatch, human) in [
            (0, "00:00", "0s"), (75, "01:15", "1m 15s"), (3600, "01:00:00", "1h 0m 0s"), (3725, "01:02:05", "1h 2m 5s"),
            (86400, "1d 00:00:00", "1d 0h 0m 0s"), (30 * 86400 + 23 * 3600 + 42, "30d 23:00:42", "30d 23h 0m 42s"),
        ] {
            assert_eq!((format_duration(seconds, false).as_str(), format_duration(seconds, true).as_str()), (stopwatch, human));
        }
    }

    #[test]
    fn options_are_vencords() {
        let defaults = Config::new(&CallTimer.options(), None);
        assert_eq!((defaults.str("format"), defaults.bool("showInHoverCard")), ("stopwatch", true));
    }
}
