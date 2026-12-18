use std::{
    sync::mpsc::Sender,
    time::{Duration, Instant},
};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEventKind};
use ratatui::widgets::TableState;

use crate::{
    collect::{Identity, Process, Snapshot},
    history::History,
    ui::display_width,
};

pub const COPY_NOTICE_DURATION: Duration = Duration::from_secs(3);
const COLUMN_SCROLL_STEP: isize = 8;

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

#[derive(Clone, Copy)]
#[repr(i32)]
pub enum Signal {
    Stop = libc::SIGSTOP,
    Continue = libc::SIGCONT,
    Terminate = libc::SIGTERM,
    Kill = libc::SIGKILL,
}

impl Signal {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Stop => "SIGSTOP",
            Self::Continue => "SIGCONT",
            Self::Terminate => "SIGTERM",
            Self::Kill => "SIGKILL",
        }
    }
}

pub enum Action {
    Sampling {
        paused: bool,
        generation: u64,
    },
    Signal {
        id: Identity,
        signal: Signal,
    },
    Copy {
        pid: i32,
        text: String,
        notice: String,
    },
}

pub enum Overlay {
    Help,
    Confirm {
        id: Identity,
        name: String,
        signal: Signal,
    },
}

pub struct ProcessDetail {
    pub process: Process,
    pub available: bool,
    pub scroll: usize,
    max_scroll: usize,
    page_rows: usize,
}

impl ProcessDetail {
    fn scroll_by(&mut self, rows: isize) -> bool {
        let position = self.scroll.saturating_add_signed(rows).min(self.max_scroll);
        std::mem::replace(&mut self.scroll, position) != position
    }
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
    pub detail: Option<ProcessDetail>,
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
            detail: None,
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

    fn action_target(&self) -> Option<&Process> {
        match &self.detail {
            Some(detail) => Some(&detail.process),
            None => self.selected(),
        }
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
        if let Some(detail) = &mut self.detail {
            // Match the start time as well as the PID so reuse cannot change the target.
            let process = sample
                .processes
                .as_ref()
                .and_then(|processes| processes.iter().find(|p| p.id == detail.process.id));
            detail.available = process.is_some();
            if let Some(process) = process {
                detail.process.clone_from(process);
            }
        }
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

    pub fn scroll(&mut self, kind: MouseEventKind) -> bool {
        if self.searching || self.overlay.is_some() {
            return false;
        }
        if let Some(detail) = &mut self.detail {
            return match kind {
                MouseEventKind::ScrollUp => detail.scroll_by(-1),
                MouseEventKind::ScrollDown => detail.scroll_by(1),
                _ => false,
            };
        }
        let before = (self.horizontal_offset, self.table.selected());
        // A swipe moves the table content in the direction of the gesture.
        match kind {
            MouseEventKind::ScrollLeft => self.scroll_columns(COLUMN_SCROLL_STEP),
            MouseEventKind::ScrollRight => self.scroll_columns(-COLUMN_SCROLL_STEP),
            MouseEventKind::ScrollUp => self.move_rows(-1),
            MouseEventKind::ScrollDown => self.move_rows(1),
            _ => return false,
        }
        before != (self.horizontal_offset, self.table.selected())
    }

    fn open_detail(&mut self) {
        if let Some(process) = self.selected().cloned() {
            self.detail = Some(ProcessDetail {
                process,
                available: true,
                scroll: 0,
                max_scroll: 0,
                page_rows: 1,
            });
            self.notice = None;
        }
    }

    pub fn set_detail_scroll_bounds(&mut self, max_scroll: usize, page_rows: usize) {
        if let Some(detail) = &mut self.detail {
            detail.max_scroll = max_scroll;
            detail.scroll = detail.scroll.min(max_scroll);
            detail.page_rows = page_rows.max(1);
        }
    }

    fn confirm_signal(&mut self, signal: Signal) {
        if self.detail.as_ref().is_some_and(|detail| !detail.available) {
            self.show_notice("This process is no longer available".to_owned(), None);
            return;
        }
        let Some(process) = self.action_target() else {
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

    fn copy_process(&mut self, copy_pid: bool, actions: &Sender<Action>) {
        let Some(process) = self.action_target() else {
            return;
        };
        let pid = process.id.pid;
        let (text, notice) = if copy_pid {
            (pid.to_string(), format!("Copied PID {pid}"))
        } else if let Some(command) = &process.command {
            (command.clone(), format!("Copied command for PID {pid}"))
        } else {
            self.show_notice(
                format!("Full command unavailable for PID {pid}"),
                Some(COPY_NOTICE_DURATION),
            );
            return;
        };
        let _ = actions.send(Action::Copy { pid, text, notice });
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
                        format!("Sending {} to PID {}…", signal.name(), id.pid),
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

        match key.code {
            KeyCode::Char('q') => return false,
            KeyCode::Char('p') if self.detail.is_some() => self.confirm_signal(Signal::Stop),
            KeyCode::Char('R') if self.detail.is_some() => self.confirm_signal(Signal::Continue),
            KeyCode::Char('x') => self.confirm_signal(Signal::Terminate),
            KeyCode::Char('K') => self.confirm_signal(Signal::Kill),
            KeyCode::Char(ch @ ('c' | 'C')) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.copy_process(ch == 'c', actions);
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
            code => {
                if let Some(detail) = &mut self.detail {
                    let page = detail.page_rows as isize;
                    match code {
                        KeyCode::Esc => {
                            self.detail = None;
                            self.notice = None;
                        }
                        KeyCode::Char('j') | KeyCode::Down => {
                            detail.scroll_by(1);
                        }
                        KeyCode::Char('k') | KeyCode::Up => {
                            detail.scroll_by(-1);
                        }
                        KeyCode::PageDown => {
                            detail.scroll_by(page);
                        }
                        KeyCode::PageUp => {
                            detail.scroll_by(-page);
                        }
                        _ => {}
                    }
                } else {
                    self.table_key(code);
                }
            }
        }
        true
    }

    fn table_key(&mut self, code: KeyCode) {
        let page = self.page_rows as isize;
        match code {
            KeyCode::Enter => self.open_detail(),
            KeyCode::Esc if !self.query.is_empty() => {
                self.query.clear();
                self.refresh_filter();
            }
            KeyCode::Char('j') | KeyCode::Down => self.move_rows(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_rows(-1),
            KeyCode::Left => self.scroll_columns(-COLUMN_SCROLL_STEP),
            KeyCode::Right => self.scroll_columns(COLUMN_SCROLL_STEP),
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
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collect::ProcessStatus;
    use std::sync::mpsc;

    #[test]
    fn copy_keys_send_pid_or_full_command() {
        let mut app = App::default();
        let (actions, pending) = mpsc::channel();
        let command = format!("/bin/echo {}", "长".repeat(600));
        app.update(Snapshot {
            cpu: None,
            logical_cpus: 1,
            mem: None,
            swap: None,
            load: None,
            processes: Some(vec![Process {
                id: Identity::test(4242, 1),
                parent_pid: 1,
                name: "worker".to_owned(),
                cpu: 3.5,
                mem: Some((1 << 30) + (1 << 28)),
                threads: 7,
                user: "apple".to_owned(),
                command: Some(command.clone()),
                status: ProcessStatus::Sleeping,
            }]),
        });
        app.set_horizontal_limit(200);
        app.scroll_columns(200);

        app.key(
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE),
            &actions,
        );
        assert!(matches!(
            pending.try_recv(),
            Ok(Action::Copy { pid: 4242, text, notice })
                if text == "4242" && notice == "Copied PID 4242"
        ));

        app.key(
            KeyEvent::new(KeyCode::Char('C'), KeyModifiers::SHIFT),
            &actions,
        );
        assert!(matches!(
            pending.try_recv(),
            Ok(Action::Copy { pid: 4242, text, notice })
                if text == command && notice == "Copied command for PID 4242"
        ));
    }

    #[test]
    fn detail_signals_stay_with_the_original_process_identity() {
        let mut app = App::default();
        let (actions, pending) = mpsc::channel();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let id = Identity::test(i32::MAX, 1);
        let process = Process {
            id,
            parent_pid: 1,
            name: "original".to_owned(),
            cpu: 1.0,
            mem: None,
            threads: 1,
            user: "test".to_owned(),
            command: None,
            status: ProcessStatus::Runnable,
        };
        let sample = |processes| Snapshot {
            cpu: None,
            logical_cpus: 1,
            mem: None,
            swap: None,
            load: None,
            processes: Some(processes),
        };
        app.update(sample(vec![process.clone()]));

        app.key(key(KeyCode::Enter), &actions);
        assert_eq!(app.detail.as_ref().unwrap().process.id, id);
        assert!(app.overlay.is_none());
        app.key(key(KeyCode::Char('x')), &actions);
        assert!(matches!(app.overlay, Some(Overlay::Confirm { .. })));
        assert!(pending.try_recv().is_err());
        app.key(key(KeyCode::Char('y')), &actions);
        assert!(matches!(
            pending.try_recv(),
            Ok(Action::Signal { id: target, signal: Signal::Terminate }) if target == id
        ));

        let replacement = Process {
            id: Identity::test(id.pid, 2),
            name: "replacement".to_owned(),
            ..process
        };
        app.update(sample(vec![replacement]));
        let detail = app.detail.as_ref().unwrap();
        assert_eq!(detail.process.id, id);
        assert!(!detail.available);
        app.key(key(KeyCode::Char('K')), &actions);
        assert!(app.overlay.is_none());
        assert!(pending.try_recv().is_err());
    }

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
