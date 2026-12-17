# amtop

amtop 是 macOS 的全屏终端进程监视器，适用于 Apple Silicon 和 Intel Mac。用 Rust 和 ratatui 编写，在终端里查看 CPU、内存、系统负载和进程。

- 顶部显示 1、5、15 分钟负载、总 CPU 占用率、内存已用量和使用率，以及 Swap 已用量。空间充足时还会显示逻辑核心数和负载趋势。
- CPU 和内存点图并排显示，记录最近约 60 秒。色带从绿到红，每 10% 一档。负载趋势采用相同的时间窗口。
- 进程表支持上下和横向滚动、排序、搜索、复制完整命令，以及确认后发送终止信号。

## 从源码运行

在 macOS 上使用稳定版 Rust 和 Xcode 命令行工具。如果缺少命令行工具，先运行 `xcode-select --install`。在项目目录构建并运行。

```sh
cargo build --locked --release
./target/release/amtop
```

amtop 启动时会探测终端的 Kitty 图形协议支持情况。可用时以像素绘制点图，否则使用 Braille 点图。运行 `./target/release/amtop --help` 可查看命令行用法。

在 Apple Silicon 上也可以交叉构建 Intel 版本。产物位于 `target/x86_64-apple-darwin/release/amtop`。

```sh
rustup target add x86_64-apple-darwin
cargo build --locked --release --target x86_64-apple-darwin
```

## 键位

| 键 | 动作 |
| --- | --- |
| ↑ / ↓ 或 `k` / `j` | 移动选中行 |
| ← / → | 横向滚动整张进程表（含表头） |
| `g` / `G` | 跳到首行 / 尾行 |
| PageUp / PageDown | 向上 / 向下翻页 |
| `s` | 循环切换排序 CPU% → MEM → PID → NAME |
| `r` | 反转排序方向 |
| `/` | 按程序名或 PID 过滤 |
| Enter（搜索时） | 应用过滤并结束编辑 |
| `c` / `C` | 将选中进程的完整命令复制到 macOS 剪贴板 |
| Enter 或 `x`（进程表中） | 请求发送 SIGTERM |
| `K` | 请求发送 SIGKILL |
| `y` / `n`（确认框中） | 确认 / 取消发送信号 |
| 空格 | 暂停 / 恢复采样 |
| `?` | 显示或关闭键位帮助 |
| Esc | 关闭弹层或清除过滤 |
| `q` / Ctrl-C | 退出 |

进程表的每行最多显示 256 个终端字符格，超长命令以 `..` 结尾。复制读取采样中的完整命令，提示约 3 秒后恢复为快捷键。发送信号前，amtop 会再次核对 PID 和进程启动时间，并保护自身、PID 1 和系统标记进程。

## 指标与权限

- **进程 MEM** 读取 `task_info(TASK_VM_INFO).phys_footprint`，包含计入该进程的压缩内存，与 macOS「活动监视器」的「内存」列口径对齐。进程内存按 1024 进位显示为 B、KB、MB 或 GB。
- **系统内存已用** 近似为 App 内存（internal − purgeable）、wired 内存和压缩器实际占用的物理页之和。内存总量来自 `hw.memsize`，Swap 已用来自 `vm.swapusage`。
- **CPU%** 通过相邻两次采样的计数差计算。进程 CPU% 按采样间隔和逻辑核心数归一化，单线程跑满一核约为 `100 / 逻辑核心数`%，进程首次采样显示 `0.0`。

日常可用普通用户权限运行。读取不到进程内存时，MEM 显示 `-`。获取不到完整命令时，COMMAND 显示 `[程序名]`。如果需要查看更多进程的内存，可使用 `sudo ./target/release/amtop`。macOS 仍可能限制对部分系统进程的访问。

## 源码与检查

| 文件 | 职责 |
| --- | --- |
| [src/main.rs](src/main.rs) | 终端初始化和恢复、采样线程、事件循环 |
| [src/collect.rs](src/collect.rs) | 通过 Mach 和 macOS API 采集系统与进程指标 |
| [src/app.rs](src/app.rs) | 应用状态、进程筛选和快捷键 |
| [src/history.rs](src/history.rs) | 历史采样窗口和图表取样 |
| [src/ui.rs](src/ui.rs) | 布局、点图和进程表 |
| [src/ui/tests.rs](src/ui/tests.rs) | 布局、图表和进程表的渲染测试 |
| [src/terminal_probe.rs](src/terminal_probe.rs) / [src/kitty_graphics.rs](src/kitty_graphics.rs) | 图形协议探测和像素图传输 |

在 macOS 上运行格式检查、测试和 Clippy。

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```
