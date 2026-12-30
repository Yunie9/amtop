## What's new in amtop v0.3.0

**See what happened before you opened a process.** Press Enter to review up to a minute of CPU and physical memory history. Recording starts when amtop launches. Each process has its own timeline, even when macOS reuses a PID.

- **Read the dashboard at a glance.** Check uptime, swap usage and capacity, load averages, and process and thread counts. The chart borders show CPU and memory breakdowns when space permits.
- **Spot sustained CPU use.** Colors reflect how many logical cores a process uses. A `!` marks at least 0.9 core for three consecutive samples. CPU% still measures the share of the whole Mac.
- **Sort by what matters.** Press `s` to cycle through sortable columns from left to right, including State, Threads, and CPU time. Press `r` to reverse the primary order.
- **Identify a process before acting.** Check its parent, start time, elapsed time, runnable threads, and user and system CPU time. The confirmation dialog names the action and signal.

### Reliability

Process snapshots no longer accumulate indefinitely when terminal output stalls. Signal results clear after three seconds so the keyboard shortcuts return automatically.

### Install or upgrade

On Apple Silicon or Intel Macs, install with `brew install yunie9/tap/amtop`. If already installed, run `brew update && brew upgrade amtop`. Run `amtop --version` to confirm `amtop 0.3.0`.

For manual installation, choose the `aarch64` archive for Apple Silicon or `x86_64` for Intel. Verify the archive against `SHA256SUMS` before extracting it.
