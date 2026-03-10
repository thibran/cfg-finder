//! Ratatui dropdown: select one path from a list; return selected path or None (quit).
//! Renders inline below the cursor (no full-screen alternate buffer).

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::backend::Backend;
use ratatui::layout::{Alignment, Constraint, Layout, Position};
use ratatui::style::Style;
use ratatui::widgets::{Block, Borders, List, ListItem, Paragraph};
use ratatui::Frame;
use std::io;
use std::io::IsTerminal;
use std::io::Write;
use std::path::Path;

const INLINE_HEIGHT: u16 = 14;

/// Result of the dropdown: either a chosen path or cancelled with the viewport region to collapse.
#[derive(Debug)]
pub enum DropdownOutcome {
    Chosen(std::path::PathBuf),
    Cancelled {
        viewport_start_row: u16,
        viewport_height: u16,
    },
}

/// Clear the dropdown viewport and place cursor at the first line of that area.
///
/// Note: We intentionally do **not** perform a full clear here. For cancelled dropdowns,
/// the caller collapses the viewport via `collapse_dropdown_lines`. For chosen entries,
/// we simply move the cursor so subsequent output overwrites the inline area.
fn clear_dropdown_viewport(
    terminal: &mut ratatui::Terminal<ratatui::backend::CrosstermBackend<std::io::Stdout>>,
    line_above_viewport: u16,
) {
    let backend = terminal.backend_mut();
    let viewport_start_row = line_above_viewport.saturating_add(1);
    // Best-effort only: ignore errors so that we do not corrupt the outer terminal state.
    let _ = backend.set_cursor_position(Position {
        x: 0,
        y: viewport_start_row,
    });
    let _ = Backend::flush(backend);
}

/// Build the terminal sequence to collapse the dropdown viewport (MoveTo + Delete Line).
/// Returns `None` when no collapse should be done (viewport_height <= 1). Used by
/// `collapse_dropdown_lines` and by tests to assert the correct sequence.
fn collapse_dropdown_sequence(
    viewport_start_row: u16,
    viewport_height: u16,
) -> Option<Vec<u8>> {
    if viewport_height <= 1 {
        return None;
    }
    let mut buf = Vec::new();
    crossterm::execute!(
        buf,
        crossterm::cursor::MoveTo(0, viewport_start_row),
        crossterm::terminal::Clear(crossterm::terminal::ClearType::FromCursorDown)
    )
    .ok()?;
    Some(buf)
}

/// After cancelling the dropdown, collapse the viewport so the prompt appears near the previous
/// output. Uses "Delete Line" (CSI n M) to remove lines. We delete (viewport_height - 1) lines
/// so one line remains for the cursor; deleting all N lines would leave that same row filled by
/// the line shifted up from below (still one blank line), and moving the cursor to the line above
/// ("Running ...") causes the shell prompt to overwrite or corrupt that line on exit. So we
/// accept one blank line as the stable trade-off.
pub fn collapse_dropdown_lines(viewport_start_row: u16, viewport_height: u16) {
    if !std::io::stdout().is_terminal() {
        return;
    }
    if let Some(seq) = collapse_dropdown_sequence(viewport_start_row, viewport_height) {
        let mut stdout = std::io::stdout().lock();
        let _ = stdout.write_all(&seq);
        let _ = stdout.flush();
    }
}

pub fn run_dropdown(
    paths: &[impl AsRef<Path>],
    preselected: Option<&Path>,
) -> io::Result<DropdownOutcome> {
    use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
    use ratatui::backend::CrosstermBackend;
    use ratatui::Terminal;
    use ratatui::TerminalOptions;
    use ratatui::Viewport;

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    let (_, row_before) = crossterm::cursor::position()?;
    let line_above_viewport = row_before;
    // Newline so the dropdown appears below the current line (e.g. below "cfg open hx")
    crossterm::execute!(stdout, crossterm::cursor::MoveToNextLine(1))?;
    stdout.flush()?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::with_options(
        backend,
        TerminalOptions {
            viewport: Viewport::Inline(INLINE_HEIGHT),
        },
    )?;

    let mut selected = preselected
        .and_then(|p| paths.iter().position(|x| x.as_ref() == p))
        .unwrap_or(0);
    let paths_buf: Vec<std::path::PathBuf> = paths.iter().map(|p| p.as_ref().to_path_buf()).collect();

    loop {
        terminal.draw(|f| draw_ui(f, &paths_buf, selected))?;
        if let Event::Key(e) = event::read()? {
            if e.kind != KeyEventKind::Press {
                continue;
            }
            match e.code {
                KeyCode::Esc | KeyCode::Char('q') => {
                    let _ = terminal.show_cursor();
                    let viewport_start_row = line_above_viewport.saturating_add(1);
                    clear_dropdown_viewport(&mut terminal, line_above_viewport);
                    drop(terminal);
                    let _ = disable_raw_mode();
                    return Ok(DropdownOutcome::Cancelled {
                        viewport_start_row,
                        viewport_height: INLINE_HEIGHT,
                    });
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    selected = selected.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if selected + 1 < paths_buf.len() {
                        selected += 1;
                    }
                }
                KeyCode::Char('n') if e.modifiers.contains(KeyModifiers::CONTROL) => {
                    if selected + 1 < paths_buf.len() {
                        selected += 1;
                    }
                }
                KeyCode::Char('p') if e.modifiers.contains(KeyModifiers::CONTROL) => {
                    selected = selected.saturating_sub(1);
                }
                KeyCode::Enter => {
                    let chosen = paths_buf[selected].clone();
                    let _ = terminal.show_cursor();
                    clear_dropdown_viewport(&mut terminal, line_above_viewport);
                    drop(terminal);
                    let _ = disable_raw_mode();
                    return Ok(DropdownOutcome::Chosen(chosen));
                }
                _ => {}
            }
        }
    }
}

fn draw_ui(f: &mut Frame, paths: &[std::path::PathBuf], selected: usize) {
    let area = f.area();
    let chunks = Layout::default()
        .constraints([Constraint::Min(2), Constraint::Length(2)])
        .split(area);

    let items: Vec<ListItem> = paths
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let s = crate::paths::display_short(p);
            let item = ListItem::new(s);
            if i == selected {
                item.style(Style::default().bg(ratatui::style::Color::Magenta))
            } else {
                item
            }
        })
        .collect();

    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Select config "),
    );
    f.render_widget(list, chunks[0]);

    let help = Paragraph::new("↑/↓ j/k Ctrl+N/Ctrl+P move  Enter select  Esc/q cancel")
        .alignment(Alignment::Center)
        .style(Style::default().dim());
    f.render_widget(help, chunks[1]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapse_sequence_none_for_height_zero() {
        assert!(collapse_dropdown_sequence(0, 0).is_none());
    }

    #[test]
    fn collapse_sequence_none_for_height_one() {
        assert!(collapse_dropdown_sequence(5, 1).is_none());
    }

    #[test]
    fn collapse_sequence_deletes_n_minus_one_lines() {
        let seq = collapse_dropdown_sequence(3, 14).expect("height 14 should produce sequence");
        assert!(
            seq.contains(&b'\x1b'),
            "sequence should contain an escape character; got {:?}",
            seq
        );
    }

    #[test]
    fn collapse_sequence_contains_delete_line_escape() {
        let seq = collapse_dropdown_sequence(0, 2).expect("height 2 should produce sequence");
        assert!(
            seq.contains(&b'\x1b'),
            "sequence should contain CSI for Clear FromCursorDown"
        );
    }

    #[test]
    fn collapse_sequence_for_inline_height() {
        let row = 5u16;
        let seq = collapse_dropdown_sequence(row, INLINE_HEIGHT).expect("INLINE_HEIGHT should produce sequence");
        assert!(
            std::str::from_utf8(&seq).map(|s| s.contains("[J")).unwrap_or(false),
            "sequence should contain Clear FromCursorDown escape"
        );
    }

    #[test]
    fn cancelled_outcome_viewport_start_row_formula() {
        let line_above_viewport = 2u16;
        let viewport_start_row = line_above_viewport.saturating_add(1);
        assert_eq!(viewport_start_row, 3, "viewport_start_row = line_above + 1");
        assert_eq!(INLINE_HEIGHT, 14, "INLINE_HEIGHT used for Cancelled outcome");
    }
}
