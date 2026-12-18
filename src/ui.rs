//! Terminal layout and rendering for the summary, charts, and process table.

use std::borrow::Cow;

use ratatui::{
    Frame,
    buffer::{Buffer, CellWidth},
    layout::{Constraint, Layout, Rect},
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Clear, Padding, Paragraph, Wrap},
};

use crate::{
    app::{App, Overlay, ProcessDetail, Sort},
    collect::ProcessStatus,
    history::{History, SECONDS},
};

const LOAD: Color = Color::LightYellow;
const CPU: Color = Color::Cyan;
const MEM: Color = Color::Magenta;
pub const DOT_COLORS: [Color; 10] = [
    Color::Rgb(61, 188, 104),
    Color::Rgb(86, 194, 83),
    Color::Rgb(117, 198, 69),
    Color::Rgb(155, 201, 64),
    Color::Rgb(194, 202, 61),
    Color::Rgb(221, 188, 63),
    Color::Rgb(232, 157, 64),
    Color::Rgb(237, 124, 63),
    Color::Rgb(238, 92, 66),
    Color::Rgb(235, 63, 73),
];
const BANDED_PLOT_ROWS: u16 = DOT_COLORS.len() as u16 / 2;
const MAX_GRAPH_ROWS: u16 = BANDED_PLOT_ROWS + 2;
const COMMAND_LABEL: &str = "COMMAND";
const MAX_PROCESS_ROW_WIDTH: usize = 1024;

fn sections(area: Rect) -> [Rect; 5] {
    // The side-by-side charts share at most a quarter of the terminal rows.
    let graph_rows = (area.height / 4).min(MAX_GRAPH_ROWS);
    let graph_rows = if graph_rows >= 3 { graph_rows } else { 0 };
    let [summary, charts, processes, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(graph_rows),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(area);
    let [cpu, mem] = Layout::horizontal([Constraint::Fill(1), Constraint::Fill(1)])
        .spacing(1)
        .areas(charts);
    [summary, cpu, mem, processes, footer]
}

pub fn process_area(area: Rect) -> Rect {
    sections(area)[3]
}

pub fn max_horizontal_offset(processes: Rect, app: &App) -> usize {
    if app.visible.is_empty() || processes.is_empty() {
        return 0;
    }
    let widths = process_widths(processes.width, app.command_width);
    let table_width = widths.iter().sum::<usize>() + widths.len() - 1;
    table_width.saturating_sub(usize::from(processes.width))
}

pub fn render(frame: &mut Frame, app: &App, pixel_charts: bool) -> [Rect; 2] {
    let area = frame.area();
    let [summary, cpu, mem, processes, footer] = sections(area);
    render_summary(frame, app, summary, cpu.height > 0);
    let plots = [
        chart(frame, cpu, "CPU", CPU, &app.cpu_history, pixel_charts),
        chart(frame, mem, "Memory", MEM, &app.mem_history, pixel_charts),
    ];

    render_processes(frame, processes, app);
    render_footer(frame, footer, app);
    if let Some(overlay) = &app.overlay {
        render_overlay(frame, area, overlay, false);
    }
    plots
}

pub fn render_detail(frame: &mut Frame, app: &App, detail: &ProcessDetail) -> (usize, usize) {
    let area = frame.area();
    let process = &detail.process;
    let notice = app.notice();
    let status = if detail.available {
        let label = process.status.label();
        let value = match process.status {
            ProcessStatus::Stopped => label.yellow().bold(),
            _ => label.gray(),
        };
        Line::from(vec!["State ".gray(), value])
    } else {
        Line::from("Process unavailable · last sample".yellow())
    };
    let notice_rows = u16::from(notice.is_some() && area.height >= 4);
    let signals = [
        ("p", "SIGSTOP"),
        ("R", "SIGCONT"),
        ("x", "SIGTERM"),
        ("K", "SIGKILL"),
    ];
    // Each action takes nine columns, and the separator takes three.
    let signals_per_row = match area.width {
        45.. => 4,
        21.. => 2,
        _ => 1,
    };
    let signal_rows = signals.len().div_ceil(signals_per_row) as u16;
    let show_signals = area.width >= 9 && area.height >= signal_rows + notice_rows + 3;
    let [panel, status_area, notice_area, signal_area, footer] = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(notice_rows),
        Constraint::Length(if show_signals { signal_rows } else { 0 }),
        Constraint::Length(u16::from(area.height >= 2)),
    ])
    .areas(area);
    let mut title = Line::from(format!("Process details · PID {}", process.id.pid).bold());
    if title.width() > usize::from(panel.width.saturating_sub(2)) {
        title = Line::from(format!("PID {}", process.id.pid).bold());
    }
    if app.paused {
        title.push_span(" · PAUSED".yellow());
    }
    let block = if panel.width >= 8 && panel.height >= 3 {
        Block::bordered()
            .title(title)
            .border_style(Style::new().dark_gray())
            .padding(Padding::horizontal(1))
    } else {
        Block::default()
    };
    let body = block.inner(panel);
    frame.render_widget(block, panel);

    let pid = format!("PID {}   PPID {}", process.id.pid, process.parent_pid);
    let user = format!("User {}", process.user);
    let mem = process
        .mem
        .map_or_else(|| "-".to_owned(), |bytes| format_bytes(bytes, 2));
    let metrics = format!(
        "CPU {:.1}%   Physical MEM {mem}   Threads {}",
        process.cpu, process.threads
    );
    let width = usize::from(body.width);
    let command = process.display_command();
    let mut lines: Vec<_> = wrap_cells(&process.name, width)
        .into_iter()
        .map(|name| Line::from(name.bold().cyan()))
        .collect();
    for field in [&pid, &user, &metrics] {
        lines.extend(wrap_cells(field, width).into_iter().map(Line::raw));
    }
    lines.push(Line::default());
    lines.push(Line::from("Command".bold()));
    let command_lines = wrap_cells(&command, width);
    let page_rows = usize::from(body.height).max(1);
    let max_scroll = if body.is_empty() {
        0
    } else {
        (lines.len() + command_lines.len()).saturating_sub(page_rows)
    };
    let visible = lines
        .into_iter()
        .chain(command_lines.into_iter().map(Line::raw))
        .skip(detail.scroll.min(max_scroll))
        .take(page_rows)
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(visible), body);

    frame.render_widget(Paragraph::new(status), status_area);
    if let Some(message) = notice {
        frame.render_widget(Paragraph::new(message.yellow()), notice_area);
    }
    if show_signals {
        let signal_lines = signals
            .chunks(signals_per_row)
            .map(|keys| shortcut_line(Line::default(), keys, usize::from(signal_area.width)))
            .collect::<Vec<_>>();
        frame.render_widget(Paragraph::new(signal_lines), signal_area);
    }
    let keys = [
        ("Esc", "Back"),
        ("?", "Help"),
        ("↑/↓", "Scroll"),
        ("c", "PID"),
        ("C", "Cmd"),
        ("PgUp/PgDn", "Page"),
    ];
    frame.render_widget(
        Paragraph::new(shortcut_line(
            Line::default(),
            &keys,
            usize::from(footer.width),
        )),
        footer,
    );
    if let Some(overlay) = &app.overlay {
        render_overlay(frame, area, overlay, true);
    }
    (max_scroll, page_rows)
}

// Wrap sanitized, single-line process fields in terminal cells without splitting graphemes.
fn wrap_cells(text: &str, width: usize) -> Vec<&str> {
    if width == 0 {
        return Vec::new();
    }
    if text.is_ascii() {
        return (0..text.len())
            .step_by(width)
            .map(|start| &text[start..(start + width).min(text.len())])
            .collect();
    }

    let span = Span::raw(text);
    let mut lines = Vec::new();
    let (mut start, mut end, mut columns) = (0, 0, 0);
    for grapheme in span.styled_graphemes(Style::new()) {
        let cells = usize::from(grapheme.symbol.cell_width());
        if start < end && columns + cells > width {
            lines.push(&text[start..end]);
            start = end;
            columns = 0;
        }
        end += grapheme.symbol.len();
        columns += cells;
    }
    if start < end {
        lines.push(&text[start..end]);
    }
    lines
}

fn render_summary(frame: &mut Frame, app: &App, area: Rect, show_history_progress: bool) {
    let sample = app.snapshot.as_ref();
    let (separator, load_width) = match area.width {
        100.. => (" │ ", (area.width - 66).clamp(32, 61)),
        80..=99 => (" ", (area.width - 57).clamp(20, 34)),
        _ => (" ", 20),
    };
    let cpu = sample
        .and_then(|s| s.cpu)
        .map_or_else(|| "-".to_owned(), |cpu| format!("{cpu:.1}%"));
    let (memory_percent, memory_amount) = match sample.and_then(|s| s.mem) {
        Some((used, total)) if total > 0 => {
            let percent = 100.0 * used.min(total) as f64 / total as f64;
            let (used, used_unit) = byte_parts(used, 2);
            let (total, total_unit) = byte_parts(total, 2);
            let amount = if used_unit == total_unit {
                format!("{used}/{total}{total_unit}")
            } else {
                format!("{used}{used_unit}/{total}{total_unit}")
            };
            let amount = if area.width < 80 {
                format!(" {amount}")
            } else {
                format!(" ({amount})")
            };
            (format!("{percent:.1}%"), amount)
        }
        _ => ("-".to_owned(), String::new()),
    };
    let swap = sample
        .and_then(|s| s.swap)
        .map_or_else(|| "-".to_owned(), |bytes| format_bytes(bytes, 1));

    let load_width = area.width.min(load_width);
    let label = "LOAD ";
    let periods = "1/5/15";
    let load_separator = " / ";
    let show_periods = load_width >= 29;
    // Reserve the trend width within the fixed LOAD region.
    let readout_width = 31 + load_width.saturating_sub(32).min(12) / 2;
    let trend_width = load_width.saturating_sub(readout_width).min(24);
    let trend_gap = u16::from(trend_width > 0);
    let max_text_width = load_width - trend_width - trend_gap;
    let reserved = label.len()
        + if show_periods {
            periods.len() + " ()".len()
        } else {
            0
        };
    let mut load_line = Line::from(Span::styled(label, Style::new().fg(LOAD).bold()));
    if let Some((values, cores)) = sample.and_then(|s| s.load.map(|load| (load, s.logical_cpus))) {
        let available = usize::from(max_text_width).saturating_sub(reserved);
        let numbers = (0..=2)
            .rev()
            .map(|precision| values.map(|value| format!("{value:.precision$}")))
            .find(|numbers| {
                numbers.iter().map(String::len).sum::<usize>() + 2 * load_separator.len()
                    <= available
            })
            .unwrap_or_else(|| values.map(|value| format!("{value:.0e}")));
        for (index, (number, value)) in numbers.into_iter().zip(values).enumerate() {
            if index > 0 {
                load_line.push_span(Span::raw(load_separator));
            }
            load_line.push_span(Span::styled(
                number,
                Style::new().fg(load_color(value, cores)),
            ));
        }
    } else {
        load_line.push_span(Span::raw("- / - / -"));
    }
    let secondary = Style::new().dim();
    if show_periods {
        load_line.push_span(Span::styled(format!(" ({periods})"), secondary));
    }
    let text_width = load_line.width().min(usize::from(max_text_width)) as u16;
    let load_area = Rect::new(area.x, area.y, text_width, area.height);
    frame.render_widget(Paragraph::new(load_line), load_area);
    if trend_width > 0 {
        let trend_area = Rect::new(
            load_area.right() + trend_gap,
            area.y,
            trend_width,
            area.height,
        );
        let trend = app.load_history.sparkline(usize::from(trend_width));
        frame.render_widget(Paragraph::new(trend).fg(Color::Green), trend_area);
    }
    let metrics_area = Rect::new(
        area.x + load_width,
        area.y,
        area.width - load_width,
        area.height,
    );
    let separator = Span::styled(separator, Style::new().dark_gray());
    let muted = Style::new().fg(Color::Gray);
    let mut line = Line::from(vec![
        separator.clone(),
        Span::styled("CPU ", Style::new().fg(CPU).bold()),
        Span::raw(cpu),
        separator.clone(),
        Span::styled("MEM ", Style::new().fg(MEM).bold()),
        Span::raw(memory_percent),
        Span::styled(memory_amount, secondary),
        separator,
        Span::styled(format!("SWAP {swap}"), muted),
    ]);
    if let Some(sample) = sample {
        let unit = if sample.logical_cpus == 1 {
            "core"
        } else {
            "cores"
        };
        let cores = format!(" {} {unit}", sample.logical_cpus);
        if line.width() + cores.len() <= usize::from(metrics_area.width) {
            line.spans.insert(3, Span::styled(cores, muted));
        }
    }
    let samples = app.cpu_history.len().min(app.mem_history.len());
    let metrics_width = line.width();
    frame.render_widget(Paragraph::new(line), metrics_area);
    if show_history_progress && samples < SECONDS {
        let progress = format!("History {samples}/{SECONDS}s");
        let width = progress.len() as u16;
        if metrics_width + usize::from(width) + 3 <= usize::from(metrics_area.width) {
            let progress_area = Rect::new(area.right() - width, area.y, width, 1);
            frame.render_widget(
                Paragraph::new(progress).style(Style::new().dim()),
                progress_area,
            );
        }
    }
}

fn load_color(load: f64, logical_cpus: usize) -> Color {
    let last = DOT_COLORS.len() - 1;
    let position = (load / logical_cpus.max(1) as f64).clamp(0.0, 1.0) * last as f64;
    let lower = position as usize;
    let upper = (lower + 1).min(last);
    let fraction = position.fract();
    match (DOT_COLORS[lower], DOT_COLORS[upper]) {
        (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) => {
            let blend = |from: u8, to: u8| {
                (f64::from(from) + (f64::from(to) - f64::from(from)) * fraction).round() as u8
            };
            Color::Rgb(blend(r1, r2), blend(g1, g2), blend(b1, b2))
        }
        (color, _) => color,
    }
}

fn chart(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    color: Color,
    history: &History,
    pixel_chart: bool,
) -> Rect {
    if area.is_empty() {
        return area;
    }
    let block = Block::bordered()
        .title(title.fg(color))
        .border_style(Style::new().fg(Color::DarkGray));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.is_empty() {
        return inner;
    }
    let show_axis = inner.height >= 2 && inner.width >= 16;
    let gutter = if show_axis { 5 } else { 0 };
    let plot = Rect::new(
        inner.x + gutter,
        inner.y,
        inner.width - gutter,
        inner.height,
    );
    let buffer = frame.buffer_mut();
    if show_axis {
        let label = Style::new().fg(Color::DarkGray);
        buffer.set_string(inner.x, plot.y, "100%", label);
        buffer.set_string(inner.x + 2, plot.bottom() - 1, "0%", label);
    }

    if pixel_chart {
        return plot;
    }
    if plot.height == BANDED_PLOT_ROWS && plot.width >= 32 {
        render_banded_dots(buffer, plot, history);
    } else {
        render_compact_dots(buffer, plot, history);
    }
    plot
}

fn render_banded_dots(buffer: &mut Buffer, plot: Rect, history: &History) {
    // Paint the lower and upper halves of a band pair in neighboring glyphs.
    const FULL: [u8; 5] = [0, 0xc0, 0xe4, 0xf6, 0xff];
    const LOWER: [u8; 3] = [0, 0xc0, 0xe4];
    const UPPER: [u8; 3] = [0, 0x12, 0x1b];
    let pairs = usize::from(plot.width.div_ceil(2));
    let dots_high = DOT_COLORS.len() * 2;
    for (column, value) in history.dot_columns(pairs).enumerate() {
        let dots = (value.clamp(0.0, 100.0) * dots_high as f64 / 100.0).ceil() as usize;
        let x = plot.left() + column as u16 * 2;
        for row in 0..plot.height {
            let lit = dots.saturating_sub(usize::from(row) * 4).min(4);
            if lit == 0 {
                break;
            }
            let lower = usize::from(row) * 2;
            let upper = lower + usize::from(lit > 2);
            let y = plot.bottom() - 1 - row;
            let dots = |mask: u8| char::from_u32(0x2800 + u32::from(mask)).unwrap_or(' ');
            if x + 1 < plot.right() {
                buffer[(x, y)]
                    .set_char(dots(LOWER[lit.min(2)]))
                    .set_fg(DOT_COLORS[lower]);
                if lit > 2 {
                    buffer[(x + 1, y)]
                        .set_char(dots(UPPER[lit - 2]))
                        .set_fg(DOT_COLORS[upper]);
                }
            } else {
                buffer[(x, y)]
                    .set_char(dots(FULL[lit]))
                    .set_fg(DOT_COLORS[upper]);
            }
        }
    }
}

fn render_compact_dots(buffer: &mut Buffer, plot: Rect, history: &History) {
    // One Braille cell is two columns by four rows. Masks start at the bottom
    // of each column so the dots fill upward from the zero line.
    const LEFT: [u8; 5] = [0, 0x40, 0x44, 0x46, 0x47];
    const RIGHT: [u8; 5] = [0, 0x80, 0xa0, 0xb0, 0xb8];
    let dots_high = usize::from(plot.height) * 4;
    let mut columns = history.dot_columns(usize::from(plot.width) * 2);
    let dots = |value: f64| (value.clamp(0.0, 100.0) * dots_high as f64 / 100.0).round() as usize;
    for x in plot.left()..plot.right() {
        let (Some(left_value), Some(right_value)) = (columns.next(), columns.next()) else {
            break;
        };
        let (left, right) = (dots(left_value), dots(right_value));
        // One foreground color covers both dot columns in a Braille glyph.
        // Use the higher sample's exact band before rounding to the dot grid.
        let sample_band = ((left_value.max(right_value) / 10.0) as usize).min(DOT_COLORS.len() - 1);
        for row in 0..plot.height {
            let base = usize::from(row) * 4;
            let left = left.saturating_sub(base).min(4);
            let right = right.saturating_sub(base).min(4);
            let mask = LEFT[left] | RIGHT[right];
            if mask == 0 {
                break;
            }
            let dot = char::from_u32(0x2800 + u32::from(mask)).unwrap_or(' ');
            buffer[(x, plot.bottom() - row - 1)]
                .set_char(dot)
                .set_fg(DOT_COLORS[sample_band]);
        }
    }
}

fn process_widths(viewport_width: u16, command_width: usize) -> [usize; 8] {
    let compact = viewport_width < 76;
    let mut widths = [
        if compact { 6 } else { 7 },
        if compact { 10 } else { 18 },
        6,
        9,
        8,
        4,
        if compact { 6 } else { 11 },
        0,
    ];
    let command_index = widths.len() - 1;
    let command_start = widths[..command_index].iter().sum::<usize>() + command_index;
    widths[command_index] = command_width
        .max(COMMAND_LABEL.len())
        .min(MAX_PROCESS_ROW_WIDTH - command_start);
    widths
}

pub fn display_width(text: &str) -> usize {
    // Process fields contain no control characters. Count wide graphemes in
    // the same units as the terminal buffer, including for very long commands.
    if text.is_ascii() {
        return text.len();
    }
    Span::raw(text)
        .styled_graphemes(Style::new())
        .map(|grapheme| usize::from(grapheme.symbol.cell_width()))
        .sum()
}

fn render_processes(frame: &mut Frame, area: Rect, app: &App) {
    if area.is_empty() {
        return;
    }
    let empty = if app.snapshot.is_none() {
        Some("Sampling…")
    } else if app
        .snapshot
        .as_ref()
        .is_some_and(|sample| sample.processes.is_none())
    {
        Some("Process list unavailable")
    } else if app.visible.is_empty() {
        Some("No matching processes")
    } else {
        None
    };

    let widths = process_widths(area.width, app.command_width);
    let offset = app.horizontal_offset;
    let order = if app.descending { "↓" } else { "↑" };
    let label = |name: &str, sort: Sort| {
        if sort == app.sort {
            format!("{name}{order}")
        } else {
            name.to_owned()
        }
    };
    let buffer = frame.buffer_mut();
    render_process_row(
        buffer,
        Rect { height: 1, ..area },
        widths,
        offset,
        [
            &label("PID", Sort::Pid),
            &label("NAME", Sort::Name),
            &label("CPU%", Sort::Cpu),
            &label("MEM", Sort::Memory),
            "STATE",
            "THR",
            "USER",
            COMMAND_LABEL,
        ],
        Style::new().fg(Color::White).bg(Color::DarkGray).bold(),
    );

    let highlight = Style::new()
        .fg(Color::Rgb(225, 231, 230))
        .bg(Color::Rgb(62, 85, 86));
    for ((row, &index), y) in app
        .visible
        .iter()
        .enumerate()
        .skip(app.table.offset())
        .zip(area.top() + 1..area.bottom())
    {
        let process = &app.processes()[index];
        let style = if Some(row) == app.table.selected() {
            highlight
        } else {
            Style::new()
        };
        let memory = process.mem.map(|bytes| format_bytes(bytes, 2));
        render_process_row(
            buffer,
            Rect::new(area.x, y, area.width, 1),
            widths,
            offset,
            [
                &process.id.pid.to_string(),
                &process.name,
                &format!("{:.1}", process.cpu),
                memory.as_deref().unwrap_or("-"),
                process.status.label(),
                &process.threads.to_string(),
                &process.user,
                &process.display_command(),
            ],
            style,
        );
    }
    if let Some(message) = empty
        && area.height >= 2
    {
        frame.render_widget(
            Paragraph::new(message).dark_gray(),
            Rect::new(area.x, area.y + 1, area.width, 1),
        );
    }
}

fn render_process_row(
    buffer: &mut Buffer,
    row: Rect,
    widths: [usize; 8],
    offset: usize,
    fields: [&str; 8],
    style: Style,
) {
    buffer.set_style(row, style);
    let viewport_end = offset + usize::from(row.width);
    let mut column = 0;
    for (index, (field, width)) in fields.into_iter().zip(widths).enumerate() {
        if column >= viewport_end {
            break;
        }
        let start = column.max(offset);
        let end = (column + width).min(viewport_end);
        if start < end {
            let x = row.x + (start - offset) as u16;
            let field_area = Rect::new(x, row.y, (end - start) as u16, 1);
            let field = if index == widths.len() - 1 {
                truncate_command(field, width)
            } else {
                Cow::Borrowed(field)
            };
            render_process_field(buffer, field_area, &field, start - column, style);
        }
        column += width + 1;
    }
}

fn truncate_command(text: &str, width: usize) -> Cow<'_, str> {
    const SUFFIX: &str = "...";
    let prefix_width = width - SUFFIX.len();
    if text.len() <= width {
        return Cow::Borrowed(text);
    }
    if text.is_ascii() {
        return Cow::Owned(format!("{}{SUFFIX}", &text[..prefix_width]));
    }

    let span = Span::raw(text);
    let mut used = 0;
    let mut prefix_end = 0;
    for grapheme in span.styled_graphemes(Style::new()) {
        used += usize::from(grapheme.symbol.cell_width());
        if used > width {
            return Cow::Owned(format!("{}{SUFFIX}", &text[..prefix_end]));
        }
        if used <= prefix_width {
            prefix_end += grapheme.symbol.len();
        }
    }
    Cow::Borrowed(text)
}

fn render_process_field(buffer: &mut Buffer, area: Rect, text: &str, offset: usize, style: Style) {
    if offset == 0 || text.is_ascii() {
        if let Some(visible) = text.get(offset..) {
            buffer.set_stringn(area.x, area.y, visible, usize::from(area.width), style);
        }
        return;
    }

    let stop = offset + usize::from(area.width);
    let span = Span::raw(text);
    let mut end = 0;
    for grapheme in span.styled_graphemes(style) {
        let start = end;
        let width = usize::from(grapheme.symbol.cell_width());
        end += width;
        if end > stop {
            break;
        }
        // Omit any glyph that crosses an edge, keeping its remaining cells blank.
        if start >= offset && width > 0 {
            let x = area.x + (start - offset) as u16;
            buffer[(x, area.y)].set_symbol(grapheme.symbol);
        }
    }
}

fn render_footer(frame: &mut Frame, area: Rect, app: &App) {
    let line = footer_line(app, usize::from(area.width));
    frame.render_widget(Paragraph::new(line), area);
}

fn footer_line(app: &App, width: usize) -> Line<'_> {
    let divider = Span::styled(" │ ", Style::new().dark_gray());
    let divider_width = divider.width();
    let key_style = Style::new().fg(Color::LightYellow).bold();
    let pause_action = if app.paused { "Resume" } else { "Pause" };
    let shortcuts = [
        ("?", "Help"),
        ("/", "Search"),
        ("Enter", "Details"),
        ("←/→", "Scroll"),
        ("c", "PID"),
        ("C", "Cmd"),
        ("s", "Sort"),
        ("Space", pause_action),
        ("q", "Quit"),
    ];
    let (status, keys): (_, &[(&str, &str)]) = if app.searching {
        (
            Some(Span::raw(format!("/{}▏", app.query))),
            &[("Enter", "Apply"), ("Esc", "Clear")],
        )
    } else if let Some(notice) = app.notice() {
        (
            Some(Span::styled(notice, Style::new().yellow())),
            &[("?", "Help")],
        )
    } else if !app.query.is_empty() {
        (
            Some(Span::raw(format!(
                "/{} · {} matches",
                app.query,
                app.visible.len()
            ))),
            &[
                ("Enter", "Details"),
                ("←/→", "Scroll"),
                ("c", "PID"),
                ("C", "Cmd"),
                ("Esc", "Clear"),
            ],
        )
    } else {
        (None, &shortcuts)
    };

    let mut line = Line::default();
    if app.paused {
        line.push_span(Span::styled("PAUSED", key_style));
    }
    if let Some(status) = status
        && (line.spans.is_empty() || width > line.width() + divider_width)
    {
        if !line.spans.is_empty() {
            line.push_span(divider.clone());
        }
        line.push_span(status);
    }
    shortcut_line(line, keys, width)
}

fn shortcut_line<'a>(mut line: Line<'a>, keys: &[(&'a str, &'a str)], width: usize) -> Line<'a> {
    let divider = Span::styled(" │ ", Style::new().dark_gray());
    let divider_width = divider.width();
    let key_style = Style::new().fg(Color::LightYellow).bold();
    let action_style = Style::new().fg(Color::Gray);
    let mut used = line.width();
    for &(key, action) in keys {
        let separator_width = if used == 0 { 0 } else { divider_width };
        let group_width = display_width(key) + 1 + action.len();
        if used + separator_width + group_width > width {
            break;
        }
        if used > 0 {
            line.push_span(divider.clone());
        }
        line.push_span(Span::styled(key, key_style));
        line.push_span(Span::raw(" "));
        line.push_span(Span::styled(action, action_style));
        used += separator_width + group_width;
    }
    line
}

fn render_overlay(frame: &mut Frame, area: Rect, overlay: &Overlay, detail_open: bool) {
    let (title, lines) = match overlay {
        Overlay::Help if detail_open => (
            "Process details keys",
            vec![
                Line::from("↑ ↓ / j k       Scroll"),
                Line::from("PgUp / PgDn     Scroll by one page"),
                Line::from("c               Copy PID"),
                Line::from("C               Copy full command"),
                Line::from("p               Pause process (SIGSTOP)"),
                Line::from("R               Resume process (SIGCONT)"),
                Line::from("x               Terminate (SIGTERM)"),
                Line::from("K               Force kill (SIGKILL)"),
                Line::from("Space           Pause / resume sampling"),
                Line::from("? / Esc         Close help"),
                Line::from("Esc             Back to process list"),
                Line::from("q / Ctrl-C      Quit"),
            ],
        ),
        Overlay::Help => (
            "Keys",
            vec![
                Line::from("↑ ↓ / j k       Move"),
                Line::from("← / → / swipe   Scroll columns"),
                Line::from("g / G           First / last"),
                Line::from("PgUp / PgDn     Page"),
                Line::from("s / r           Cycle sort / reverse"),
                Line::from("/               Search by name or PID"),
                Line::from("Enter / Esc     Apply / clear search"),
                Line::from("Enter           Open process details"),
                Line::from("c               Copy PID"),
                Line::from("C               Copy full command"),
                Line::from("x               Terminate (SIGTERM)"),
                Line::from("K               Force kill (SIGKILL)"),
                Line::from("Space           Pause / resume"),
                Line::from("? / Esc         Close help"),
                Line::from("q / Ctrl-C      Quit"),
                Line::from("Missing MEM? Try sudo for broader task access.").dark_gray(),
            ],
        ),
        Overlay::Confirm { id, name, signal } => (
            "Confirm signal",
            vec![
                Line::from(format!("{} → PID {} · {}", signal.name(), id.pid, name)),
                Line::from("y send  ·  n / Esc cancel").yellow(),
            ],
        ),
    };
    let width = area.width.min(54);
    let height = area.height.min(lines.len() as u16 + 4);
    let popup = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, popup);
    let mut paragraph = Paragraph::new(lines);
    if matches!(overlay, Overlay::Help) {
        paragraph = paragraph.wrap(Wrap { trim: true });
    }
    frame.render_widget(
        paragraph.block(
            Block::bordered()
                .title(title.bold())
                .padding(Padding::horizontal(1)),
        ),
        popup,
    );
}

fn format_bytes(bytes: u64, gb_precision: usize) -> String {
    let (value, unit) = byte_parts(bytes, gb_precision);
    format!("{value}{unit}")
}

fn byte_parts(bytes: u64, gb_precision: usize) -> (String, &'static str) {
    for (scale, unit, precision) in [
        (1 << 30, "GB", gb_precision),
        (1 << 20, "MB", 1),
        (1 << 10, "KB", 1),
    ] {
        if bytes >= scale {
            return (format!("{:.precision$}", bytes as f64 / scale as f64), unit);
        }
    }
    (bytes.to_string(), "B")
}

#[cfg(test)]
mod tests;
