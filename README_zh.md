<h1 align="center">amtop = top + ps + kill</h1>

<p align="center"><strong>终端里的 macOS 活动监视器。</strong></p>
<p align="center">简洁美观、开箱即用的 macOS 终端进程监视与管理工具。</p>
<p align="center">发现进程，查看详情，采取行动。一条命令，全程搞定。</p>

<p align="center"><a href="README.md">English</a> · <strong>简体中文</strong>　｜　<a href="#安装">安装</a> · <a href="#快捷键">快捷键</a> · <a href="https://github.com/Yunie9/amtop/releases/latest">下载</a></p>

几十个进程都叫 `node`，怎么知道哪个可以停？运行 **`amtop`**，从实时图表看到进程列表，再查完整启动命令、暂停或结束进程，全程不用切换窗口，也不用手抄 PID。

![Ghostty 中的 amtop，实时 CPU 和内存趋势图下方是按内存占用排序的进程列表](docs/amtop-preview.png)

<sub>截图来自 Ghostty。支持 Kitty 图形协议的终端显示像素点图，其他终端自动使用盲文点阵。</sub>

## 安装

### Homebrew（推荐）

```sh
brew install yunie9/tap/amtop
```

运行 `amtop` 启动，使用 `brew update && brew upgrade amtop` 升级。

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
cargo install --locked --git https://github.com/Yunie9/amtop.git --tag v0.2.0
```

</details>

## 从 47 个匹配结果里找到目标进程

### 1 · 搜索进程

按 `/`，输入 `node` 并回车。下图匹配到 **47 个进程**，包括 `node` 和 `node_repl`。按 `s` 可以按 CPU 或内存占用排序，已知 PID 时也可以直接搜索数字。

![搜索 node 匹配到 47 个进程，当前选中 PID 99829](docs/amtop-search.png)

### 2 · 按 Enter 看完整命令

选中 **PID 99829**，按 **Enter**。列表里只看得到命令开头，详情页末尾的 `codegraph.js serve --mcp` 才说明它在运行 CodeGraph 的 MCP 服务。按 `c` 复制 PID，按 `C` 复制完整命令。

![node 进程详情，显示父进程、内存占用、线程数、状态和 CodeGraph 启动参数](docs/amtop-details.png)

### 3 · 核对目标，再决定是否暂停

按 `p` 弹出暂停确认框。核对进程名和 PID 后，按 `y` 发送信号，或按 `n` / Esc 取消。需要恢复时，在详情页按 `R` 并确认。

![暂停确认框，等待确认是否向 PID 99829 的 node 进程发送 SIGSTOP](docs/amtop-signal.png)

按 `x` 请求正常退出，进程无响应时可用 `K` 强制结束。所有信号都需要确认。**空格只暂停监控采样**，进程会继续运行。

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

</details>

## 如何读懂数字

- **内存**采用 macOS 活动监视器的物理内存占用口径，包含计入该进程的压缩内存。
- **CPU** 按整机算力计算。10 个逻辑核心中有一个满载时，约为 10%。
- **权限** 日常使用普通账户即可。读不到内存时显示 `-`，读不到命令时显示 `[进程名]`。使用 sudo 可能看到更多数据，部分系统进程仍受保护。
