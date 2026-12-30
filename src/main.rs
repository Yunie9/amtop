#[cfg(not(target_os = "macos"))]
compile_error!("amtop requires macOS");

#[cfg(target_os = "macos")]
mod app;
#[cfg(target_os = "macos")]
mod collect;
#[cfg(target_os = "macos")]
mod history;
#[cfg(target_os = "macos")]
mod kitty_graphics;
#[cfg(target_os = "macos")]
mod terminal_probe;
#[cfg(target_os = "macos")]
mod ui;

#[cfg(target_os = "macos")]
mod macos {
    use std::{
        env,
        io::{self, Write},
        process::{Command, Stdio},
        sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
        thread,
        time::{Duration, Instant},
    };

    use crossterm::{
        cursor::Show,
        event::{self, Event, KeyEventKind, MouseEventKind},
        execute,
        style::Print,
        terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
    };
    use ratatui::{
        Terminal,
        backend::CrosstermBackend,
        layout::{Position, Rect},
    };

    use crate::{
        app::{Action, App},
        collect::{Collector, Snapshot, send_signal},
        kitty_graphics::KittyGraphics,
        terminal_probe, ui,
    };

    // Request wheel and button reports in SGR format, without pointer motion reports.
    const ENABLE_MOUSE_TRACKING: &str = "\x1b[?1000h\x1b[?1006h";
    const DISABLE_MOUSE_TRACKING: &str = "\x1b[?1006l\x1b[?1000l";

    enum Update {
        Sample {
            generation: u64,
            snapshot: Box<Snapshot>,
        },
        Notice(String),
    }

    fn restore_terminal() {
        let _ = terminal::disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            Print(DISABLE_MOUSE_TRACKING),
            LeaveAlternateScreen,
            Show
        );
    }

    struct TerminalGuard;

    impl Drop for TerminalGuard {
        fn drop(&mut self) {
            restore_terminal();
        }
    }

    struct GraphicsGuard(Option<KittyGraphics>);

    impl Drop for GraphicsGuard {
        fn drop(&mut self) {
            if let Some(graphics) = &mut self.0 {
                let mut stdout = io::stdout().lock();
                let _ = graphics.clear(&mut stdout);
                let _ = stdout.flush();
            }
        }
    }

    pub fn run() -> io::Result<()> {
        terminal::enable_raw_mode()?;
        let _guard = TerminalGuard;
        let previous_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore_terminal();
            previous_hook(info);
        }));
        execute!(io::stdout(), EnterAlternateScreen)?;
        let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
        terminal.hide_cursor()?;
        let mut graphics = GraphicsGuard(
            terminal_probe::graphics_cell_size()?
                .map(|(width, height)| KittyGraphics::new(width, height)),
        );
        execute!(terminal.backend_mut(), Print(ENABLE_MOUSE_TRACKING))?;
        // Ghostty (including cmux) and Kitty report SGR 66 for right and 67 for left,
        // the reverse of crossterm's decoded event names.
        let right_scroll_is_66 = env::var_os("TERM_PROGRAM").is_some_and(|name| name == "ghostty")
            || env::var_os("TERM")
                .is_some_and(|name| name == "xterm-ghostty" || name == "xterm-kitty");

        let (actions, worker_actions) = mpsc::channel();
        // Bound queued process tables if the terminal stops accepting output.
        let (worker_updates, updates) = mpsc::sync_channel(2);
        thread::Builder::new()
            .name("sampler".into())
            .spawn(move || sample(worker_actions, worker_updates))?;

        let mut app = App::default();
        let mut redraw = true;
        let mut graphs_dirty = true;
        let mut graphs_visible = false;
        let mut process_area = Rect::default();
        loop {
            loop {
                match updates.try_recv() {
                    Ok(Update::Sample {
                        generation,
                        snapshot,
                    }) => {
                        if generation == app.generation && !app.paused {
                            app.update(*snapshot);
                            redraw = true;
                            graphs_dirty = true;
                        }
                    }
                    Ok(Update::Notice(message)) => {
                        app.show_notice(message);
                        redraw = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        return Err(io::Error::other("Sampler stopped"));
                    }
                }
            }

            redraw |= app.expire_notice(Instant::now());
            if redraw {
                let size = terminal.size()?;
                let area = Rect::new(0, 0, size.width, size.height);
                process_area = ui::process_area(area);
                app.set_page_rows(usize::from(process_area.height.saturating_sub(1)));
                app.set_horizontal_limit(ui::max_horizontal_offset(process_area, &app));
                let show_graphs = app.overlay.is_none();
                let data = app.detail_plots();
                if graphs_visible
                    && !show_graphs
                    && let Some(graphics) = &mut graphics.0
                {
                    graphics.clear(terminal.backend_mut())?;
                    graphs_visible = false;
                }
                let mut plots = [Rect::default(); 2];
                let mut detail_bounds = (0, 0);
                terminal.draw(|frame| {
                    if let Some(detail) = &app.detail {
                        (detail_bounds, plots) =
                            ui::render_detail(frame, &app, detail, &data, graphics.0.is_some());
                    } else {
                        plots = ui::render(frame, &app, graphics.0.is_some());
                    }
                })?;
                app.set_detail_scroll_bounds(detail_bounds.0, detail_bounds.1);
                if show_graphs
                    && (graphs_dirty || !graphs_visible)
                    && let Some(graphics) = &mut graphics.0
                {
                    graphics.update(
                        terminal.backend_mut(),
                        plots,
                        if app.detail.is_some() {
                            [&data.cpu, &data.memory]
                        } else {
                            [&app.cpu_history, &app.mem_history]
                        },
                        &ui::DOT_COLORS,
                    )?;
                    terminal.backend_mut().flush()?;
                    graphs_visible = true;
                    graphs_dirty = false;
                }
                redraw = false;
            }
            if event::poll(Duration::from_millis(75))? {
                match event::read()? {
                    Event::Key(key) if key.kind != KeyEventKind::Release => {
                        let was_detail = app.detail.is_some();
                        if !app.key(key, &actions) {
                            return Ok(());
                        }
                        graphs_dirty |= was_detail != app.detail.is_some();
                        redraw = true;
                    }
                    Event::Mouse(mouse)
                        if app.detail.is_some()
                            || process_area.contains(Position::new(mouse.column, mouse.row)) =>
                    {
                        let kind = match mouse.kind {
                            MouseEventKind::ScrollLeft if right_scroll_is_66 => {
                                MouseEventKind::ScrollRight
                            }
                            MouseEventKind::ScrollRight if right_scroll_is_66 => {
                                MouseEventKind::ScrollLeft
                            }
                            kind => kind,
                        };
                        redraw = app.scroll(kind);
                    }
                    Event::Resize(_, _) => {
                        if let Some(graphics) = &mut graphics.0
                            && let Some((width, height)) = terminal_probe::tty_cell_size()
                        {
                            graphics.set_cell_size(width, height);
                        }
                        redraw = true;
                        graphs_dirty = true;
                    }
                    _ => {}
                }
            }
        }
    }

    fn copy_to_clipboard(text: &str) -> io::Result<()> {
        let mut child = Command::new("/usr/bin/pbcopy")
            .env("LC_ALL", "en_US.UTF-8")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        // Dropping the pipe tells pbcopy it has received the entire text.
        let written = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("pbcopy stdin unavailable"))
            .and_then(|mut stdin| stdin.write_all(text.as_bytes()));
        let status = child.wait()?;
        if !status.success() {
            return Err(io::Error::other(format!("pbcopy exited with {status}")));
        }
        written
    }

    fn sample(actions: Receiver<Action>, updates: SyncSender<Update>) {
        let mut collector = Collector::new();
        let mut deadline = Instant::now();
        let mut paused = false;
        let mut generation = 0;
        loop {
            let action = if paused {
                actions.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                actions.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            };
            match action {
                Ok(Action::Sampling {
                    paused: next,
                    generation: next_generation,
                }) => {
                    paused = next;
                    generation = next_generation;
                    collector.reset_cpu();
                    deadline = Instant::now();
                }
                Ok(Action::Signal { id, signal }) => {
                    let name = signal.name();
                    let message = match send_signal(id, signal as i32) {
                        Ok(()) => format!("Sent {name} to PID {}", id.pid),
                        Err(error) => format!("{name} · PID {} · {error}", id.pid),
                    };
                    if updates.send(Update::Notice(message)).is_err() {
                        break;
                    }
                }
                Ok(Action::Copy { pid, text, notice }) => {
                    let message = match copy_to_clipboard(&text) {
                        Ok(()) => notice,
                        Err(error) => format!("Copy failed for PID {pid} · {error}"),
                    };
                    if updates.send(Update::Notice(message)).is_err() {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    let started = Instant::now();
                    let snapshot = Box::new(collector.sample());
                    if updates
                        .send(Update::Sample {
                            generation,
                            snapshot,
                        })
                        .is_err()
                    {
                        break;
                    }
                    deadline = started + Duration::from_secs(1);
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn main() -> std::io::Result<()> {
    let usage = "Usage: amtop [--help | --version]\n  Charts use Kitty graphics when available, with Braille as a fallback.";
    match std::env::args_os().skip(1).collect::<Vec<_>>().as_slice() {
        [] => macos::run(),
        // Existing launch commands can keep this argument.
        [arg] if arg == "--graphics" => macos::run(),
        [arg] if arg == "--version" || arg == "-V" => {
            println!("amtop {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [arg] if arg == "--help" || arg == "-h" => {
            println!("{usage}");
            Ok(())
        }
        _ => Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, usage)),
    }
}
