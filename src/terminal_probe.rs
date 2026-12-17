use std::{
    io::{self, Write},
    os::fd::AsRawFd,
    time::{Duration, Instant},
};

use crossterm::terminal;

// Run before crossterm starts reading input, with the terminal already in raw mode.
pub fn graphics_cell_size() -> io::Result<Option<(u16, u16)>> {
    let id = std::process::id();
    let stdout = io::stdout();
    {
        let mut output = stdout.lock();
        // Query the cell size and check that the terminal can receive a direct
        // RGB image. The Kitty query neither places nor stores the test pixel.
        write!(
            output,
            "\x1b[16t\x1b_Gi={id},s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\"
        )?;
        output.flush()?;
    }
    let acknowledgement = format!("\x1b_Gi={id};OK\x1b\\");
    let fallback_size = tty_cell_size();

    let deadline = Instant::now() + Duration::from_millis(180);
    let fd = io::stdin().as_raw_fd();
    let mut poll_fd = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let mut reply = Vec::new();
    while Instant::now() < deadline && reply.len() < 256 {
        let timeout = deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as i32;
        // poll_fd refers to one valid descriptor, and read writes at most one byte.
        if unsafe { libc::poll(&mut poll_fd, 1, timeout.max(1)) } <= 0
            || poll_fd.revents & libc::POLLIN == 0
        {
            break;
        }
        let mut byte = 0u8;
        if unsafe { libc::read(fd, (&mut byte as *mut u8).cast(), 1) } != 1 {
            break;
        }
        reply.push(byte);
        if let Ok(reply) = std::str::from_utf8(&reply)
            && reply.contains(&acknowledgement)
            && let Some(size) = cell_size(reply).or(fallback_size)
        {
            return Ok(Some(size));
        }
    }
    Ok(None)
}

pub fn tty_cell_size() -> Option<(u16, u16)> {
    let size = terminal::window_size().ok()?;
    let width = size.width.checked_div(size.columns)?;
    let height = size.height.checked_div(size.rows)?;
    (width > 0 && height > 0).then_some((width, height))
}

fn cell_size(reply: &str) -> Option<(u16, u16)> {
    let (_, size) = reply.split_once("\x1b[6;")?;
    let (size, _) = size.split_once('t')?;
    let (height, width) = size.split_once(';')?;
    let (width, height) = (width.parse().ok()?, height.parse().ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

#[cfg(test)]
mod tests {
    use super::cell_size;

    #[test]
    fn reads_cell_dimensions_in_terminal_order() {
        assert_eq!(
            cell_size("\x1b[6;32;17t\x1b_Gi=42;OK\x1b\\"),
            Some((17, 32))
        );
        assert_eq!(cell_size("\x1b[6;0;17t"), None);
        assert_eq!(cell_size("\x1b[6;32;17"), None);
    }
}
