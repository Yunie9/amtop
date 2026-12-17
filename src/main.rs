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
        io::{self, Write},
        process::{Command, Stdio},
        sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
        thread,
        time::{Duration, Instant},
    };

    use crossterm::{
        cursor::Show,
        event::{self, Event, KeyEventKind},
        execute,
        terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
    };
    use ratatui::{Terminal, backend::CrosstermBackend, layout::Rect};

    use crate::{
        app::{Action, App, COPY_NOTICE_DURATION, signal_name},
        collect::{Collector, Snapshot, send_signal},
        kitty_graphics::KittyGraphics,
        terminal_probe, ui,
    };

    enum Update {
        Sample {
            generation: u64,
            snapshot: Snapshot,
        },
        Notice {
            message: String,
            duration: Option<Duration>,
        },
    }

    fn restore_terminal() {
        let _ = terminal::disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, Show);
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

        let (actions, worker_actions) = mpsc::channel();
        let (worker_updates, updates) = mpsc::channel();
        thread::Builder::new()
            .name("sampler".into())
            .spawn(move || sample(worker_actions, worker_updates))?;

        let mut app = App::default();
        let mut redraw = true;
        let mut graphs_dirty = true;
        let mut graphs_visible = false;
        loop {
            loop {
                match updates.try_recv() {
                    Ok(Update::Sample {
                        generation,
                        snapshot,
                    }) => {
                        if generation == app.generation && !app.paused {
                            app.update(snapshot);
                            redraw = true;
                            graphs_dirty = true;
                        }
                    }
                    Ok(Update::Notice { message, duration }) => {
                        app.show_notice(message, duration);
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
                app.set_page_rows(ui::page_rows(area));
                app.set_horizontal_limit(ui::max_horizontal_offset(area, &app));
                if graphs_visible
                    && app.overlay.is_some()
                    && let Some(graphics) = &mut graphics.0
                {
                    graphics.clear(terminal.backend_mut())?;
                    graphs_visible = false;
                }
                let mut plots = [Rect::default(); 2];
                terminal.draw(|frame| {
                    plots = ui::render(frame, &app, graphics.0.is_some());
                })?;
                if app.overlay.is_none()
                    && (graphs_dirty || !graphs_visible)
                    && let Some(graphics) = &mut graphics.0
                {
                    graphics.update(
                        terminal.backend_mut(),
                        plots,
                        [&app.cpu_history, &app.mem_history],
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
                        if !app.key(key, &actions) {
                            return Ok(());
                        }
                        redraw = true;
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

    fn copy_to_clipboard(command: &str) -> io::Result<()> {
        let mut child = Command::new("/usr/bin/pbcopy")
            .env("LC_ALL", "en_US.UTF-8")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        // Send the full captured command as text. Dropping the pipe signals EOF.
        let written = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("pbcopy stdin unavailable"))
            .and_then(|mut stdin| stdin.write_all(command.as_bytes()));
        let status = child.wait()?;
        if !status.success() {
            return Err(io::Error::other(format!("pbcopy exited with {status}")));
        }
        written
    }

    fn sample(actions: Receiver<Action>, updates: Sender<Update>) {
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
                    let name = signal_name(signal);
                    let message = match send_signal(id, signal) {
                        Ok(()) => format!("Sent {name} to PID {}", id.pid),
                        Err(error) => format!("{name} · PID {} · {error}", id.pid),
                    };
                    if updates
                        .send(Update::Notice {
                            message,
                            duration: None,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
                Ok(Action::CopyCommand { pid, command }) => {
                    let message = match copy_to_clipboard(&command) {
                        Ok(()) => format!("Copied command for PID {pid}"),
                        Err(error) => format!("Copy failed for PID {pid} · {error}"),
                    };
                    if updates
                        .send(Update::Notice {
                            message,
                            duration: Some(COPY_NOTICE_DURATION),
                        })
                        .is_err()
                    {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    let started = Instant::now();
                    let snapshot = collector.sample();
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
    let usage =
        "Usage: amtop\n  Charts use Kitty graphics when available, with Braille as a fallback.";
    match std::env::args_os().skip(1).collect::<Vec<_>>().as_slice() {
        [] => macos::run(),
        // Existing launch commands can keep this argument.
        [arg] if arg == "--graphics" => macos::run(),
        [arg] if arg == "--help" || arg == "-h" => {
            println!("{usage}");
            Ok(())
        }
        _ => Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, usage)),
    }
}
