//! The backend of the TUI, which parks the cursor it hides.

use std::io;

use ratatui::backend::{Backend, ClearType, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};

/// `B`, which knows whether the last frame hid the cursor, so that [`Parked::park`] puts it in
/// a place of its own rather than after the last cell drawn. The terminal tells the system
/// where the cursor is even while it is hidden, and macOS shows the indicator of the input
/// source there, as an input method its window.
pub(crate) struct Parked<B> {
    backend: B,
    hidden: bool,
}

impl<B: Backend> Parked<B> {
    pub(crate) fn new(backend: B) -> Self {
        Self {
            backend,
            hidden: false,
        }
    }

    /// Puts the cursor at `at` if the last frame hid it.
    pub(crate) fn park(&mut self, at: Position) -> Result<(), B::Error> {
        if self.hidden {
            self.backend.set_cursor_position(at)?;
        }
        Ok(())
    }
}

impl<B: Backend> Backend for Parked<B> {
    type Error = B::Error;

    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        self.backend.draw(content)
    }

    fn append_lines(&mut self, n: u16) -> Result<(), Self::Error> {
        self.backend.append_lines(n)
    }

    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        self.backend.hide_cursor()?;
        self.hidden = true;
        Ok(())
    }

    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        self.backend.show_cursor()?;
        self.hidden = false;
        Ok(())
    }

    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> {
        self.backend.get_cursor_position()
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> Result<(), Self::Error> {
        self.backend.set_cursor_position(position)
    }

    fn clear(&mut self) -> Result<(), Self::Error> {
        self.backend.clear()
    }

    fn clear_region(&mut self, clear_type: ClearType) -> Result<(), Self::Error> {
        self.backend.clear_region(clear_type)
    }

    fn size(&self) -> Result<Size, Self::Error> {
        self.backend.size()
    }

    fn window_size(&mut self) -> Result<WindowSize, Self::Error> {
        self.backend.window_size()
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        Backend::flush(&mut self.backend)
    }
}

impl<W: io::Write> io::Write for Parked<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.backend.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        io::Write::flush(&mut self.backend)
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;

    /// Where the cursor is after a frame with `cursor`, parked at (5, 4).
    fn cursor_after(
        terminal: &mut Terminal<Parked<TestBackend>>,
        cursor: Option<Position>,
    ) -> Position {
        terminal
            .draw(|frame| {
                if let Some(cursor) = cursor {
                    frame.set_cursor_position(cursor);
                }
            })
            .unwrap();
        let parked = terminal.backend_mut();
        parked.park(Position::new(5, 4)).unwrap();
        parked.backend.cursor_position()
    }

    #[test]
    fn only_a_frame_that_hides_the_cursor_parks_it() {
        let mut terminal = Terminal::new(Parked::new(TestBackend::new(20, 6))).unwrap();
        let (field, other) = (Position::new(3, 1), Position::new(7, 2));
        assert_eq!(cursor_after(&mut terminal, Some(field)), field);
        assert_eq!(cursor_after(&mut terminal, None), Position::new(5, 4));
        assert_eq!(
            cursor_after(&mut terminal, Some(other)),
            other,
            "shown again"
        );
    }
}
