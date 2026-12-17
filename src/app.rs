use std::{
    sync::mpsc::Sender,
    time::{Duration, Instant},
};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::TableState;

use crate::{
    collect::{Identity, Process, Snapshot},
    history::History,
    ui::display_width,
};

pub const COPY_NOTICE_DURATION: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Cpu,
    Memory,
    Pid,
    Name,
}

impl Sort {
    fn next(self) -> Self {
        match self {
            Self::Cpu => Self::Memory,
            Self::Memory => Self::Pid,
            Self::Pid => Self::Name,
            Self::Name => Self::Cpu,
        }
    }

    const fn defaults_to_descending(self) -> bool {
        matches!(self, Self::Cpu | Self::Memory)
    }
}

pub enum Action {
    Sampling { paused: bool, generation: u64 },
    Signal { id: Identity, signal: i32 },
    CopyCommand { pid: i32, command: String },
}

pub enum Overlay {
    Help,
    Confirm {
        id: Identity,
        name: String,
        signal: i32,
    },
}

struct Notice {
    message: String,
    expires_at: Option<Instant>,
}

pub struct App {
    pub snapshot: Option<Snapshot>,
    pub cpu_history: History,
    pub mem_history: History,
    pub load_history: History,
    pub table: TableState,
    pub visible: Vec<usize>,
    pub command_width: usize,
    pub horizontal_offset: usize,
    horizontal_limit: usize,
    page_rows: usize,
    pub sort: Sort,
    pub descending: bool,
    pub paused: bool,
    pub generation: u64,
    pub query: String,
    pub searching: bool,
    pub overlay: Option<Overlay>,
    notice: Option<Notice>,
}

impl Default for App {
    fn default() -> Self {
        Self {
            snapshot: None,
            cpu_history: History::default(),
            mem_history: History::default(),
            load_history: History::default(),
            table: TableState::default(),
            visible: Vec::new(),
            command_width: 0,
            horizontal_offset: 0,
            horizontal_limit: 0,
            page_rows: 1,
            sort: Sort::Cpu,
            descending: true,
            paused: false,
            generation: 0,
            query: String::new(),
            searching: false,
            overlay: None,
            notice: None,
        }
    }
}

impl App {
    pub fn processes(&self) -> &[Process] {
        self.snapshot
            .as_ref()
            .and_then(|sample| sample.processes.as_deref())
            .unwrap_or_default()
    }

    fn selected(&self) -> Option<&Process> {
        let row = self.table.selected()?;
        self.processes().get(*self.visible.get(row)?)
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_ref().map(|notice| notice.message.as_str())
    }

    pub fn show_notice(&mut self, message: String, duration: Option<Duration>) {
        self.notice = Some(Notice {
            message,
            expires_at: duration.map(|duration| Instant::now() + duration),
        });
    }

    pub fn expire_notice(&mut self, now: Instant) -> bool {
        if self
            .notice
            .as_ref()
            .and_then(|notice| notice.expires_at)
            .is_some_and(|expires_at| now >= expires_at)
        {
            self.notice = None;
            return true;
        }
        false
    }

    pub fn update(&mut self, sample: Snapshot) {
        let selected = self.selected().map(|process| process.id);
        if let Some(cpu) = sample.cpu {
            self.cpu_history.push(cpu);
        }
        if let Some((used, total)) = sample.mem {
            self.mem_history
                .push((100.0 * used as f64 / total as f64).min(100.0));
        }
        if let Some(load) = sample.load {
            self.load_history.push(load[0]);
        }
        self.snapshot = Some(sample);
        self.rebuild(selected);
    }

    fn rebuild(&mut self, selected: Option<Identity>) {
        let query = self.query.to_lowercase();
        let processes = self.processes();
        let mut visible: Vec<_> = processes
            .iter()
            .enumerate()
            .filter_map(|(index, process)| {
                (query.is_empty()
                    || process.name.to_lowercase().contains(&query)
                    || process.id.pid.to_string().contains(&query))
                .then_some(index)
            })
            .collect();

        visible.sort_unstable_by(|&a, &b| {
            let (a, b) = (&processes[a], &processes[b]);
            let order = match self.sort {
                Sort::Cpu => a.cpu.total_cmp(&b.cpu),
                Sort::Memory => match (a.mem, b.mem) {
                    (Some(a), Some(b)) => a.cmp(&b),
                    (None, Some(_)) => return std::cmp::Ordering::Greater,
                    (Some(_), None) => return std::cmp::Ordering::Less,
                    (None, None) => std::cmp::Ordering::Equal,
                },
                Sort::Pid => a.id.pid.cmp(&b.id.pid),
                Sort::Name => a.name.cmp(&b.name),
            };
            let order = if self.descending {
                order.reverse()
            } else {
                order
            };
            order.then_with(|| a.id.pid.cmp(&b.id.pid))
        });

        let row = selected
            .and_then(|id| visible.iter().position(|&i| processes[i].id == id))
            .unwrap_or_else(|| self.table.selected().unwrap_or(0));
        self.command_width = visible
            .iter()
            .map(|&i| display_width(&processes[i].display_command()))
            .max()
            .unwrap_or(0);
        self.visible = visible;
        self.select(row);
    }

    fn refresh_filter(&mut self) {
        self.rebuild(self.selected().map(|process| process.id));
    }

    fn select(&mut self, row: usize) {
        self.table
            .select(self.visible.len().checked_sub(1).map(|last| row.min(last)));
    }

    pub fn set_page_rows(&mut self, rows: usize) {
        self.page_rows = rows.max(1);
        if let Some(row) = self.table.selected() {
            let offset = self.table.offset();
            *self.table.offset_mut() = offset.clamp((row + 1).saturating_sub(self.page_rows), row);
        }
    }

    pub fn set_horizontal_limit(&mut self, limit: usize) {
        self.horizontal_limit = limit;
        self.horizontal_offset = self.horizontal_offset.min(limit);
    }

    fn scroll_columns(&mut self, delta: isize) {
        self.horizontal_offset = self
            .horizontal_offset
            .saturating_add_signed(delta)
            .min(self.horizontal_limit);
    }

    fn move_rows(&mut self, delta: isize) {
        self.select(
            self.table
                .selected()
                .unwrap_or(0)
                .saturating_add_signed(delta),
        );
    }

    fn confirm_signal(&mut self, signal: i32) {
        let Some(process) = self.selected() else {
            return;
        };
        if process.id.pid <= 1 || process.id.pid == std::process::id() as i32 {
            self.show_notice("This process is protected".to_owned(), None);
            return;
        }
        self.overlay = Some(Overlay::Confirm {
            id: process.id,
            name: process.name.clone(),
            signal,
        });
    }

    fn copy_command(&mut self, actions: &Sender<Action>) {
        let Some(process) = self.selected() else {
            return;
        };
        let pid = process.id.pid;
        if let Some(command) = &process.command {
            let _ = actions.send(Action::CopyCommand {
                pid,
                command: command.clone(),
            });
        } else {
            self.show_notice(
                format!("Full command unavailable for PID {pid}"),
                Some(COPY_NOTICE_DURATION),
            );
        }
    }

    pub fn key(&mut self, key: KeyEvent, actions: &Sender<Action>) -> bool {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return false;
        }

        if let Some(overlay) = self.overlay.take() {
            self.overlay = match (overlay, key.code) {
                (_, KeyCode::Esc) => None,
                (Overlay::Help, KeyCode::Char('?')) => None,
                (Overlay::Confirm { .. }, KeyCode::Char('n')) => None,
                (Overlay::Confirm { id, signal, .. }, KeyCode::Char('y')) => {
                    self.show_notice(
                        format!("Sending {} to PID {}…", signal_name(signal), id.pid),
                        None,
                    );
                    let _ = actions.send(Action::Signal { id, signal });
                    None
                }
                (_, KeyCode::Char('q')) => return false,
                (overlay, _) => Some(overlay),
            };
            return true;
        }

        if self.searching {
            match key.code {
                KeyCode::Enter => self.searching = false,
                KeyCode::Esc => {
                    self.query.clear();
                    self.searching = false;
                }
                KeyCode::Backspace => {
                    self.query.pop();
                }
                KeyCode::Char(ch)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    self.query.push(ch);
                }
                _ => return true,
            }
            self.refresh_filter();
            return true;
        }

        let page = self.page_rows as isize;
        match key.code {
            KeyCode::Char('q') => return false,
            KeyCode::Esc if !self.query.is_empty() => {
                self.query.clear();
                self.refresh_filter();
            }
            KeyCode::Char('j') | KeyCode::Down => self.move_rows(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_rows(-1),
            KeyCode::Left => self.scroll_columns(-8),
            KeyCode::Right => self.scroll_columns(8),
            KeyCode::Char('g') => self.select(0),
            KeyCode::Char('G') => self.select(usize::MAX),
            KeyCode::PageDown => self.move_rows(page),
            KeyCode::PageUp => self.move_rows(-page),
            KeyCode::Char('s') => {
                self.sort = self.sort.next();
                self.descending = self.sort.defaults_to_descending();
                self.refresh_filter();
            }
            KeyCode::Char('r') => {
                self.descending = !self.descending;
                self.refresh_filter();
            }
            KeyCode::Char('/') => {
                self.notice = None;
                self.searching = true;
            }
            KeyCode::Enter | KeyCode::Char('x') => self.confirm_signal(libc::SIGTERM),
            KeyCode::Char('K') => self.confirm_signal(libc::SIGKILL),
            KeyCode::Char('c' | 'C') if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.copy_command(actions);
            }
            KeyCode::Char('?') => self.overlay = Some(Overlay::Help),
            KeyCode::Char(' ') => {
                self.paused = !self.paused;
                self.generation += 1;
                let _ = actions.send(Action::Sampling {
                    paused: self.paused,
                    generation: self.generation,
                });
            }
            _ => {}
        }
        true
    }
}

pub fn signal_name(signal: i32) -> &'static str {
    if signal == libc::SIGKILL {
        "SIGKILL"
    } else {
        "SIGTERM"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_notice_expires_at_its_deadline() {
        let mut app = App::default();
        app.show_notice("Copied command".to_owned(), Some(COPY_NOTICE_DURATION));
        let deadline = app.notice.as_ref().unwrap().expires_at.unwrap();

        assert!(!app.expire_notice(deadline - Duration::from_millis(1)));
        assert_eq!(app.notice(), Some("Copied command"));
        assert!(app.expire_notice(deadline));
        assert_eq!(app.notice(), None);
    }
}
