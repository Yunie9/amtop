<h1 align="center">amtop = top + ps + kill</h1>

<p align="center"><strong>Activity Monitor for your Mac, right in the terminal.</strong></p>

<p align="center"><strong>English</strong> · <a href="README_zh.md">简体中文</a>　|　<a href="#keyboard-shortcuts">Shortcuts</a> · <a href="https://github.com/Yunie9/amtop/releases/latest">Download</a></p>

**38 matches for `node`. Which one is your dev server?** Check the parent process, full command and last minute of CPU and memory activity. Pause or stop the right process without copying a PID between commands.

**Homebrew · macOS · Apple Silicon & Intel** · [MIT](LICENSE)

```sh
brew install yunie9/tap/amtop
amtop
```

![amtop in Ghostty with live CPU and memory charts above processes sorted by CPU usage](docs/amtop-preview.png)

<sub>Screenshots show v0.3.0 in Ghostty. Charts use pixels in terminals with Kitty graphics support and Braille dots elsewhere.</sub>

## Install and upgrade

Already installed with Homebrew? Run `brew update && brew upgrade amtop`.

<details>
<summary>Install or upgrade with the shell script</summary>

```sh
curl -fsSL https://raw.githubusercontent.com/Yunie9/amtop/main/install.sh | sh
```

Run `amtop` to start. If your shell can’t find it, run `~/.local/bin/amtop` directly.

</details>

<details>
<summary>Install from source with Cargo</summary>

With stable Rust and the Xcode Command Line Tools installed, run

```sh
cargo install --locked --git https://github.com/Yunie9/amtop.git --tag v0.3.0
```

</details>

Run `amtop --version` to check which build your shell starts.

## From a busy Mac to the right process

### 1 · Narrow the list

Press `/`, type `node`, then press Enter. Here, **38 processes match**. The charts still show the whole Mac. Press `s` to sort the matches by memory or CPU time, or search for a PID directly.

![38 matches for node with PID 31560 selected](docs/amtop-search.png)

### 2 · Check what started the process

Select a row and press **Enter**. This example shows another match, `node_repl` (PID 32831). Its parent is `codex`. The full command shows which executable it launched.

The charts show up to **60 seconds of CPU and memory history**, including samples collected before you opened details. Press `c` to copy the PID or `C` to copy the full command.

![Details for node_repl with CPU and physical memory history, parent process and full command](docs/amtop-details.png)

### 3 · Confirm before acting

Press `x` to request a normal exit. If the process is unresponsive, `K` opens the force quit prompt shown below. Check the name, PID and signal. Press `y` to confirm or `n` / Esc to cancel. Force quitting can lose unsaved work.

![Force quit confirmation for node_repl, PID 32831, with SIGKILL](docs/amtop-signal.png)

In details, `p` pauses the process and `R` resumes it. **Space pauses monitoring only.**

> Before sharing screenshots or copied commands, check for usernames, private paths and credentials in arguments.

## Keyboard shortcuts

Press `?` for help. On narrow screens, use ← / → or swipe horizontally with two fingers in terminals that forward scroll events. In Ghostty and cmux, hold Shift while dragging to select text.

<details>
<summary>All keyboard shortcuts</summary>

| Key | Action |
| --- | --- |
| ↑ / ↓ or `k` / `j` | Move through processes |
| ← / → or horizontal trackpad swipe | Scroll the process table horizontally |
| `g` / `G` | Jump to the first / last row |
| Page Up / Page Down | Move by one page |
| `s` / `r` | Cycle PID, Name, CPU%, Memory, State, Threads, and CPU time sorting / reverse primary order. Ties use name, then PID |
| `/` | Filter by process name or PID |
| Enter | Apply the filter while editing, or open the selected process’s details |
| `c` | Copy the selected process’s PID to the clipboard |
| `C` | Copy the selected process’s full command to the clipboard |
| `p` / `R` | Suspend with SIGSTOP / resume with SIGCONT from process details |
| `x` / `K` | Request SIGTERM / SIGKILL from the table or process details |
| `y` / `n` | Confirm / cancel a pending signal |
| Space | Pause / resume sampling |
| `?` / Esc | Toggle help / close a dialog, return to the table, or clear the filter |
| `q` / Ctrl-C | Quit |

</details>

## Reading the numbers

- **Load average** shows the 1-, 5-, and 15-minute averages. The muted blue chart shows how the first value changed over the last minute, scaled to the recent peak.
- **CPU%** measures a share of the whole Mac. One busy thread uses about 10% on a Mac with ten logical cores. Yellow, orange, and red start at 0.5, 0.9, and 2 cores respectively. A `!` flags three consecutive samples at or above 0.9 core.
- **CPU time** adds up processor time across threads. It can exceed elapsed time when threads run in parallel.
- **Memory** follows macOS Activity Monitor’s memory footprint accounting, including compressed memory charged to the process. **Memory%** shows the same footprint as a share of physical RAM. Both columns share a sort order. amtop uses 1,024 bytes per KB and 1,024 KB per MB. When comparing the same PID in Activity Monitor, allow for different units and refresh times.
- **Processes** counts successfully sampled processes before filtering. Runnable means a thread is ready to run, Sleeping means waiting, and Stopped means suspended.

A regular account works for everyday use. Missing memory appears as `-` and unavailable commands as `[process name]`. Running with sudo may reveal more data, though macOS still protects some processes.

## Feedback

[Report a bug or suggest an improvement](https://github.com/Yunie9/amtop/issues/new). For display issues, include your terminal, window size, macOS version and `amtop --version`. Remove private details before sharing.
