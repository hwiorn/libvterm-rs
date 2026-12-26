//! Rewrapping the text of the primary screen when its size changes.

use super::{ScreenBuffer, ScreenCell};

/// Second half of a wide character.
const WIDE_TAIL: u32 = u32::MAX;

pub(super) struct Reflowed {
    /// The text in rows of the new width, oldest first.
    pub rows: Vec<Vec<ScreenCell>>,
    /// Whether each row goes on with the text of the row before.
    pub continues: Vec<bool>,
    /// The first of `rows` that stays on the screen.
    pub top: usize,
    /// Whether the last row of the old screen was in use.
    pub full: bool,
    /// Index into `rows` and column. The column is the width if the next
    /// character wraps.
    pub cursor: (usize, usize),
}

fn is_blank(cell: &ScreenCell) -> bool {
    cell.chars[0] == 0 && cell.pen.attrs == 0 && cell.pen.bg.is_default_bg()
}

fn is_wide_tail(cell: Option<&ScreenCell>) -> bool {
    cell.is_some_and(|c| c.chars[0] == WIDE_TAIL)
}

/// Rewrap BUFFER, whose row R continues row R-1 if CONTINUES[R]. CURSOR is the
/// row and column, the latter being the width while a wrap is pending. LENGTHS
/// are those of the first rows, which may not be filled although their lines go on.
pub(super) fn reflow(
    buffer: &ScreenBuffer,
    continues: &[bool],
    cursor: (usize, usize),
    lengths: &[usize],
    new_rows: usize,
    new_cols: usize,
) -> Reflowed {
    let used = (0..buffer.rows)
        .rev()
        .find(|&row| !buffer.get_row(row).iter().all(is_blank))
        .map_or(0, |row| row + 1)
        .max((cursor.0 + 1).min(buffer.rows));
    let mut out = Reflowed {
        rows: Vec::new(),
        continues: Vec::new(),
        top: 0,
        full: used == buffer.rows,
        cursor: (0, 0),
    };

    let mut start = 0;
    while start < used {
        let end = (start + 1..used)
            .find(|&row| !continues[row])
            .unwrap_or(used);
        let mut text: Vec<ScreenCell> = Vec::new();
        let mut cursor_at = None;
        for row in start..end {
            if row == cursor.0 {
                cursor_at = Some(text.len() + cursor.1);
            }
            let cells = buffer.get_row(row);
            let len = if row + 1 == end {
                cells.iter().rposition(|c| !is_blank(c)).map_or(0, |i| i + 1)
            } else if let Some(&len) = lengths.get(row).filter(|&&len| len < buffer.cols) {
                len
            } else if is_blank(&cells[buffer.cols - 1]) && is_wide_tail(buffer.get_row(row + 1).get(1))
            {
                // Left free because the next character was too wide.
                buffer.cols - 1
            } else {
                buffer.cols
            };
            text.extend_from_slice(&cells[..len]);
        }
        let first = out.rows.len();
        wrap(&text, cursor_at, new_cols, &mut out);
        out.continues.resize(out.rows.len(), true);
        out.continues[first] = start == 0 && continues[0];
        start = end;
    }

    let excess = out.rows.len().saturating_sub(new_rows);
    if new_cols == buffer.cols {
        // Keep the newest rows, but not without the cursor.
        out.top = excess.min(out.cursor.0);
    } else {
        // Rows that only need more room now must not be lost.
        out.top = excess;
        out.cursor.0 = out.cursor.0.max(excess);
    }
    out
}

/// Append TEXT to the rows of OUT, and set its cursor if that is in TEXT.
fn wrap(text: &[ScreenCell], cursor_at: Option<usize>, cols: usize, out: &mut Reflowed) {
    let mut line: Vec<ScreenCell> = Vec::with_capacity(cols);
    let mut i = 0;
    while i < text.len() {
        let wide = is_wide_tail(text.get(i + 1)) && !is_wide_tail(text.get(i));
        let width = if wide && cols > 1 { 2 } else { 1 };
        if line.len() + width > cols {
            line.resize(cols, ScreenCell::default());
            out.rows.push(std::mem::replace(&mut line, Vec::with_capacity(cols)));
        }
        let cells = if wide { 2 } else { 1 };
        if let Some(at) = cursor_at.filter(|at| (i..i + cells).contains(at)) {
            out.cursor = (out.rows.len(), line.len() + (at - i).min(width - 1));
        }
        if wide && cols == 1 {
            line.push(ScreenCell::default());
        } else {
            line.extend_from_slice(&text[i..i + width]);
        }
        i += cells;
    }
    match cursor_at {
        Some(at) if at == text.len() => out.cursor = (out.rows.len(), line.len()),
        Some(at) if at > text.len() => {
            let col = line.len() + (at - text.len());
            out.cursor = (out.rows.len(), col.min(cols - 1));
        }
        _ => {}
    }
    line.resize(cols, ScreenCell::default());
    out.rows.push(line);
}
