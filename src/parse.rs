use crate::render::{char_display_w, display_width, Color, Line, Style, Styled};
use pulldown_cmark::{Alignment, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

fn heading_style(level: HeadingLevel) -> Style {
    let fg = match level {
        HeadingLevel::H1 | HeadingLevel::H2 => Color::BrightCyan,
        _ => Color::BrightBlue,
    };
    Style {
        fg,
        bg: Color::Reset,
        bold: level <= HeadingLevel::H3,
        italic: false,
        underline: level <= HeadingLevel::H2,
        strikethrough: false,
    }
}

fn code_style() -> Style {
    Style {
        fg: Color::BrightGreen,
        bg: Color::Reset,
        bold: false,
        italic: false,
        underline: false,
        strikethrough: false,
    }
}

fn inline_code_style() -> Style {
    Style {
        fg: Color::BrightGreen,
        bg: Color::Reset,
        bold: false,
        italic: false,
        underline: false,
        strikethrough: false,
    }
}

fn link_style() -> Style {
    Style {
        fg: Color::BrightBlue,
        bg: Color::Reset,
        bold: false,
        italic: false,
        underline: true,
        strikethrough: false,
    }
}

fn plain() -> Style {
    Style::default()
}

/// The rendered document.
#[derive(Debug)]
pub struct Document {
    pub lines: Vec<Line>,
}

/// Accumulates inline (paragraph/heading/list-item) content before wrapping.
#[derive(Default)]
struct Block {
    runs: Vec<Styled>,
}

impl Block {
    fn push(&mut self, text: &str, style: Style) {
        if text.is_empty() {
            return;
        }
        if let Some(last) = self.runs.last_mut() {
            if last.style == style {
                last.text.push_str(text);
                return;
            }
        }
        self.runs.push(Styled::new(text, style));
    }
}

/// Wrap styled runs into lines of at most `width`, breaking on whitespace.
/// Words are kept whole; only words wider than `width` are split.
fn wrap_runs(runs: &[Styled], width: usize) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut cur: Vec<Styled> = Vec::new();
    let mut cur_w = 0usize;
    let mut space: Vec<Styled> = Vec::new();
    let mut space_w = 0usize;
    // Current word: kept separate so it can move to the next line whole.
    let mut word: Vec<Styled> = Vec::new();
    let mut word_w = 0usize;

    let flush_line = |lines: &mut Vec<Line>, cur: &mut Vec<Styled>, cur_w: &mut usize| {
        if !cur.is_empty() {
            lines.push(Line {
                runs: std::mem::take(cur),
            });
            *cur_w = 0;
        }
    };

    for run in runs {
        for ch in run.text.chars() {
            let cw = char_display_w(ch);
            if ch == ' ' || ch == '\t' {
                if word.is_empty() {
                    // No word pending: whitespace attaches to the current line.
                    space.push(Styled::new(&ch.to_string(), run.style));
                    space_w += cw;
                } else {
                    // End of a word: commit word + trailing whitespace to the line.
                    for s in word.drain(..) {
                        cur.push(s);
                    }
                    cur_w += word_w;
                    word_w = 0;
                    space.push(Styled::new(&ch.to_string(), run.style));
                    space_w += cw;
                }
                continue;
            }

            if word.is_empty() {
                // Starting a new word: flush the line if it won't fit.
                if cur_w + space_w + cw > width && !cur.is_empty() {
                    flush_line(&mut lines, &mut cur, &mut cur_w);
                    space.clear();
                    space_w = 0;
                }
                for s in space.drain(..) {
                    cur.push(s);
                }
                cur_w += space_w;
                space_w = 0;
            }

            // The word would outgrow the current line with this char: move it
            // to a fresh line (only if the word itself fits on one line).
            if cur_w + word_w + cw > width && !cur.is_empty() && word_w + cw <= width {
                flush_line(&mut lines, &mut cur, &mut cur_w);
            }

            // Add the char to the current word.
            word.push(Styled::new(&ch.to_string(), run.style));
            word_w += cw;

            // A word too wide for the line is split at the width boundary.
            if word_w > width && !cur.is_empty() {
                // Move the overlong word to a fresh line first.
                flush_line(&mut lines, &mut cur, &mut cur_w);
            }
            while word_w > width && !word.is_empty() {
                // Take as many chars of `word` as fit on a fresh line.
                let mut take = Vec::new();
                let mut w = 0usize;
                while let Some(first) = word.first() {
                    let fw = display_width(&first.text);
                    if w + fw > width && !take.is_empty() {
                        break;
                    }
                    w += fw;
                    take.push(word.remove(0));
                    if w >= width {
                        break;
                    }
                }
                word_w -= w;
                flush_line(&mut lines, &mut take, &mut w);
            }
        }
    }
    // Commit the last word, wrapping to a new line if needed.
    if !word.is_empty() {
        if cur_w + space_w + word_w > width && !cur.is_empty() {
            flush_line(&mut lines, &mut cur, &mut cur_w);
            space.clear();
        }
        for s in space.drain(..) {
            cur.push(s);
        }
        for s in word.drain(..) {
            cur.push(s);
        }
    }
    for s in space.drain(..) {
        cur.push(s);
    }
    if !cur.is_empty() {
        lines.push(Line {
            runs: std::mem::take(&mut cur),
        });
    }
    if lines.is_empty() {
        lines.push(Line { runs: vec![] });
    }
    lines
}

/// Parse markdown into styled display lines wrapped to `width`.
pub fn render_markdown(source: &str, width: usize) -> Document {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_FOOTNOTES);
    opts.insert(Options::ENABLE_HEADING_ATTRIBUTES);
    opts.insert(Options::ENABLE_TASKLISTS);
    let parser = Parser::new_ext(source, opts);

    let mut out: Vec<Line> = Vec::new();
    let mut block = Block::default();
    let mut block_marker: Option<String> = None;
    let mut block_indent = 0usize;
    let mut para_styles: Vec<Style> = Vec::new();

    // list state
    let mut list_kind: Vec<bool> = Vec::new(); // true = ordered
    let mut list_counter: Vec<u32> = Vec::new();

    // heading/code
    let mut head_style: Option<Style> = None;
    let mut in_code = false;
    let mut code_buf = String::new();

    // table state
    let mut in_table = false;
    let mut table_aligns: Vec<Alignment> = Vec::new();
    let mut table_rows: Vec<Vec<Vec<Styled>>> = Vec::new();
    let mut table_cur_row: Vec<Vec<Styled>> = Vec::new();

    fn flush_inline(
        out: &mut Vec<Line>,
        block: &mut Block,
        width: usize,
        marker: &mut Option<String>,
        indent: usize,
    ) {
        let runs = std::mem::take(&mut block.runs);
        if runs.is_empty() {
            return;
        }
        let wrap_w = width.saturating_sub(indent + marker.as_ref().map_or(0, |m| display_width(m)));
        let lines = wrap_runs(&runs, wrap_w);
        let mut first = true;
        for mut ln in lines {
            if let Some(m) = marker.take() {
                let mut prefix = Vec::new();
                for ch in m.chars() {
                    prefix.push(Styled::new(&ch.to_string(), plain()));
                }
                for p in prefix.into_iter().rev() {
                    ln.runs.insert(0, p);
                }
            }
            if !first {
                let pad = " ".repeat(indent);
                ln.runs.insert(0, Styled::new(&pad, plain()));
            }
            out.push(ln);
            first = false;
        }
    }

    for event in parser {
        match event {
            Event::Start(tag) => match tag {
                Tag::Heading { level, .. } => {
                    flush_inline(&mut out, &mut block, width, &mut block_marker, block_indent);
                    head_style = Some(heading_style(level));
                }
                Tag::CodeBlock(_) => {
                    flush_inline(&mut out, &mut block, width, &mut block_marker, block_indent);
                    in_code = true;
                    code_buf.clear();
                }
                Tag::List(start) => {
                    flush_inline(&mut out, &mut block, width, &mut block_marker, block_indent);
                    list_kind.push(start.is_some());
                    list_counter.push(1);
                }
                Tag::Item => {
                    let ordered = list_kind.last().copied().unwrap_or(false);
                    if ordered {
                        let n = list_counter.last().copied().unwrap_or(1);
                        if let Some(c) = list_counter.last_mut() {
                            *c += 1;
                        }
                        block_marker = Some(format!("{n}. "));
                    } else {
                        block_marker = Some("• ".to_string());
                    }
                    block_indent = list_kind.len().saturating_sub(1) * 2 + 2;
                }
                Tag::Paragraph => {}
                Tag::Table(aligns) => {
                    flush_inline(&mut out, &mut block, width, &mut block_marker, block_indent);
                    in_table = true;
                    table_aligns = aligns;
                    table_rows.clear();
                }
                Tag::TableHead => {}
                Tag::TableRow => {
                    table_cur_row.clear();
                }
                Tag::TableCell => {
                    table_cur_row.push(Vec::new());
                }
                Tag::Emphasis => para_styles.push(st_italic()),
                Tag::Strong => para_styles.push(st_bold()),
                Tag::Strikethrough => para_styles.push(st_strike()),
                Tag::Link { .. } => para_styles.push(link_style()),
                Tag::Image { .. } => para_styles.push(st_image()),
                Tag::FootnoteDefinition(_) | Tag::BlockQuote(_) => {}
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Heading(_) => {
                    flush_inline(&mut out, &mut block, width, &mut block_marker, block_indent);
                    head_style = None;
                    out.push(Line { runs: vec![] });
                }
                TagEnd::CodeBlock => {
                    in_code = false;
                    for ln in code_buf.trim_end_matches('\n').split('\n') {
                        out.push(Line {
                            runs: vec![Styled::new(ln.trim_end_matches(' '), code_style())],
                        });
                    }
                    out.push(Line { runs: vec![] });
                    code_buf.clear();
                }
                TagEnd::List(_) => {
                    flush_inline(&mut out, &mut block, width, &mut block_marker, block_indent);
                    list_kind.pop();
                    list_counter.pop();
                    block_indent = list_kind.len().saturating_mul(2);
                    out.push(Line { runs: vec![] });
                }
                TagEnd::Item => {
                    flush_inline(&mut out, &mut block, width, &mut block_marker, block_indent);
                }
                TagEnd::Paragraph => {
                    flush_inline(&mut out, &mut block, width, &mut block_marker, block_indent);
                    out.push(Line { runs: vec![] });
                }
                TagEnd::Table => {
                    in_table = false;
                    prune_table_rows(&mut table_rows);
                    render_table(&table_rows, &table_aligns, width, &mut out);
                    out.push(Line { runs: vec![] });
                }
                TagEnd::TableHead => {
                    if !table_cur_row.is_empty() {
                        table_rows.push(std::mem::take(&mut table_cur_row));
                    }
                }
                TagEnd::TableRow => {
                    if !table_cur_row.is_empty() {
                        table_rows.push(std::mem::take(&mut table_cur_row));
                    }
                }
                TagEnd::TableCell => {}
                TagEnd::Emphasis => {
                    para_styles.pop();
                }
                TagEnd::Strong => {
                    para_styles.pop();
                }
                TagEnd::Strikethrough => {
                    para_styles.pop();
                }
                TagEnd::Link => {
                    para_styles.pop();
                }
                TagEnd::Image => {
                    para_styles.pop();
                }
                _ => {}
            },
            Event::Code(text) => {
                if in_code {
                    code_buf.push_str(&text);
                    continue;
                }
                let style = inline_code_style();
                if in_table {
                    if let Some(cell) = table_cur_row.last_mut() {
                        cell.push(Styled::new(&text, style));
                    }
                } else {
                    block.push(&text, style);
                }
            }
            Event::Text(text) => {
                if in_code {
                    code_buf.push_str(&text);
                    continue;
                }
                let style = current_inline(&para_styles, head_style);
                if in_table {
                    if let Some(cell) = table_cur_row.last_mut() {
                        cell.push(Styled::new(&text, style));
                    }
                } else {
                    block.push(&text, style);
                }
            }
            Event::SoftBreak => {
                if in_table {
                    if let Some(cell) = table_cur_row.last_mut() {
                        cell.push(Styled::new(" ", plain()));
                    }
                } else if !in_code {
                    block.push(" ", plain());
                }
            }
            Event::HardBreak => {
                if in_table {
                    // Force a line break inside the current table cell.
                    if let Some(cell) = table_cur_row.last_mut() {
                        cell.push(Styled::new("\n", plain()));
                    }
                } else if !in_code {
                    flush_inline(&mut out, &mut block, width, &mut block_marker, block_indent);
                }
            }
            Event::Rule => {
                flush_inline(&mut out, &mut block, width, &mut block_marker, block_indent);
                let spans = width.saturating_sub(2).max(1);
                let rule = "─".repeat(spans);
                out.push(Line {
                    runs: vec![Styled::new(
                        &format!("  {rule}"),
                        Style {
                            fg: Color::BrightBlack,
                            bg: Color::Reset,
                            ..plain()
                        },
                    )],
                });
                out.push(Line { runs: vec![] });
            }
            Event::TaskListMarker(checked) => {
                block.push(if checked { "[x] " } else { "[ ] " }, plain());
            }
            Event::InlineMath(s) | Event::DisplayMath(s) => {
                block.push("$", inline_code_style());
                block.push(&s, inline_code_style());
                block.push("$", inline_code_style());
            }
            Event::Html(h) | Event::InlineHtml(h) => {
                block.push(&h, st_html());
            }
            Event::FootnoteReference(_) => {}
        }
    }

    flush_inline(&mut out, &mut block, width, &mut block_marker, block_indent);

    Document { lines: out }
}

fn prune_table_rows(rows: &mut Vec<Vec<Vec<Styled>>>) {
    while let Some(last) = rows.last() {
        if last.iter().all(|c| c.is_empty()) {
            rows.pop();
        } else {
            break;
        }
    }
}

fn st_bold() -> Style {
    Style {
        fg: Color::Unset,
        bg: Color::Reset,
        bold: true,
        italic: false,
        underline: false,
        strikethrough: false,
    }
}

fn st_italic() -> Style {
    Style {
        fg: Color::Unset,
        bg: Color::Reset,
        bold: false,
        italic: true,
        underline: false,
        strikethrough: false,
    }
}

fn st_strike() -> Style {
    Style {
        fg: Color::Unset,
        bg: Color::Reset,
        bold: false,
        italic: false,
        underline: false,
        strikethrough: true,
    }
}

fn st_image() -> Style {
    Style {
        fg: Color::BrightMagenta,
        bg: Color::Reset,
        bold: false,
        italic: true,
        underline: true,
        strikethrough: false,
    }
}

fn st_html() -> Style {
    Style {
        fg: Color::BrightBlack,
        bg: Color::Reset,
        bold: false,
        italic: false,
        underline: false,
        strikethrough: false,
    }
}

fn current_inline(para_styles: &[Style], head_style: Option<Style>) -> Style {
    let mut s = head_style.unwrap_or_default();
    for st in para_styles {
        match st.fg {
            Color::Unset => {}
            c => s.fg = c,
        }
        s.bold |= st.bold;
        s.italic |= st.italic;
        s.underline |= st.underline;
        s.strikethrough |= st.strikethrough;
    }
    s
}

/// Render a table. `rows[0]` is the header row.
fn render_table(rows: &[Vec<Vec<Styled>>], aligns: &[Alignment], width: usize, out: &mut Vec<Line>) {
    if rows.is_empty() {
        return;
    }
    let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    if ncols == 0 {
        return;
    }

    // Per-column natural widths: the widest unwrapped line in each cell.
    // Hard breaks inside a cell don't inflate the column width.
    let mut col_w = vec![0usize; ncols];
    for row in rows {
        for (ci, cell) in row.iter().enumerate() {
            let w = cell_natural_width(cell);
            if w > col_w[ci] {
                col_w[ci] = w;
            }
        }
    }

    // Each cell gets one space of padding left and right.
    for w in col_w.iter_mut() {
        *w += 2;
    }

    // Table visual width = sum(col_w) + ncols + 1 (vertical separators).
    let border_w = ncols + 1;
    let avail = width.saturating_sub(border_w);
    let total: usize = col_w.iter().sum();
    if total > avail {
        shrink_columns(&mut col_w, avail);
    }

    let header_style = Style {
        fg: Color::BrightYellow,
        bg: Color::Reset,
        bold: true,
        italic: false,
        underline: false,
        strikethrough: false,
    };
    let sepc = Style {
        fg: Color::BrightBlack,
        bg: Color::Reset,
        ..plain()
    };

    let top = table_border('┌', '┬', '┐', '─', &col_w);
    let header_div = table_border('╞', '╪', '╡', '═', &col_w);
    let row_div = table_border('├', '┼', '┤', '─', &col_w);
    let bottom = table_border('└', '┴', '┘', '─', &col_w);

    out.push(Line {
        runs: vec![Styled::new(&top, sepc)],
    });

    for (ri, row) in rows.iter().enumerate() {
        let is_header = ri == 0;

        // Wrap each cell to its column's inner width, producing one or more
        // display lines per cell.
        let mut wrapped_cells: Vec<Vec<Vec<Styled>>> = Vec::with_capacity(ncols);
        for (ci, &cw) in col_w.iter().enumerate() {
            let inner = cw.saturating_sub(2).max(1);
            let cell = row.get(ci).cloned().unwrap_or_default();
            let mut cell_lines = wrap_cell(&cell, inner);
            if is_header {
                for ln in cell_lines.iter_mut() {
                    for r in ln.iter_mut() {
                        r.style.bold = true;
                        if r.style.fg == Color::Reset || r.style.fg == Color::Unset {
                            r.style.fg = header_style.fg;
                        }
                    }
                }
            }
            wrapped_cells.push(cell_lines);
        }
        let height = wrapped_cells.iter().map(|c| c.len()).max().unwrap_or(1);

        for li in 0..height {
            let mut lruns: Vec<Styled> = Vec::new();
            lruns.push(Styled::new("│", sepc));
            for (ci, &cw) in col_w.iter().enumerate() {
                let inner = cw.saturating_sub(2).max(1);
                let runs = wrapped_cells[ci].get(li).cloned().unwrap_or_default();
                let content_w: usize = runs.iter().map(|r| display_width(&r.text)).sum();
                let pad = inner.saturating_sub(content_w);
                let align = aligns.get(ci).copied().unwrap_or(Alignment::None);
                let (pl, pr) = match align {
                    Alignment::Right => (pad, 0),
                    Alignment::Center => (pad / 2, pad - pad / 2),
                    _ => (0, pad),
                };
                lruns.push(Styled::new(" ", plain()));
                lruns.push(Styled::new(&" ".repeat(pl), plain()));
                lruns.extend(runs);
                lruns.push(Styled::new(&" ".repeat(pr), plain()));
                lruns.push(Styled::new(" ", plain()));
                lruns.push(Styled::new("│", sepc));
            }
            out.push(Line { runs: lruns });
        }
        if is_header {
            out.push(Line {
                runs: vec![Styled::new(&header_div, sepc)],
            });
        } else if ri < rows.len() - 1 {
            out.push(Line {
                runs: vec![Styled::new(&row_div, sepc)],
            });
        }
    }
    out.push(Line {
        runs: vec![Styled::new(&bottom, sepc)],
    });
}

/// The natural (unwrapped) width of a cell: the width of its widest line.
fn cell_natural_width(cell: &[Styled]) -> usize {
    let mut widest = 0usize;
    let mut line_w = 0usize;
    for run in cell {
        for ch in run.text.chars() {
            if ch == '\n' {
                widest = widest.max(line_w);
                line_w = 0;
            } else {
                line_w += char_display_w(ch);
            }
        }
    }
    widest.max(line_w)
}

/// Wrap a cell's runs into display lines of at most `width` columns.
/// '\n' in the cell (a hard break) forces a line break. Trailing spaces
/// are trimmed from each line.
fn wrap_cell(cell: &[Styled], width: usize) -> Vec<Vec<Styled>> {
    let mut lines: Vec<Vec<Styled>> = Vec::new();
    let mut seg: Vec<Styled> = Vec::new();

    for run in cell {
        for ch in run.text.chars() {
            if ch == '\n' {
                lines.extend(wrap_runs(&seg, width).into_iter().map(|l| l.runs));
                seg.clear();
            } else if let Some(last) = seg.last_mut() {
                if last.style == run.style {
                    last.text.push(ch);
                } else {
                    seg.push(Styled::new(&ch.to_string(), run.style));
                }
            } else {
                seg.push(Styled::new(&ch.to_string(), run.style));
            }
        }
    }
    lines.extend(wrap_runs(&seg, width).into_iter().map(|l| l.runs));

    for ln in lines.iter_mut() {
        trim_line_end(ln);
    }
    if lines.is_empty() {
        lines.push(Vec::new());
    }
    lines
}

/// Remove trailing spaces/tabs from a line's runs.
fn trim_line_end(runs: &mut Vec<Styled>) {
    while let Some(last) = runs.last_mut() {
        let trimmed = last.text.trim_end_matches([' ', '\t']);
        if trimmed.is_empty() {
            runs.pop();
        } else {
            last.text = trimmed.to_string();
            break;
        }
    }
}

fn table_border(left: char, junction: char, right: char, fill: char, col_w: &[usize]) -> String {
    let mut s = String::new();
    s.push(left);
    for (i, w) in col_w.iter().enumerate() {
        s.extend(std::iter::repeat_n(fill, *w));
        if i < col_w.len() - 1 {
            s.push(junction);
        }
    }
    s.push(right);
    s
}

/// Reduce column widths until their sum is <= `avail`, shrinking the widest
/// columns first.
fn shrink_columns(col_w: &mut [usize], avail: usize) {
    loop {
        let total: usize = col_w.iter().sum();
        if total <= avail || col_w.iter().all(|&w| w == 0) {
            break;
        }
        if let Some(maxi) = col_w
            .iter()
            .enumerate()
            .filter(|(_, &w)| w > 0)
            .max_by_key(|(_, &w)| w)
            .map(|(i, _)| i)
        {
            col_w[maxi] -= 1;
        } else {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(line: &Line) -> String {
        line.runs.iter().map(|r| r.text.as_str()).collect()
    }

    #[test]
    fn renders_table_with_borders() {
        let md = "| A | B |\n|---|---|\n| 1 | 22 |\n| 333 | 4 |\n";
        let doc = render_markdown(md, 60);
        let lines: Vec<String> = doc.lines.iter().map(plain).collect();
        assert!(lines.iter().any(|l| l.starts_with("┌")), "{lines:?}");
        assert!(lines.iter().any(|l| l.starts_with("╞")), "{lines:?}");
        assert!(lines.iter().any(|l| l.starts_with("├")), "{lines:?}");
        assert!(lines.iter().any(|l| l.starts_with("└")), "{lines:?}");
        // header text must be present
        assert!(lines.iter().any(|l| l.contains("A") && l.contains("B")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("333")), "{lines:?}");
        // every output row must fit the terminal width
        for l in &lines {
            assert!(display_width(l) <= 60, "too wide: {l:?}");
        }
    }

    #[test]
    fn shrinks_wide_table_to_fit_terminal() {
        let md = "| ColOne | ColTwo | ColThree |\n|---|---|---|\n| a | bbb | ccccc |\n";
        let doc = render_markdown(md, 20);
        for l in &doc.lines {
            let p = plain(l);
            assert!(display_width(&p) <= 20, "too wide: {p:?}");
        }
    }

    #[test]
    fn table_rows_have_vertical_borders() {
        let md = "| A | B |\n|---|---|\n| 1 | 2 |\n";
        let doc = render_markdown(md, 60);
        let lines: Vec<String> = doc.lines.iter().map(plain).collect();
        let row = lines.iter().find(|l| l.contains("A") && l.contains("B")).unwrap();
        assert!(row.starts_with("│"), "{row}");
        assert!(row.ends_with("│"), "{row}");
        let body = lines.iter().find(|l| l.contains('1') && l.contains('2')).unwrap();
        assert!(body.starts_with("│ ") && body.ends_with(" │"), "{body}");
        // double-line header divider
        assert!(
            lines.iter().any(|l| l.starts_with('╞') && l.ends_with('╡')),
            "{lines:?}"
        );
    }

    #[test]
    fn wraps_long_cell_content_to_multiple_lines() {
        let md = "| Col A | Col B |\n|---|---|\n| this is a very long cell content that should wrap instead of being cropped | short |\n| x | y |\n";
        let doc = render_markdown(md, 40);
        let lines: Vec<String> = doc.lines.iter().map(plain).collect();
        // no cropping: all words must appear somewhere
        for word in ["content", "cropped", "instead", "short"] {
            assert!(lines.iter().any(|l| l.contains(word)), "missing {word}: {lines:?}");
        }
        // body row occupies more than one display line
        let body: Vec<&String> = lines
            .iter()
            .filter(|l| l.starts_with('│') && !l.contains("Col A"))
            .collect();
        assert!(body.len() >= 3, "expected multiline cell: {lines:?}");
        // every row line has the same display width and fits the terminal
        let w = display_width(body[0]);
        for l in &lines {
            assert!(display_width(l) <= 40, "too wide: {l:?}");
        }
        for l in &body {
            assert_eq!(display_width(l), w, "uneven row width: {l:?}");
        }
    }

    #[test]
    fn hard_break_in_cell_forces_new_line() {
        let md = "| A |\n|---|\n| one\\\ntwo |\n";
        let doc = render_markdown(md, 40);
        let lines: Vec<String> = doc.lines.iter().map(plain).collect();
        assert!(lines.iter().any(|l| l.contains("one")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("two")), "{lines:?}");
        for l in &lines {
            assert!(display_width(l) <= 40, "too wide: {l:?}");
        }
    }

    #[test]
    fn splits_unbreakable_long_words_in_cells() {
        let md = "| A | B |\n|---|---|\n| abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ | x |\n";
        let doc = render_markdown(md, 20);
        let lines: Vec<String> = doc.lines.iter().map(plain).collect();
        for l in &lines {
            assert!(display_width(l) <= 20, "too wide: {l:?}");
        }
        // no content lost: concatenating the first column's text yields the original word
        let first_col: String = lines
            .iter()
            .filter(|l| l.starts_with('│'))
            .filter_map(|l| l.split('│').nth(1).map(|s| s.trim().to_string()))
            .collect();
        assert!(
            first_col.contains("abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
            "{first_col}"
        );
    }

    #[test]
    fn word_ending_at_width_boundary_does_not_overflow() {
        // "a bbbbbb" with a narrow first column used to produce one extra
        // display column, pushing the cell's right border one to the right.
        let md = "| A | B |\n|---|---|\n| a bbbbbb | xxxxxxxxxxxxxx |\n";
        let doc = render_markdown(md, 20);
        let lines: Vec<String> = doc.lines.iter().map(plain).collect();
        for l in &lines {
            assert!(display_width(l) <= 20, "too wide ({}) {l:?}", display_width(l));
        }
        // all table lines must have equal display width
        let widths: std::collections::BTreeSet<usize> = lines
            .iter()
            .filter(|l| !l.is_empty())
            .map(|l| display_width(l))
            .collect();
        assert_eq!(widths.len(), 1, "uneven table widths: {lines:?}");
    }

    #[test]
    fn exhaustive_wrap_width_check() {
        // Brute-force small word-length combinations around the wrap boundary.
        for w1 in 1..8usize {
            for w2 in 1..8usize {
                for w3 in 1..8usize {
                    let text = format!(
                        "{} {} {}",
                        "a".repeat(w1),
                        "b".repeat(w2),
                        "c".repeat(w3)
                    );
                    let md = format!("| A | B |\n|---|---|\n| {text} | {} |\n", "x".repeat(30));
                    for width in 20..30usize {
                        let doc = render_markdown(&md, width);
                        for line in &doc.lines {
                            let p = plain(line);
                            assert!(
                                display_width(&p) <= width,
                                "overflow w1={w1} w2={w2} w3={w3} width={width}: {p:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn wraps_paragraphs_to_width() {
        let md = "Lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod.";
        let doc = render_markdown(md, 24);
        assert!(doc.lines.len() > 1, "expected wrapping");
        for l in &doc.lines {
            assert!(display_width(&plain(l)) <= 24, "line too wide");
        }
    }

    #[test]
    fn styles_headings_differently() {
        let md = "# Big\n\n## Medium\n\n### Small\n";
        let doc = render_markdown(md, 60);
        let h1 = doc.lines.iter().find(|l| plain(l) == "Big").unwrap();
        let h2 = doc.lines.iter().find(|l| plain(l) == "Medium").unwrap();
        let h3 = doc.lines.iter().find(|l| plain(l) == "Small").unwrap();
        assert_eq!(h1.runs[0].style.fg, Color::BrightCyan);
        assert_eq!(h2.runs[0].style.fg, Color::BrightCyan);
        assert_eq!(h3.runs[0].style.fg, Color::BrightBlue);
        assert!(h1.runs[0].style.bold);
        assert!(h1.runs[0].style.underline);
        assert!(!h3.runs[0].style.underline);
    }

    #[test]
    fn handles_ordered_and_bullet_lists() {
        let md = "- alpha\n- beta\n\n1. first\n2. second\n";
        let doc = render_markdown(md, 60);
        let lines: Vec<String> = doc.lines.iter().map(plain).collect();
        assert!(lines.iter().any(|l| l.contains("• alpha")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("1. first")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("2. second")), "{lines:?}");
    }
}