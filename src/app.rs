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

const NOTICE_DURATION: Duration = Duration::from_secs(3);
const COLUMN_SCROLL_STEP: isize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Cpu,
    Memory,
    Time,
    Threads,
    State,
    Pid,
    Name,
}

impl Sort {
    fn next(self) -> Self {
        match self {
            Self::Cpu => Self::Memory,
            Self::Memory => Self::State,
            Self::State => Self::Threads,
            Self::Threads => Self::Time,
            Self::Time => Self::Pid,
            Self::Pid => Self::Name,
            Self::Name => Self::Cpu,
        }
    }

    const fn defaults_to_descending(self) -> bool {
        matches!(self, Self::Cpu | Self::Memory | Self::Time | Self::Threads)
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
    pub const fn action(self) -> &'static str {
        match self {
            Self::Stop => "Pause",
            Self::Continue => "Resume",
            Self::Terminate => "End",
            Self::Kill => "Force quit",
        }
    }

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
    expires_at: Instant,
}

pub struct App {
    traces: std::collections::HashMap<Identity, crate::history::Trace>,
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
            traces: Default::default(),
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

    pub fn show_notice(&mut self, message: String) {
        self.notice = Some(Notice {
            message,
            expires_at: Instant::now() + NOTICE_DURATION,
        });
    }

    pub fn expire_notice(&mut self, now: Instant) -> bool {
        if self
            .notice
            .as_ref()
            .is_some_and(|notice| now >= notice.expires_at)
        {
            self.notice = None;
            return true;
        }
        false
    }

    pub fn detail_plots(&self) -> crate::history::Plots {
        self.detail
            .as_ref()
            .and_then(|d| self.traces.get(&d.process.id))
            .map(|t| t.plots())
            .unwrap_or_default()
    }
    pub fn update(&mut self, mut sample: Snapshot) {
        if let Some(processes) = &mut sample.processes {
            let now = sample.system.at.unwrap_or_else(Instant::now);
            let pinned = self.detail.as_ref().map(|d| d.process.id);
            let mut live = std::collections::HashSet::with_capacity(processes.len());
            for p in processes {
                live.insert(p.id);
                p.metrics.hot = self.traces.entry(p.id).or_default().record(
                    now,
                    p.metrics.valid.then_some(p.cpu),
                    p.mem,
                    p.metrics.cores,
                );
            }
            self.traces
                .retain(|id, _| Some(*id) == pinned || live.contains(id));
        }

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
        let steps = self
            .snapshot
            .as_ref()
            .and_then(|s| s.system.at)
            .zip(sample.system.at)
            .map_or(1, |(before, now)| {
                now.duration_since(before).as_secs_f64().round() as usize
            });
        self.cpu_history.record(steps, sample.cpu);
        self.mem_history.record(
            steps,
            sample
                .mem
                .filter(|&(_, total)| total > 0)
                .map(|(used, total)| (100. * used as f64 / total as f64).min(100.)),
        );
        self.load_history.record(steps, sample.load.map(|v| v[0]));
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
                Sort::Time => match (a.metrics.time(), b.metrics.time()) {
                    (Some(x), Some(y)) => x.total_cmp(&y),
                    (None, Some(_)) => return std::cmp::Ordering::Greater,
                    (Some(_), None) => return std::cmp::Ordering::Less,
                    _ => std::cmp::Ordering::Equal,
                },
                Sort::Threads => a.threads.cmp(&b.threads),
                Sort::State => a.status.label().cmp(b.status.label()),
                Sort::Pid => a.id.pid.cmp(&b.id.pid),
                Sort::Name => a.name.cmp(&b.name),
            };
            let order = if self.descending {
                order.reverse()
            } else {
                order
            };
            order
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.id.pid.cmp(&b.id.pid))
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
            *self.table.offset_mut() = offset.clamp(
                (row + 1).saturating_sub(self.page_rows),
                row.min(self.visible.len().saturating_sub(self.page_rows)),
            );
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
            self.show_notice("This process is no longer available".to_owned());
            return;
        }
        let Some(process) = self.action_target() else {
            return;
        };
        if process.id.pid <= 1 || process.id.pid == std::process::id() as i32 {
            self.show_notice("This process is protected".to_owned());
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
            self.show_notice(format!("Full command unavailable for PID {pid}"));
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
                    self.show_notice(format!("Sending {} to PID {}…", signal.name(), id.pid));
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
    fn sort_cycles_left_to_right_from_cpu() {
        let mut app = App::default();
        for next in [
            Sort::Memory,
            Sort::State,
            Sort::Threads,
            Sort::Time,
            Sort::Pid,
            Sort::Name,
            Sort::Cpu,
        ] {
            app.table_key(KeyCode::Char('s'));
            assert!(app.sort == next);
        }
    }

    #[test]
    fn thread_and_state_ties_keep_name_then_pid_order() {
        let mut app = App::default();
        let process = |pid, name: &str, threads, status| Process {
            metrics: Default::default(),
            id: Identity::test(pid, 1),
            parent_pid: 1,
            name: name.into(),
            cpu: 0.,
            mem: None,
            threads,
            user: String::new(),
            command: None,
            status,
        };
        app.update(Snapshot {
            system: Default::default(),
            cpu: None,
            logical_cpus: 1,
            mem: None,
            swap: None,
            load: None,
            processes: Some(vec![
                process(2, "zeta", 8, ProcessStatus::Runnable),
                process(5, "alpha", 8, ProcessStatus::Runnable),
                process(4, "alpha", 8, ProcessStatus::Runnable),
                process(3, "beta", 1, ProcessStatus::Sleeping),
            ]),
        });
        let ids = |app: &App| {
            app.visible
                .iter()
                .map(|&i| app.processes()[i].id.pid)
                .collect::<Vec<_>>()
        };
        for _ in 0..2 {
            app.table_key(KeyCode::Char('s'));
        }
        for sort in [Sort::State, Sort::Threads] {
            assert!(app.sort == sort);
            assert_eq!(ids(&app), [4, 5, 2, 3]);
            app.table_key(KeyCode::Char('r'));
            assert_eq!(ids(&app), [3, 4, 5, 2]);
            app.table_key(KeyCode::Char('s'));
        }
    }

    #[test]
    fn copy_keys_send_pid_or_full_command() {
        let mut app = App::default();
        let (actions, pending) = mpsc::channel();
        let command = format!("/bin/echo {}", "长".repeat(600));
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
            metrics: Default::default(),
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
            system: Default::default(),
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
    fn footer_notice_expires_at_its_deadline() {
        let mut app = App::default();
        app.show_notice("Copied command".to_owned());
        let deadline = app.notice.as_ref().unwrap().expires_at;

        assert!(!app.expire_notice(deadline - Duration::from_millis(1)));
        assert_eq!(app.notice(), Some("Copied command"));
        assert!(app.expire_notice(deadline));
        assert_eq!(app.notice(), None);
    }
}
