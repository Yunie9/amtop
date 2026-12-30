use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend, style::Modifier};

use super::*;
use crate::collect::{Identity, Process, Snapshot};

#[test]
fn footer_separates_shortcuts_and_keeps_each_group_intact() {
    let app = App::default();
    let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
    terminal
        .draw(|frame| {
            render(frame, &app, false);
        })
        .unwrap();
    let buffer = terminal.backend().buffer();
    let y = buffer.area.bottom() - 1;
    let text: String = (0..80).map(|x| buffer[(x, y)].symbol()).collect();
    assert_eq!(
        text.trim_end(),
        "? Help │ / Search │ Enter Details │ ←/→ Scroll │ s Sort │ r Reverse │ c Copy ID"
    );
    assert_eq!(buffer[(0, y)].fg, Color::LightYellow);
    assert!(buffer[(0, y)].modifier.contains(Modifier::BOLD));
    assert_eq!(buffer[(2, y)].fg, Color::Gray);
    assert_eq!(buffer[(7, y)].fg, Color::DarkGray);
    assert_eq!(footer_line(&app, 16).to_string(), "? Help");
    assert_eq!(footer_line(&app, 17).to_string(), "? Help │ / Search");
}

#[test]
fn detail_scroll_keeps_process_identity_visible_to_the_end_of_a_long_command() {
    let mut app = App::default();
    let command = format!("{}FINAL_TAIL", "界".repeat(18 * 80));
    app.update(Snapshot {
        system: Default::default(),
        cpu: None,
        logical_cpus: 1,
        mem: None,
        swap: None,
        load: None,
        processes: Some(vec![Process {
            metrics: Default::default(),
            id: Identity::test(4321, 1),
            parent_pid: 100,
            name: "worker".to_owned(),
            status: ProcessStatus::Stopped,
            cpu: 2.5,
            mem: Some(42 << 20),
            threads: 3,
            user: "apple".to_owned(),
            command: Some(command),
        }]),
    });
    let (actions, _receiver) = std::sync::mpsc::channel();
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE), &actions);
    let mut terminal = Terminal::new(TestBackend::new(40, 10)).unwrap();
    let draw = |terminal: &mut Terminal<TestBackend>, app: &App| {
        let mut bounds = (0, 0);
        terminal
            .draw(|frame| {
                bounds = render_detail(
                    frame,
                    app,
                    app.detail.as_ref().unwrap(),
                    &app.detail_plots(),
                    false,
                )
                .0;
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        let screen = (0..10)
            .map(|y| (0..40).map(|x| buffer[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        (bounds, screen)
    };
    let ((limit, page_rows), top) = draw(&mut terminal, &app);
    assert!(limit > page_rows);
    assert!(top.contains("PID 4321   Parent 100"));
    assert!(top.contains("Physical memory 42.0MB"));
    assert!(top.contains("State STOPPED"));
    assert!(!top.contains("FINAL_TAIL"));

    let detail = app.detail.as_mut().unwrap();
    detail.process.status = ProcessStatus::Sleeping;
    detail.scroll = usize::MAX;
    app.paused = true;
    let (_, sleeping) = draw(&mut terminal, &app);
    assert!(sleeping.contains("PID 4321 · PAUSED"));
    assert!(sleeping.contains("State SLEEPING"));
    assert!(sleeping.contains("FINAL_TAIL"));

    app.detail.as_mut().unwrap().available = false;
    app.show_notice("Sent SIGTERM to PID 4321".to_owned());
    let (_, bottom) = draw(&mut terminal, &app);
    assert!(bottom.contains("Process details · PID 4321"));
    assert!(bottom.contains("FINAL_TAIL"));
    assert!(bottom.contains("Process unavailable · last sample"));
    assert!(bottom.contains("Sent SIGTERM to PID 4321"));
    assert!(bottom.contains("p Pause │ R Resume"));
    assert!(bottom.contains("x End │ K Force quit"));
    assert!(bottom.contains("Esc Back │ ? Help"));
}

#[test]
fn summary_reserves_load_width_across_sample_counts_and_values() {
    for (width, cpu_column) in [(65, 21), (86, 30), (130, 64)] {
        let mut app = App::default();
        let mut terminal = Terminal::new(TestBackend::new(width, 11)).unwrap();
        for (load, sample_count) in [
            ([4.43, 4.45, 4.97], 1),
            ([12.05, 15.0, 38.7], 59),
            ([4.43, 4.45, 4.97], 1),
        ] {
            for _ in 0..sample_count {
                app.update(Snapshot {
                    system: Default::default(),
                    cpu: Some(17.0),
                    logical_cpus: 10,
                    mem: Some((13 * (1 << 30) + (1 << 29), 16 * (1 << 30))),
                    swap: Some(1 << 30),
                    load: Some(load),
                    processes: Some(vec![]),
                });
            }
            terminal
                .draw(|frame| {
                    render(frame, &app, false);
                })
                .unwrap();
            let buffer = terminal.backend().buffer();
            let summary: String = (0..width).map(|x| buffer[(x, 0)].symbol()).collect();
            let (load_area, metrics) = summary.split_once("CPU").unwrap();
            assert_eq!(load_area.chars().count(), cpu_column, "{summary}");
            assert!(load_area.starts_with("Load "), "{summary}");
            assert_eq!(buffer[(0, 0)].fg, LOAD);
            assert_eq!(load_area.contains(" (1/5/15)"), width >= 80, "{summary}");
            if sample_count == 1 {
                let expected = match width {
                    100.. => "Load 4.43 / 4.45 / 4.97 (1/5/15)",
                    80..=99 => "Load 4.4 / 4.5 / 5.0 (1/5/15)",
                    _ => "Load 4.4 / 4.5 / 5.0",
                };
                assert!(load_area.starts_with(expected), "{summary}");
                if width >= 100 {
                    for (column, value) in [5, 12, 19].into_iter().zip(load) {
                        assert_eq!(buffer[(column, 0)].fg, load_color(value, 10));
                    }
                    assert_eq!(buffer[(10, 0)].fg, Color::Reset);
                }
            }
            let memory = if width < 80 {
                "Memory 84.4%"
            } else {
                "Memory 84.4% (13.50/16.00GB)"
            };
            assert!(metrics.contains(memory), "{summary}");
            if let Some((load_prefix, _)) = load_area.split_once("(1/5/15)") {
                let load_bracket = load_prefix.chars().count() as u16;
                let mem_pattern = "(13.50/16.00GB)";
                let mem_column = summary.split_once(mem_pattern).unwrap().0.chars().count() as u16;
                let mem_style = &buffer[(mem_column, 0)];
                assert!(mem_style.modifier.contains(Modifier::DIM));
                for x in load_bracket..load_bracket + 8 {
                    let period_style = &buffer[(x, 0)];
                    assert!(period_style.modifier.contains(Modifier::DIM));
                    assert!(!period_style.modifier.contains(Modifier::BOLD));
                    assert_eq!(period_style.fg, mem_style.fg);
                }
            }
            assert!(metrics.contains("Swap 1.0GB"), "{summary}");
            assert_eq!(
                metrics.contains("17.0% 10 cores"),
                width >= 100,
                "{summary}"
            );
            for field in ["Swap 1.0GB", "10 cores"] {
                if let Some((prefix, _)) = summary.split_once(field) {
                    let first = prefix.chars().count() as u16;
                    for x in first..first + field.len() as u16 {
                        let cell = &buffer[(x, 0)];
                        assert_eq!(cell.fg, Color::Gray);
                        assert!(!cell.modifier.contains(Modifier::BOLD));
                    }
                }
            }
            assert_eq!(load_area.contains('│'), width >= 100, "{summary}");
            let bars = load_area
                .chars()
                .filter(|ch| ('\u{2581}'..='\u{2588}').contains(ch))
                .count();
            if width == 130 {
                let starting = app.load_history.len() == 1;
                assert_eq!(bars, if starting { 1 } else { 24 }, "{summary}");
                let (_, tail) = load_area.split_once("(1/5/15)").unwrap();
                let (trend, _) = tail.split_once('│').unwrap();
                let trend = trend.trim_end();
                assert_eq!(trend.chars().count(), 25, "{summary}");
                assert!(
                    trend.ends_with(|ch: char| ('\u{2581}'..='\u{2588}').contains(&ch)),
                    "{summary}"
                );
            }
        }
    }
}

#[test]
fn load_color_reaches_red_at_the_logical_core_count() {
    assert_eq!(load_color(0.0, 10), DOT_COLORS[0]);
    assert_eq!(load_color(5.0, 10), Color::Rgb(208, 195, 62));
    assert_eq!(load_color(10.0, 10), DOT_COLORS[9]);
    assert_eq!(load_color(15.0, 10), DOT_COLORS[9]);
    assert_eq!(load_color(4.0, 4), DOT_COLORS[9]);
}

#[test]
fn memory_sizes_use_two_decimals_in_gb_and_one_in_mb() {
    assert_eq!(format_bytes((1 << 30) + (1 << 28), 2), "1.25GB");
    assert_eq!(format_bytes((1 << 30) + (1 << 28), 1), "1.2GB");
    assert_eq!(format_bytes((512 << 20) + (1 << 19), 2), "512.5MB");
}

#[test]
fn pixel_mode_reserves_the_same_plot_without_braille_glyphs() {
    let mut app = App::default();
    for _ in 0..SECONDS {
        app.cpu_history.push(90.0);
        app.mem_history.push(75.0);
    }
    let mut terminal = Terminal::new(TestBackend::new(130, 44)).unwrap();
    let mut plots = [Rect::default(); 2];
    terminal
        .draw(|frame| plots = render(frame, &app, false))
        .unwrap();
    assert_eq!(
        terminal.backend().buffer()[(plots[0].x, plots[0].bottom() - 1)].symbol(),
        "⣤"
    );
    terminal
        .draw(|frame| assert_eq!(plots, render(frame, &app, true)))
        .unwrap();
    let buffer = terminal.backend().buffer();
    let [_, cpu, mem, _, _] = sections(buffer.area);
    for (plot, chart) in plots.into_iter().zip([cpu, mem]) {
        assert_eq!(plot.height, BANDED_PLOT_ROWS);
        assert_eq!(plot.x, chart.left() + 6);
        assert_eq!(plot.right(), chart.right() - 1);
        assert_eq!(plot.bottom(), chart.bottom() - 1);
        assert_eq!(buffer[(chart.right() - 1, plot.bottom() - 1)].symbol(), "│");
        assert_eq!(buffer[(plot.x, plot.bottom() - 1)].symbol(), " ");
        assert_eq!(buffer[(chart.left(), chart.top())].symbol(), "┌");
        assert_eq!(buffer[(chart.right() - 1, chart.top())].symbol(), "┐");
        assert_eq!(buffer[(chart.left(), chart.bottom() - 1)].symbol(), "└");
        assert_eq!(
            buffer[(chart.right() - 1, chart.bottom() - 1)].symbol(),
            "┘"
        );
    }
}

#[test]
fn side_by_side_graphs_leave_room_for_the_process_table() {
    for (width, height, graph_rows) in [(80, 22, 5), (130, 44, 7)] {
        let [summary, cpu, mem, processes, footer] = sections(Rect::new(0, 0, width, height));
        assert_eq!(summary.bottom(), cpu.top());
        assert_eq!(cpu.top(), mem.top());
        assert_eq!(mem.bottom(), processes.top());
        assert_eq!(processes.bottom(), footer.top());
        assert_eq!(cpu.right() + 1, mem.left());
        assert_eq!(cpu.width + 1 + mem.width, width);
        assert!(cpu.width.abs_diff(mem.width) <= 1);
        assert_eq!((cpu.height, mem.height), (graph_rows, graph_rows));
        assert_eq!(processes.height, height - 1 - summary.height - graph_rows);
    }
}

#[test]
fn process_columns_scroll_together_and_stop_at_the_truncated_command() {
    let viewport = Rect::new(0, 0, 54, 2);
    let command = format!("{}尾🙂", "x".repeat(70_000));
    let mut app = App::default();
    app.update(Snapshot {
        system: Default::default(),
        cpu: None,
        logical_cpus: 1,
        mem: None,
        swap: None,
        load: None,
        processes: Some(vec![Process {
            metrics: Default::default(),
            id: Identity::test(4242, 1),
            parent_pid: 1,
            name: "amtop".to_owned(),
            status: ProcessStatus::Sleeping,
            cpu: 10.0,
            mem: Some(27 << 20),
            threads: 5,
            user: "user".to_owned(),
            command: Some(command),
        }]),
    });
    let widths = process_widths(viewport.width, app.command_width);
    assert_eq!(widths.iter().sum::<usize>() + widths.len() - 1, 1024);
    let mut terminal = Terminal::new(TestBackend::new(viewport.width, viewport.height)).unwrap();
    let mut draw = |app: &mut App, offset| {
        app.horizontal_offset = offset;
        terminal
            .draw(|frame| render_processes(frame, viewport, app))
            .unwrap();
        terminal.backend().buffer().clone()
    };

    let left = draw(&mut app, 0);
    let row = |y| {
        (0..viewport.width)
            .map(|x| left[(x, y)].symbol())
            .collect::<String>()
    };
    assert_eq!(
        row(0).split_whitespace().take(6).collect::<Vec<_>>(),
        ["PID", "Name", "CPU%↓", "Memory", "Memory%", "State"]
    );
    assert_eq!(row(1).split_whitespace().nth(5), Some("SLEEPING"));

    let command_index = widths.len() - 1;
    let command_start = widths[..command_index].iter().sum::<usize>() + command_index;
    let middle = draw(&mut app, command_start - 4);
    assert_eq!(middle[(4, 0)].symbol(), "C");
    assert_eq!(middle[(4, 1)].symbol(), "x");

    let last_offset = max_horizontal_offset(viewport, &app);
    assert_eq!(last_offset, 1024 - usize::from(viewport.width));
    let right = draw(&mut app, last_offset);
    let edge = viewport.right();
    assert_eq!(right[(edge - 4, 1)].symbol(), "x");
    assert_eq!(right[(edge - 3, 1)].symbol(), ".");
    assert_eq!(right[(edge - 2, 1)].symbol(), ".");
    assert_eq!(right[(edge - 1, 1)].symbol(), ".");
    assert_eq!(right[(0, 0)].bg, Color::DarkGray);
    assert_ne!(left[(0, 1)].bg, Color::Reset);
    assert_eq!(right[(0, 1)].bg, left[(0, 1)].bg);
    assert_eq!(max_horizontal_offset(Rect::new(0, 0, 1024, 2), &app), 0);
}

#[test]
fn command_truncation_preserves_exact_fits_and_wide_graphemes() {
    for (text, expected) in [
        ("abcdef", "abcdef"),
        ("abcdefg", "abc..."),
        ("a尾🙂z", "a尾🙂z"),
        ("a尾🙂zz", "a尾..."),
        ("ab尾🙂z", "ab..."),
    ] {
        assert_eq!(truncate_command(text, 6), expected);
    }
}

#[test]
fn process_viewport_clips_wide_graphemes_at_both_edges() {
    let area = Rect::new(0, 0, 3, 1);
    let mut buffer = Buffer::empty(area);
    let text = "尾ab🙂";
    render_process_field(&mut buffer, area, text, 1, Style::new());
    assert_eq!(buffer[(0, 0)].symbol(), " ");
    assert_eq!(buffer[(1, 0)].symbol(), "a");
    assert_eq!(buffer[(2, 0)].symbol(), "b");

    let mut buffer = Buffer::empty(area);
    render_process_field(&mut buffer, area, text, 2, Style::new());
    assert_eq!(buffer[(0, 0)].symbol(), "a");
    assert_eq!(buffer[(1, 0)].symbol(), "b");
    assert_eq!(buffer[(2, 0)].symbol(), " ");
}

#[test]
fn side_by_side_graphs_render_ten_vertical_bands_in_five_plot_rows() {
    let mut app = App::default();
    for _ in 0..crate::history::SECONDS {
        app.cpu_history.push(100.0);
        app.mem_history.push(100.0);
    }
    for height in [30, 44] {
        let mut terminal = Terminal::new(TestBackend::new(130, height)).unwrap();
        let mut plots = [Rect::default(); 2];
        terminal
            .draw(|frame| plots = render(frame, &app, false))
            .unwrap();
        let buffer = terminal.backend().buffer();
        for graph in plots {
            for (band, &color) in DOT_COLORS.iter().enumerate() {
                let x = graph.left() + (band % 2) as u16;
                let y = graph.bottom() - 1 - (band / 2) as u16;
                let cell = &buffer[(x, y)];
                assert_eq!(cell.symbol(), if band % 2 == 0 { "⣤" } else { "⠛" });
                assert_eq!(cell.fg, color);
            }
        }
    }
}

#[test]
fn partial_history_stays_on_the_right_of_the_fixed_scale() {
    let mut app = App::default();
    app.update(Snapshot {
        system: Default::default(),
        cpu: None,
        mem: None,
        load: None,
        logical_cpus: 10,
        swap: None,
        processes: Some(vec![]),
    });
    // CPU needs a baseline, so it starts one sample after memory.
    app.cpu_history.push(30.0);
    app.mem_history.push(85.0);
    app.mem_history.push(82.0);
    let mut terminal = Terminal::new(TestBackend::new(130, 44)).unwrap();
    let mut plots = [Rect::default(); 2];
    terminal
        .draw(|frame| plots = render(frame, &app, false))
        .unwrap();
    let buffer = terminal.backend().buffer();
    let [summary, ..] = sections(buffer.area);
    let summary_text: String = (summary.left()..summary.right())
        .map(|x| buffer[(x, summary.bottom() - 1)].symbol())
        .collect();
    assert!(summary_text.contains("History 1 / 60 seconds"));
    for graph in plots {
        let baseline = graph.bottom() - 1;
        let occupied: Vec<_> = (graph.left()..graph.right())
            .filter(|&x| buffer[(x, baseline)].symbol() != " ")
            .collect();
        let filled = if graph.width % 2 == 0 { 2 } else { 1 };
        assert_eq!(
            occupied,
            (graph.right() - filled..graph.right()).collect::<Vec<_>>()
        );
    }
}

#[test]
fn compact_graphs_preserve_all_ten_sample_bands() {
    let mut app = App::default();
    for band in 0..DOT_COLORS.len() {
        for _ in 0..6 {
            let value = (band * 10 + 5) as f64;
            app.cpu_history.push(value);
            app.mem_history.push(value);
        }
    }
    for (width, height) in [(80, 22), (130, 25)] {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let mut plots = [Rect::default(); 2];
        terminal
            .draw(|frame| plots = render(frame, &app, false))
            .unwrap();
        let buffer = terminal.backend().buffer();
        for graph in plots {
            let mut colors: Vec<_> = (graph.left()..graph.right())
                .map(|x| &buffer[(x, graph.bottom() - 1)])
                .filter(|cell| DOT_COLORS.contains(&cell.fg))
                .map(|cell| cell.fg)
                .collect();
            colors.dedup();
            assert_eq!(colors, DOT_COLORS);
        }
    }
}

#[test]
fn review_sizes_and_state_palette() {
    let states = [
        ProcessStatus::Runnable,
        ProcessStatus::Starting,
        ProcessStatus::Sleeping,
        ProcessStatus::Stopped,
        ProcessStatus::Unknown,
    ];
    let colors: std::collections::HashSet<_> = states
        .map(|s| state_style(s, false).fg)
        .into_iter()
        .collect();
    assert_eq!(colors.len(), 5);
    for (w, h, min) in [
        (140, 40, 28),
        (120, 30, 18),
        (80, 24, 13),
        (60, 18, 9),
        (40, 10, 7),
    ] {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| {
            let app = App::default();
            let plots = render(f, &app, false);
            assert!(process_area(f.area()).height > min);
            assert_eq!(plots[0].is_empty(), w < 60);
        })
        .unwrap();
    }
}

#[test]
fn cpu_color_tracks_logical_cores() {
    let mut p = crate::collect::Process {
        id: Identity::test(42, 1),
        parent_pid: 1,
        name: "busy".into(),
        cpu: 0.,
        mem: None,
        threads: 1,
        user: "demo".into(),
        command: None,
        status: ProcessStatus::Runnable,
        metrics: Default::default(),
    };
    for n in [8, 10, 16] {
        p.metrics.cores = n;
        p.metrics.valid = true;
        for (value, expected) in [
            (49., None),
            (50., Some(Color::LightYellow)),
            (89., Some(Color::LightYellow)),
            (90., Some(Color::Rgb(255, 165, 90))),
            (199., Some(Color::Rgb(255, 165, 90))),
            (200., Some(Color::Rgb(255, 113, 111))),
        ] {
            p.cpu = value / n as f64;
            assert_eq!(cpu_style(&p, false).fg, expected);
        }
        p.metrics.valid = false;
        assert_eq!(cpu_style(&p, true).fg, None);
    }
}

#[test]
fn dashboard_moves_metrics_into_borders_and_keeps_them_on_small_screens() {
    let mut app = App::default();
    for _ in 0..60 {
        app.update(Snapshot {
            system: crate::collect::System {
                uptime: Some(90000),
                now: Some(1700000000),
                swap_total: Some(2 << 30),
                ..Default::default()
            },
            cpu: Some(47.8),
            logical_cpus: 10,
            mem: Some((13517 << 20, 16 << 30)),
            swap: Some(1 << 30),
            load: Some([3.48, 3.71, 3.56]),
            processes: Some(vec![]),
        });
    }
    for (w, h) in [
        (140, 40),
        (120, 30),
        (80, 24),
        (60, 18),
        (40, 10),
        (120, 10),
    ] {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| {
            render(f, &app, false);
        })
        .unwrap();
        let b = t.backend().buffer();
        let row = |y: u16| (0..w).map(|x| b[(x, y)].symbol()).collect::<String>();
        let top = row(0);
        let [_, cpu, mem, _, _] = sections(b.area);
        if cpu.is_empty() {
            assert!(
                top.contains("CPU 47.8%") && top.contains("Memory 82.5%"),
                "{top}"
            );
            continue;
        }
        assert!(
            !top.contains("CPU")
                && !top.contains("MEM")
                && top.contains("Swap")
                && top.contains("1d 01h 00m"),
            "{top}"
        );
        assert!(top.contains("◈ amtop") && top.contains("1.00GB"));
        assert_eq!(b[(2, 0)].fg, Color::Rgb(94, 234, 212));
        assert_eq!(b[(4, 0)].fg, Color::Rgb(230, 237, 243));
        assert_eq!(b[(6, 0)].fg, b[(2, 0)].fg);
        assert_eq!(b[(4, 0)].bg, Color::Reset);
        if w >= 80 {
            assert!(top.contains("1.00GB / 2.00GB"));
        }
        for y in 0..3 {
            assert_eq!(b[(13, y)].symbol(), "│");
            assert!(
                row(y).matches('│').count() >= if y == 1 { 1 } else { 3 },
                "{}",
                row(y)
            );
            assert!(!row(y).trim_end().ends_with('│'));
        }
        assert!(
            row(1).contains("3.48 / 3.71 / 3.56  (1, 5, 15 minutes)") && row(2).contains("Threads")
        );
        if w >= 100 {
            assert!(top.contains("System started "));
            assert_eq!(top.matches('│').count(), 3);
            assert!(top.contains("  Uptime "));
            assert!(row(2).contains("Runnable 0  Sleeping 0  Stopped 0  Other 0"));
            assert_eq!(row(2).matches('│').count(), 3);
        }
        assert!(row(1).starts_with(" Load average") && row(2).starts_with(" Processes"));
        let titles = row(cpu.y);
        for part in ["CPU 47.8%", "10 cores", "82.5%"] {
            assert!(titles.contains(part), "{titles}");
        }
        if w >= 80 {
            assert!(titles.contains("13.20/16.00GB"), "{titles}");
        }
        for area in [cpu, mem] {
            assert_eq!(b[(area.right() - 1, area.y)].symbol(), "┐");
        }
        assert!(b[(cpu.x + 8, cpu.y)].modifier.contains(Modifier::BOLD));
        let bars = (0..w).filter(|&x| b[(x, 1)].fg == TREND_COLOR).count();
        assert!(bars == 0 || (12..=28).contains(&bars));
        if w >= 120 {
            assert_eq!(bars, 28);
        }
        if w == 60 {
            assert_eq!(bars, 0);
        }
    }
}

#[test]
fn trend_limits_leave_room_for_the_numbers() {
    assert_eq!(trend_width(11), 0);
    assert_eq!(trend_width(12), 12);
    assert_eq!(trend_width(22), 22);
    assert_eq!(trend_width(200), 28);
}

#[test]
fn signal_notice_returns_to_shortcuts_without_keyboard_input() {
    let mut app = App::default();
    let shortcuts = footer_line(&app, 120).to_string();
    app.show_notice("Sent SIGSTOP to PID 42".to_owned());
    assert!(footer_line(&app, 120).to_string().contains("SIGSTOP"));
    assert!(app.expire_notice(std::time::Instant::now() + std::time::Duration::from_secs(4)));
    assert_eq!(footer_line(&app, 120).to_string(), shortcuts);
}
