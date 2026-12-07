# Windows 与 Linux 命令行工具 anixops

`anixops` 与 macOS 版（`docs/macos-cli.md`）的命令、选项、文本输出、`--json` 字段和退出码完全一致，代码在 `crates/client-cli`
（解析、退出码、输出有单测；`tests/` 之外的端到端见下）。macOS 版仍是 Swift 实现，不动。

## 安装位置

| 包 | 位置 | PATH |
| --- | --- | --- |
| deb | `/usr/bin/anixops` | 已在 |
| tar.gz | `bin/anixops` | 否；`INSTALL.md` 与设置页给出 `sudo ln -sf` 命令 |
| MSI | 安装目录 `anixops.exe` | 安装时把安装目录加入系统 PATH（末尾，卸载时移除）；已打开的终端要重新打开 |
| 便携 ZIP | 解压目录 `anixops.exe` | 否；`README.txt` 说明，设置页给出为当前用户加 PATH 的 PowerShell 命令 |

## 与 macOS 版的差别

- 没有「先打开 App」这一步：引擎在系统服务（Windows）或守护进程（Linux）里一直运行。核心不可达（服务没起）退出码 69，
  `status` 也是 69；3 仍表示「`status -q`：核心在运行但没有连接」。
- 通道不是 `cli.sock`，而是窗口用的同一条：Windows 命名管道 `\\.\pipe\AnixOpsNet.Core`，Linux `/run/anixops-net/core.sock`，
  权限与窗口相同（管道访问列表、守护进程的 `SignedIn` 检查）。`--socket <路径>` 换成别的端点，供测试与便携版使用。
- 核心的回答里的句子是英文；工具自己的文字（帮助、标签、错误、成功提示）走共享词条（`cli.*`），语言取
  `ANIXOPS_LANG`（`zh` / `zh-Hant` / `en` 或区域名）、`LC_ALL` / `LC_MESSAGES` / `LANG`、Windows 用户显示语言，默认英文。
- Linux 的 `connect` 在 TUN 模式需要授权：有图形会话时 polkit 弹窗；纯终端会话没有授权代理，核心返回「TUN mode was not allowed」
  并提示改用系统代理模式，退出码 1，不会挂起（`--timeout` 默认 45 秒）。
- `connect` / `select` / `mode` 是机器级状态（核心一份），与窗口一致；多用户机器上影响所有人。

## 通道与白名单

`client-ipc` 增加 `Role::Cli`（`PROTOCOL` 仍为 1；不认识该角色的旧核心在打招呼时关闭连接，工具报 76）。核心按角色分流
（`client-service::Windows::serve`、`apps/linux-daemon`）：

- `Role::Window`：窗口命令，核心可向它提问（`session.*`）。
- `Role::Agent`：AI 工具，`agent.*`，有读取开关与脱敏（`docs/mcp-desktop.md`）。
- `Role::Cli`：只处理 `client_cli::wire::CALLS` 的八个请求，`serve_cli`；核心不会向它提任何问题，它不是「窗口」，所以收不到
  `session.confirm_action`、系统代理询问。

白名单在核心侧强制（`Client::cli`，`crates/client-core/src/client/cli.rs`）：`cli.status / connect / disconnect / mode / nodes /
select / test / import`，各自映射到窗口同名命令用的代码。不开放：改设置、导出、HTTPS 解密、根证书、插件、`runtime_control`、
MCP 开关。节点只给 id、名称、协议、测速，不含地址、密码、订阅令牌。`import` 的文本不写日志、不回显；文件由工具以用户身份读取后
发送，核心从不按窗口给的路径打开文件；大小上限与 macOS 一致（2 MiB，UTF-8）。
与 MCP 不同，它没有开关，默认可用，安全边界就是能打开窗口的本机登录用户。

## 测试

- `crates/client-cli`：解析表、退出码表、帮助与输出（三语）、`--json` 形状、用假核心跑完整命令行。
- `crates/client-core`：`the_command_line_tool_asks_only_its_own_requests`：白名单、错误码、节点不含地址。
- `crates/client-service/tests/cli.rs`：真实套接字 / 命名管道上 `Role::Cli` 能调八个请求，窗口命令、`agent.*`、`session.*` 与近似名字全部被拒，
  工具连接不会被核心当成窗口提问。
- `.github/scripts/linux-cli-e2e.py`：对真实守护进程；`native-msi-lifecycle.ps1`：安装后 `anixops --version`、`status --json`、
  `status -q`（3）、`connect`（69）、系统 PATH 含安装目录，卸载后 PATH 条目移除。
