<h1 align="center">amtop</h1>

<p align="center">A macOS activity monitor for your terminal.</p>

<p align="center">
  <strong>English</strong> · <a href="README_zh.md">简体中文</a><br>
  <a href="#install">Install</a> · <a href="#keyboard-shortcuts">Shortcuts</a> · <a href="#metrics-and-permissions">Metrics</a>
</p>

![amtop showing CPU and memory charts beside each other above the process table](docs/amtop-preview.png)

<p align="center"><sub>Terminal preview with sample data</sub></p>

## At a glance

- **System overview.** See 1-, 5-, and 15-minute load averages, CPU usage, memory usage, and swap. The charts span about 60 seconds. Wider terminals also show the logical core count and load trend.
- **Process table and details.** Sort and filter processes, see their latest state, and scroll across long commands. Open a process’s details to read the full command, copy its PID or command, or confirm a signal.
- **Native macOS support.** Runs on Apple Silicon and Intel Macs. Charts use pixels in terminals that support the Kitty graphics protocol and Braille in other terminals.

## Install

### Prebuilt binary

```sh
curl -fsSL https://raw.githubusercontent.com/Yunie9/amtop/main/install.sh | sh
```

The [installer](install.sh) uses tools built into macOS to select the binary for your Mac, verify its SHA-256 checksum, and install it in `~/.local/bin`. Run `amtop` if that directory is on your `PATH`, or run `~/.local/bin/amtop` directly. To upgrade, run the same install command again. The archives are also available on [GitHub Releases](https://github.com/Yunie9/amtop/releases/latest).

### Cargo

With stable Rust and the Xcode Command Line Tools installed, build and install from the release tag.

```sh
cargo install --locked --git https://github.com/Yunie9/amtop.git --tag v0.2.0
```

Run `amtop` if Cargo’s bin directory is on your `PATH`, or run `~/.cargo/bin/amtop` with the default Cargo setup.

<details>
<summary>Build from a local checkout</summary>

```sh
git clone https://github.com/Yunie9/amtop.git
cd amtop
cargo build --locked --release
./target/release/amtop
```

Run `./target/release/amtop --help` for command-line usage.

Apple Silicon Macs can also cross-compile the Intel build.

```sh
rustup target add x86_64-apple-darwin
cargo build --locked --release --target x86_64-apple-darwin
```

The Intel binary is at `target/x86_64-apple-darwin/release/amtop`.

</details>

## Keyboard shortcuts

| Key | Action |
| --- | --- |
| ↑ / ↓ or `k` / `j` | Move through processes |
| ← / → or horizontal trackpad swipe | Scroll the process table horizontally |
| `g` / `G` | Jump to the first / last row |
| Page Up / Page Down | Move by one page |
| `s` / `r` | Cycle CPU%, MEM, PID, and NAME sorting / reverse order |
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

Swipe horizontally with two fingers while the pointer is over the process table. The terminal must forward horizontal scroll events. In Ghostty and cmux, hold Shift while dragging to select terminal text while mouse reporting is active.

The process table’s **STATE** column and the detail page’s **State** row show the latest sampled process state, such as **RUNNABLE**, **SLEEPING**, or **STOPPED**. Process details also show the PID, parent PID, user, CPU usage, physical memory, thread count, and full captured command. If the process becomes unavailable, the page keeps the last sample. Scroll longer commands with ↑ / ↓ or Page Up / Page Down. Esc returns to the table with the current filter in place.

Each process row displays up to 1,024 terminal cells. A truncated command ends in `...` in the table. Press `C` to copy the full captured command. The copy notification clears after about three seconds. amtop verifies the PID and start time before sending a signal and protects itself, PID 1, and system-flagged processes.

## Metrics and permissions

- **Process MEM.** Uses `task_info(TASK_VM_INFO).phys_footprint`, matching Activity Monitor’s memory accounting, including compressed memory charged to the process. Displayed units scale by 1024.
- **System memory.** Used memory is approximately app memory (internal minus purgeable), wired memory, and physical pages occupied by the compressor. Total memory comes from `hw.memsize`, and swap usage comes from `vm.swapusage`.
- **CPU%.** Uses differences between consecutive samples. Process CPU is normalized by the number of logical cores, so one saturated thread uses roughly `100 / logical cores` percent. A process starts at `0.0` on its first sample.

Run amtop as your regular user for everyday use. Unavailable memory appears as `-`, and an unavailable command appears as `[process name]`. Running `sudo ./target/release/amtop` can make more process memory values available. macOS may still restrict access to protected processes.

## Development

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

| Source | Role |
| --- | --- |
| [`main.rs`](src/main.rs) | Terminal lifecycle, sampling worker, and event loop |
| [`collect.rs`](src/collect.rs) | Process and system metrics via Mach and macOS APIs |
| [`app.rs`](src/app.rs) · [`history.rs`](src/history.rs) | Application state, input, and sample history |
| [`ui.rs`](src/ui.rs) · [`ui/tests.rs`](src/ui/tests.rs) | Terminal layout, rendering, and regression tests |
| [`terminal_probe.rs`](src/terminal_probe.rs) · [`kitty_graphics.rs`](src/kitty_graphics.rs) | Terminal capability detection and pixel graphics |
