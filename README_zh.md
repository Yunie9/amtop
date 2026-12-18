<h1 align="center">amtop</h1>

<p align="center">在终端里查看 macOS 的系统活动与进程。</p>

<p align="center">
  <a href="README.md">English</a> · <strong>简体中文</strong><br>
  <a href="#安装">安装</a> · <a href="#快捷键">快捷键</a> · <a href="#指标与权限">指标</a>
</p>

![amtop 终端界面，上方并排显示 CPU 和内存点图，下方显示进程表](docs/amtop-preview.png)

<p align="center"><sub>终端预览，使用示例数据</sub></p>

## 功能概览

- **系统概览。** 查看 1、5、15 分钟负载，以及 CPU、内存和 Swap 使用情况。趋势图覆盖最近约 60 秒。窗口较宽时还会显示逻辑核心数和负载趋势。
- **进程表与详情。** 支持排序、过滤和横向滚动，并显示最近采样的进程状态。打开详情可查看完整命令、复制 PID 或命令，也可在确认后发送信号。
- **macOS 原生支持。** 适用于 Apple Silicon 和 Intel Mac。支持 Kitty 图形协议的终端显示像素点图，其他终端使用 Braille 点图。

## 安装

### 安装预编译版

```sh
curl -fsSL https://raw.githubusercontent.com/Yunie9/amtop/main/install.sh | sh
```

[安装脚本](install.sh)使用 macOS 自带工具，自动选择适合本机架构的版本，校验 SHA-256，再安装到 `~/.local/bin`。该目录已在 `PATH` 中时可直接运行 `amtop`，也可用 `~/.local/bin/amtop` 启动。升级时重新执行同一条命令即可。[GitHub Releases](https://github.com/Yunie9/amtop/releases/latest) 也提供压缩包下载。

### 使用 Cargo 安装

装好稳定版 Rust 和 Xcode 命令行工具后，可从发布标签编译安装。

```sh
cargo install --locked --git https://github.com/Yunie9/amtop.git --tag v0.2.0
```

如果 Cargo 的 bin 目录已加入 `PATH`，可直接运行 `amtop`。使用默认 Cargo 配置时，也可运行 `~/.cargo/bin/amtop`。

<details>
<summary>从本地源码构建</summary>

```sh
git clone https://github.com/Yunie9/amtop.git
cd amtop
cargo build --locked --release
./target/release/amtop
```

运行 `./target/release/amtop --help` 可查看命令行用法。

Apple Silicon Mac 也可以交叉构建 Intel 版本。

```sh
rustup target add x86_64-apple-darwin
cargo build --locked --release --target x86_64-apple-darwin
```

Intel 版本位于 `target/x86_64-apple-darwin/release/amtop`。

</details>

## 快捷键

| 键位 | 操作 |
| --- | --- |
| ↑ / ↓ 或 `k` / `j` | 上下移动选中行 |
| ← / → 或触摸板左右滑动 | 横向滚动进程表 |
| `g` / `G` | 跳到首行 / 尾行 |
| Page Up / Page Down | 向上 / 向下翻页 |
| `s` / `r` | 循环切换 CPU%、MEM、PID、NAME 排序 / 反转排序方向 |
| `/` | 按名称或 PID 过滤 |
| Enter | 在过滤编辑中应用过滤，或打开选中进程的详情 |
| `c` | 将选中进程的 PID 复制到剪贴板 |
| `C` | 将选中进程的完整命令复制到剪贴板 |
| `p` / `R` | 在详情页中用 SIGSTOP 暂停进程 / 用 SIGCONT 恢复进程 |
| `x` / `K` | 在进程表或详情页中请求发送 SIGTERM / SIGKILL |
| `y` / `n` | 确认 / 取消发送信号 |
| 空格 | 暂停 / 恢复采样 |
| `?` / Esc | 切换帮助 / 关闭弹层、返回进程表或清除过滤 |
| `q` / Ctrl-C | 退出 |

将指针移到进程表上方，用双指左右滑动。此操作需要终端转发横向滚动事件。在 Ghostty 和 cmux 中，鼠标事件上报开启时，可按住 Shift 拖选终端文本。

进程表的 **STATE** 列和详情页的 **State** 行显示最近采样的状态，例如可运行（**RUNNABLE**）、休眠（**SLEEPING**）或暂停（**STOPPED**）。详情页还显示 PID、父进程 PID、用户、CPU 占用、物理内存、线程数和采集到的完整命令。进程不可用时保留最后一次采样。命令较长时可用 ↑ / ↓ 或 Page Up / Page Down 滚动。按 Esc 返回进程表并保留当前过滤条件。

进程表每行最多显示 1,024 个终端字符格，超长命令以 `...` 结尾。按 `C` 复制采集到的完整命令。复制提示约 3 秒后消失。发送信号前，amtop 会再次核对 PID 和进程启动时间，并保护自身、PID 1 和系统标记进程。

## 指标与权限

- **进程 MEM。** 使用 `task_info(TASK_VM_INFO).phys_footprint`，与「活动监视器」的内存口径对齐，包含计入进程的压缩内存。显示单位按 1024 进位。
- **系统内存。** 已用量近似为 App 内存（internal − purgeable）、有线内存和压缩器实际占用的物理页之和。总量来自 `hw.memsize`，Swap 用量来自 `vm.swapusage`。
- **CPU%。** 根据相邻两次采样的计数差计算。进程 CPU% 按逻辑核心数归一化，单线程跑满一核约为 `100 / 逻辑核心数`%，首次采样显示 `0.0`。

日常使用普通用户权限即可。读不到内存时显示 `-`，拿不到命令时显示 `[程序名]`。运行 `sudo ./target/release/amtop` 可以读取更多进程的内存，macOS 仍可能限制对受保护进程的访问。

## 开发

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

| 源码 | 职责 |
| --- | --- |
| [`main.rs`](src/main.rs) | 终端初始化与恢复、采样线程和事件循环 |
| [`collect.rs`](src/collect.rs) | 通过 Mach 和 macOS API 采集系统与进程指标 |
| [`app.rs`](src/app.rs) · [`history.rs`](src/history.rs) | 应用状态、输入和历史采样 |
| [`ui.rs`](src/ui.rs) · [`ui/tests.rs`](src/ui/tests.rs) | 终端布局、渲染和回归测试 |
| [`terminal_probe.rs`](src/terminal_probe.rs) · [`kitty_graphics.rs`](src/kitty_graphics.rs) | 终端探测和像素图传输 |
