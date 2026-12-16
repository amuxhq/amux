//! Readability of every shipped palette over real rendered frames.

use ratatui::style::Color;
use shot::seen::Seen;
use tui::theme::{ColorMode, READABLE_TRIM, Theme, ansi_rgb, contrast};
use wire::claude_ask::Body as Ask;

/// The palettes are only a claim until something paints with them: walk
/// the cells of real frames and hold every painted glyph to the floor
/// below.
#[test]
fn every_theme_paints_a_readable_frame() {
    for theme in [
        Theme::dark(ColorMode::TrueColor),
        Theme::dark(ColorMode::Ansi),
        Theme::light(ColorMode::TrueColor),
        Theme::light(ColorMode::Ansi),
    ] {
        let surface = match theme.mode {
            ColorMode::TrueColor => theme.tokens.background.rgb,
            ColorMode::Ansi => ansi_rgb(theme.tokens.background.ansi),
        };
        let painted = |color: Color| match color {
            Color::Rgb(red, green, blue) => (red, green, blue),
            Color::Reset => surface,
            face => ansi_rgb(face),
        };
        let mut w = app_world::World::new(1);
        let here = w.machine("studio");
        let mut seen = Seen::with(w, here, app_term::TermConfig::default(), theme);
        let agent = seen.agent("fix-login");
        seen.here
            .agent_says(&agent, "The **login** works: `just test` passes.");
        seen.w.settle();
        let home = seen.draw().clone();
        seen.open(&agent);
        seen.here.say(&agent, "and the docs");
        seen.w.settle();
        let working = seen.draw().clone();
        let ask = wire::ClaudePermissionAsk {
            tool_name: "Bash".to_owned(),
            description: "rm -r build".to_owned(),
            ..Default::default()
        };
        seen.here.agent_asks(&agent, "one", Ask::Permission(ask));
        seen.w.advance(600);
        let asking = seen.draw().clone();
        for (state, buffer) in [("home", home), ("working", working), ("asking", asking)] {
            for cell in buffer.content() {
                if cell.symbol().trim().is_empty() {
                    continue;
                }
                // A hairline rule separates and is never read, so it sits
                // below the floor on purpose.
                if cell.symbol() == "─" && cell.fg == theme.color(theme.tokens.hairline) {
                    continue;
                }
                let ratio = contrast(painted(cell.fg), painted(cell.bg));
                assert!(
                    ratio >= READABLE_TRIM,
                    "{state} {:?} {:?} paints {:?} at {ratio:.1}:1, {:?} on {:?}",
                    theme.tokens.background.rgb,
                    theme.mode,
                    cell.symbol(),
                    cell.fg,
                    cell.bg
                );
            }
        }
    }
}
