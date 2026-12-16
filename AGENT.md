# Agent 规范

AI 编码助手与贡献者在本仓库工作时必须遵守：

- 只在本机编辑代码、文档和 workflow；不在本机执行测试、构建、编译、打包或发布。
- 所有验证通过 GitHub Actions 完成。推送后只对当前 commit 的 run 做一次、最多两次非阻塞查询；不得使用
  `gh run watch`、无限循环或长时间轮询。失败时只读取失败 job/step 日志；只有 run `completed` 且 `success` 才能声称 CI 通过。
- 内核代码（协议、引擎、MITM、脚本运行时、平台适配 crate）只在
  [AnixOps/networkcore_anixops](https://github.com/AnixOps/networkcore_anixops) 修改；本仓库只通过 `Cargo.toml` 中固定的
  `rev` 引用内核。需要内核改动时，先在内核仓库合并，再在本仓库升级 `rev`。
- 不得在本仓库依赖私有仓库（例如 anx）：本仓库公开，cargo 会解析所有依赖，包括可选依赖。
- 无法自动完成的事项记录到 `docs/manual-intervention.md`。
- 自 1.4.x 起新增的客户端逻辑先写在 Rust 共享层（`crates/client-core`、`crates/client-view`），平台只写界面；见 [docs/architecture.md](docs/architecture.md)「共享层优先」。
- 模块边界、对外接口、允许依赖和评审责任见 [docs/MAINTAINERS.md](docs/MAINTAINERS.md)，兼容与过渡代码及其移除条件见 [docs/compat-register.md](docs/compat-register.md)；新增模块或兼容代码须在同一个 PR 里更新这两个文件。
- 代码量与临时代码限制见 [docs/MAINTAINERS.md](docs/MAINTAINERS.md)「代码量限制」：手写源文件不超过 1500 行（超出的既有文件登记在 `.github/code-limits.toml`，只许缩小），PR 超过 800 行改动或触及超过 800 行的文件会有提示，改动触及的函数超过 80 行或 20 个分支会收到 `check-function-size.py` 的警告（仅提示，请拆分）；构建产物（Windows MSI、Android APK 与 AAB、Linux 窗口与守护进程程序）体积受 `.github/artifact-budget.toml` 约束，超预算或比最新发布版增长超过 10% 即失败，提高预算须在同一 PR 的预算文件中写明 `raise_reason`；临时代码标记（`TODO`、`FIXME`、`HACK`、`XXX`）必须写成 `TODO(<负责人>, <移除条件>)`，例如 `// TODO(kalijerry, remove after 1.4.0): ...`；新增直接第三方依赖须在 [docs/dependency-register.md](docs/dependency-register.md) 补一行（许可证与理由）；模块间依赖不得超出 MAINTAINERS 的「允许依赖」，各平台应用不得引用其他平台的目录。
- 客户端 UI 只维护各平台的原生实现。停止推进非原生 UI 变更，清理现有非原生 UI 时一并移除专用依赖、资源、测试及构建和发布入口。
- Windows 和 Linux 原生界面以 macOS 客户端为视觉参考，对齐布局、信息层级和品牌风格，交互使用各平台原生控件。
- 清理冗余代码前核对原生客户端、共享后端、数据迁移和发布流程的调用关系，删除已无调用方及兼容用途的实现。
- 所有平台的界面改动都必须遵守 AnixOps Design 的操作与层级规范（`guidelines/actions.md`），客户端的组件对照和自查清单见
  [`docs/ui-ux.md`](docs/ui-ux.md)。界面 PR 的描述里写明自查结果；要破例先改规范。

## 合并队列与三层 CI

CI 分三层（详见 [docs/release-strategy.md](docs/release-strategy.md)、[docs/ui-ux.md](docs/ui-ux.md)「合并后的截图门禁」）：

1. **PR 和合并队列里阻塞**（`CI summary` 必需）：除 Apple 外各平台的编译和单元测试，以及界面规则、`ui_lint`、规则覆盖、UI self-check、第三方声明。PR 和合并队列不跑任何 macOS job（含 Apple 编译）。
2. **夜间和发布验证**（夜间运行：main 上 `ci.yml` 的 `workflow_dispatch`（`nightly=true`，由外部定时任务每天伦敦时间 04:00 在 main 上触发；`ci.yml` 不使用 GitHub `schedule`，因为它会晚点数小时）；main 或 `release/**` 上的 `workflow_dispatch`、发布候选的 push 到 main、对 `release/**` 的 push）：Apple 编译、UI 测试和无障碍审计、截图比对和几何门禁、功能对等；这些运行里它们必须全绿。失败自动开标签为 `post-merge-failure` 的 issue，点名自上次全绿以来合入的 PR，规则是**当天修根因**；之后全绿的运行会评论并关闭它。
3. **每个 tag（rc 和正式）**：要求第 2 层的 job 在目标提交上全部成功（`release-tag.yml` 调用 `.github/scripts/require-post-merge.sh`）；发布闸门对夜间运行与普通手动运行一视同仁：只接受所有 job 都运行并成功的运行，夜间运行因“该提交已被更早的运行验证”而跳过后置 Apple job 时有 skipped job，因此不被接受（以那个更早的运行为依据）。

- PR 描述里的 `界面变化：` 确认仍然必须写：合并后的截图比对读合入 PR 的描述，未确认的变化照样失败。
- 线程在 PR 其余检查全绿后用自动合并（auto-merge）把 PR 送进队列，不再直接合并。
- **macOS 只在夜间运行（main 上 `ci.yml` 的 `workflow_dispatch`，`nightly=true`，外部定时任务每天伦敦时间 04:00 触发；命令 `gh api repos/AnixOps/anixops-net/actions/workflows/ci.yml/dispatches -X POST -f ref=main -f 'inputs[nightly]=true'`）和发布验证里运行**；白天没有任何标签或手动触发能运行 macOS（没有 `ci:apple`）。Apple 的破坏会出现在夜间 issue 里，必须当天修复。
- `release.yml`（打包 Windows MSI / Linux 包并在安装后的包上跑功能对等闸门，15–45 分钟）同样分层：PR 上只跑 Release policy（快速）；给 PR 加 `ci:release` 标签（同样要在推送 commit 之前加好，re-run 看不到后加的标签；加标签本身会启动一次运行）才在 PR 上跑打包和闸门。合并后（main 的 push、每天 04:43 UTC 的 `schedule`）运行完整打包和闸门，只验证、不证明、不发布，闸门沿用 PR 的回退模式（已通过的入口不得回退，尚未对等不算失败）；失败自动开标签为 `release-validation-failure` 的 issue，点名自上次全绿以来合入的 PR，全绿的运行会评论并关闭它。tag 和手动触发始终跑完整打包和强制闸门，不放宽。
- 队列失败的 PR 会被移出队列，修好后重新入队。
- 控制 macOS 分钟（见 [docs/release-strategy.md](docs/release-strategy.md)「控制 macOS 分钟」）：已经有 PR 在跑同样检查的分支上不要对 `ci.yml` 做 `workflow_dispatch`；发布候选的 push 运行如果被更新的 push 顶掉（取消），打 tag 前先在 main 上手动触发 `ci.yml`。
- main 的非纯文档 push 只运行非 Apple 的 job（同一分支同时只执行一个 push 运行，排队中的旧运行会被新的顶掉）；发布候选的 push 和夜间运行才跑 Apple 层；截图基线只从全绿的 main 运行升级。
