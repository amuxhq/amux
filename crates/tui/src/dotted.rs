//! A dotted underline, which marks a file the person can open: a style
//! terminals have and ratatui does not name.

use std::io::{self, Write};

use ratatui::backend::{Backend, ClearType, CrosstermBackend, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};
use ratatui::style::Modifier;

/// A bit above those ratatui defines, which its cells and styles carry like
/// any other and its backends write nothing for.
pub const DOTTED: Modifier = Modifier::from_bits_retain(1 << 15);

/// Ratatui's crossterm backend, which also writes [`DOTTED`].
pub struct DottedBackend<W: Write> {
    inner: CrosstermBackend<W>,
}

impl<W: Write> DottedBackend<W> {
    pub fn new(writer: W) -> DottedBackend<W> {
        DottedBackend {
            inner: CrosstermBackend::new(writer),
        }
    }
}

impl<W: Write> Write for DottedBackend<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.inner.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        io::Write::flush(&mut self.inner)
    }
}

impl<W: Write> Backend for DottedBackend<W> {
    type Error = io::Error;

    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        let cells: Vec<_> = content.collect();
        let dotted = |cell: &Cell| cell.modifier.contains(DOTTED);
        for cells in cells.chunk_by(|a, b| dotted(a.2) == dotted(b.2)) {
            if dotted(cells[0].2) {
                // The plain underline first, for a terminal that skips the
                // form with a colon. Each draw ends by resetting every style.
                self.inner.write_all(b"\x1b[4m\x1b[4:4m")?;
            }
            self.inner.draw(cells.iter().copied())?;
        }
        Ok(())
    }

    fn append_lines(&mut self, lines: u16) -> io::Result<()> {
        self.inner.append_lines(lines)
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        self.inner.hide_cursor()
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        self.inner.show_cursor()
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        self.inner.get_cursor_position()
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        self.inner.set_cursor_position(position)
    }

    fn clear(&mut self) -> io::Result<()> {
        self.inner.clear()
    }

    fn clear_region(&mut self, region: ClearType) -> io::Result<()> {
        self.inner.clear_region(region)
    }

    fn size(&self) -> io::Result<Size> {
        self.inner.size()
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        self.inner.window_size()
    }

    fn flush(&mut self) -> io::Result<()> {
        Backend::flush(&mut self.inner)
    }
}

#[cfg(test)]
mod tests {
    use ratatui::style::Style;

    use super::*;

    #[test]
    fn only_dotted_cells_are_underlined_so() {
        let mut plain = Cell::new("a");
        plain.set_style(Style::default().add_modifier(Modifier::BOLD));
        let mut dotted = Cell::new("b");
        dotted.set_style(Style::default().add_modifier(DOTTED));
        let mut out = Vec::new();
        let cells = [(0, 0, &plain), (1, 0, &dotted), (2, 0, &plain)];
        DottedBackend::new(&mut out)
            .draw(cells.into_iter())
            .unwrap();
        let out = String::from_utf8(out).unwrap();
        let (before, after) = out.split_once("\x1b[4m\x1b[4:4m").expect("dotted once");
        assert!(
            before.contains('a') && before.ends_with("\x1b[0m"),
            "{before:?}"
        );
        let (b, rest) = after.split_once("\x1b[0m").expect("reset after");
        assert!(b.contains('b'), "{b:?}");
        assert!(rest.contains('a') && !rest.contains("\x1b[4m"), "{rest:?}");
    }
}
