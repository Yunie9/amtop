<h1 align="center">amtop = top + ps + kill</h1>

<p align="center"><strong>终端里的 macOS 活动监视器。</strong></p>

<p align="center"><a href="README.md">English</a> · <strong>简体中文</strong>　｜　<a href="#快捷键">快捷键</a> · <a href="https://github.com/Yunie9/amtop/releases/latest">下载</a></p>

**搜到 38 个匹配 `node` 的进程，哪个才是你的开发服务器？** 在 amtop 里查看父进程、完整启动命令和最近一分钟的 CPU 与内存变化。确认目标后，直接暂停或结束进程，全程不用手抄 PID。

**Homebrew · macOS · 支持 Apple Silicon 和 Intel** · [MIT 许可](LICENSE)

```sh
brew install yunie9/tap/amtop
amtop
```

![Ghostty 中的 amtop，实时 CPU 和内存趋势图下方是按 CPU 占用排序的进程列表](docs/amtop-preview.png)

<sub>截图为 Ghostty 中的 v0.3.0。支持 Kitty 图形协议的终端显示像素点图，其他终端自动使用盲文点阵。</sub>

## 安装与升级

如果已通过 Homebrew 安装，运行 `brew update && brew upgrade amtop` 即可升级。

<details>
<summary>使用 Shell 脚本安装或升级</summary>

```sh
curl -fsSL https://raw.githubusercontent.com/Yunie9/amtop/main/install.sh | sh
```

运行 `amtop` 即可启动。如果找不到命令，直接运行 `~/.local/bin/amtop`。

</details>

<details>
<summary>使用 Cargo 从源码安装</summary>

安装稳定版 Rust 和 Xcode 命令行工具后运行

```sh
cargo install --locked --git https://github.com/Yunie9/amtop.git --tag v0.3.0
```

</details>

运行 `amtop --version` 可以确认当前终端使用的版本。

## 从整机负载找到要处理的进程

### 1 · 缩小范围

按 `/`，输入 `node` 并回车，列表里还剩 **38 个匹配结果**。上方图表仍显示整机用量。按 `s` 可以按内存占用或累计 CPU 时间排序，已知 PID 时也可以直接搜索数字。

![搜索 node 得到 38 个匹配结果，当前选中 PID 31560](docs/amtop-search.png)

### 2 · 看看是谁启动了它

选中一行，按 **Enter** 打开详情。下图展示另一个匹配项 `node_repl`（PID 32831）。从父进程可以看出它由 `codex` 启动，完整命令则告诉你运行的是哪个可执行文件。

详情页可以回看最近 **60 秒的 CPU 和内存变化**，包括打开详情前已采集的数据。按 `c` 复制 PID，按 `C` 复制完整命令。

![node_repl 的 CPU 和物理内存趋势、父进程与完整启动命令](docs/amtop-details.png)

### 3 · 操作前核对目标

按 `x` 请求正常退出。如果进程无响应，按 `K` 打开下图的强制退出确认框。核对名称、PID 和信号后，按 `y` 确认，按 `n` 或 Esc 取消。强制退出可能丢失未保存的内容。

![强制退出确认框，等待确认是否向 PID 32831 的 node_repl 发送 SIGKILL](docs/amtop-signal.png)

在详情页按 `p` 暂停进程，按 `R` 恢复进程。**空格只暂停监控采样**。

> 分享截图或复制出的命令前，请检查用户名、私人路径和命令参数中的凭据。

## 快捷键

按 `?` 随时查看帮助。窗口太窄时，用 ← / → 或触摸板双指横滑查看命令。横滑需要终端支持。在 Ghostty 和 cmux 中，按住 Shift 拖选文字。

<details>
<summary>展开全部快捷键</summary>

| 键位 | 操作 |
| --- | --- |
| ↑ / ↓ 或 `k` / `j` | 上下移动选中行 |
| ← / → 或触摸板左右滑动 | 横向滚动进程表 |
| `g` / `G` | 跳到首行 / 尾行 |
| Page Up / Page Down | 向上 / 向下翻页 |
| `s` / `r` | 循环切换 PID、Name、CPU%、Memory、State、Threads、CPU time 排序 / 反转主排序方向。同值按名称、PID 升序排列 |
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

</details>

## 如何读懂数字

- **Load average** 依次显示过去 1、5、15 分钟的平均负载。灰蓝色小图显示最近一分钟的变化，按当前窗口内的峰值缩放。
- **CPU%** 按整机算力计算。在 10 个逻辑核心的 Mac 上，一个满载线程约占 10%。黄色、橙色和红色分别表示用量达到 0.5、0.9 和 2 个逻辑核心。连续三次达到 0.9 核时出现 `!`，提醒你检查持续占用。
- **CPU time** 是所有线程累计使用的 CPU 时间。多线程并行时，它可能超过进程从启动至今的时长。
- **Memory** 沿用 macOS 活动监视器的物理内存占用口径，包含计入该进程的压缩内存。**Memory%** 是它占物理内存总量的比例，两列共用排序。amtop 按 1 KB = 1024 字节、1 MB = 1024 KB 换算。对照活动监视器时，请核对同一 PID，并留意单位和刷新时间的差异。
- **Processes** 统计本轮成功读取的进程。搜索只过滤列表。Runnable 表示有线程可运行，Sleeping 表示正在等待，Stopped 表示已暂停。

日常使用普通账户即可。读不到的内存显示为 `-`，读不到的命令显示为 `[进程名]`。使用 sudo 可能看到更多数据，部分系统进程仍受保护。

## 反馈

欢迎[报告问题或提出建议](https://github.com/Yunie9/amtop/issues/new)。遇到显示问题时，请附上终端名称、窗口行列数、macOS 版本和 `amtop --version` 的输出。分享前请隐去私人信息。
