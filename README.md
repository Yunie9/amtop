<h1 align="center">amtop = top + ps + kill</h1>

<p align="center"><strong>Activity Monitor for your terminal.</strong></p>
<p align="center">A beautiful, easy-to-use macOS process monitor and manager.</p>
<p align="center">Find it. Inspect it. Control it. All in one command.</p>

<p align="center"><strong>English</strong> · <a href="README_zh.md">简体中文</a>　|　<a href="#install">Install</a> · <a href="#keyboard-shortcuts">Shortcuts</a> · <a href="https://github.com/Yunie9/amtop/releases/latest">Download</a></p>

Dozens of processes are named `node`. Which one can you stop? Run **`amtop`** to see live CPU and memory trends, check the full command behind any process, and act on it without switching windows or retyping a PID.

![amtop in Ghostty with live CPU and memory charts above processes sorted by memory usage](docs/amtop-preview.png)

<sub>Screenshots show v0.2.0 in Ghostty. Charts use pixels in terminals with Kitty graphics support and Braille dots elsewhere.</sub>

## Install

### Homebrew (recommended)

```sh
brew install yunie9/tap/amtop
```

Run `amtop` to start. Upgrade with `brew update && brew upgrade amtop`.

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

## From 47 matches to one process

### 1 · Filter the list

Press `/`, type `node`, and press Enter. The search below returns **47 matches**, including both `node` and `node_repl`. Press `s` to sort by CPU or memory, or search by PID if you already know it.

![Search results for node with 47 matches and PID 99829 selected](docs/amtop-search.png)

### 2 · Press Enter to see the full command

Select **PID 99829** and press **Enter**. The table only has room for the start of the command. At the end, `codegraph.js serve --mcp` identifies the CodeGraph MCP server. Press `c` to copy the PID or `C` to copy the full command.

amtop keeps up to 60 seconds of history per process from launch. Open details to see earlier spikes. The memory chart scales to the recent range.

![Process details showing the parent PID, memory, thread count, state, and CodeGraph command](docs/amtop-details.png)

### 3 · Check the target before you pause it

Press `p` to open the confirmation prompt. Check the name and PID, then press `y` to suspend the process or `n` / Esc to cancel. To resume it later, press `R` in the details view and confirm.

![Confirmation prompt asking whether to send SIGSTOP to node with PID 99829](docs/amtop-signal.png)

Use `x` to request a graceful exit or `K` to force quit an unresponsive process. Every signal requires confirmation. **Space pauses monitoring only** and leaves processes running.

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
