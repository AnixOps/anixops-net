# 发布与 CI 策略

本文是 CI 分层和发布闸门的权威说明；其他文档（`docs/architecture/` 下的 iOS 设计文档）引用本文的“签名、产物矩阵和回滚门禁”时，以本文和 `release.yml` 为准。

## 三层 CI

| 层 | 何时运行 | 是否阻塞 | 内容 |
| --- | --- | --- | --- |
| 1. 快速检查 | PR、合并队列、main 的 push、schedule、手动 | `CI summary` 必需（PR 和队列里阻塞合入） | 各平台编译和单元测试：Rust、Swift 包、Windows 原生、Linux 原生、Android 原生和模拟器冒烟、iOS 运行时、“iOS and macOS Xcode build”、“iOS and macOS Release compile”（Apple 的这几个在合并队列和 main 上阻塞；普通 PR 不占 macOS，记为 deferred to merge queue，加 `ci:apple` 标签才在 PR 上跑）；界面规则、`ui_lint`、规则覆盖、UI self-check、第三方声明 |
| 2. 合并后 | main 的 push、每天的 `schedule`、`workflow_dispatch`；PR 加 `ci:apple` 标签、或 PR 改动了 `apps/ios/`、`apps/macos/`、`docs/parity/` 时也在 PR 上跑（不必需） | 在 main 上 `CI summary` 必需；PR 和队列里记为 post-merge | “macOS UI tests and accessibility audit”（分片）、“iOS UI tests (entry)”和“iOS UI tests (mesh-audit)”、macOS 颜色对比度、主窗口侧栏几何矩阵、“macOS screenshots and comparison with main”、iOS 截图分片和合并 job “iOS screenshots” |
| 3. 发布 tag | 每个 tag（rc 和正式） | `release-tag.yml` 失败即不打 tag | 第 2 层的 job 在目标提交上全部 `success` |

`release.yml`（打包 Windows MSI 和 Linux 包，并在安装后的包上跑功能对等闸门，15–45 分钟）按同样的思路分层，不删任何检查，只改它们什么时候运行：

| 事件 | 运行内容 |
| --- | --- |
| `pull_request`（无 `ci:release` 标签） | 只跑 Release policy（含扣留策略、版本和 Android 策略校验）；打包和闸门跳过。其他标签的 `labeled` 事件不启动任何 job |
| `pull_request`（有 `ci:release` 标签） | 与分层之前完全一样：Release policy、第三方声明、Linux 和 Windows 打包及拉取请求模式的闸门。标签要在推送 commit 前加好，re-run 看不到后加的标签 |
| 推送到 main | Release policy 总是运行；改动了原先触发 PR 运行的那些路径时，再跑第三方声明、Linux 和 Windows 打包及闸门（拉取请求模式，对比推送前的提交）。只验证，不证明、不签名、不发布 |
| `schedule`（每天 04:43 UTC） | 与推送到 main 相同的完整打包和闸门（对比 head 的父提交） |
| tag 推送、`workflow_dispatch` | 与以前一样：CI 闸门、全部打包、强制模式的闸门、证明、发布；这是第 3 层，每个 tag 都要完整通过 |

main 的推送和每日运行失败时，`post-merge-issue` job 开（或更新）标签为 `release-validation-failure` 的 issue，点名自上一次成功且做过打包的运行以来合入的 PR（脚本 `.github/scripts/post-merge-issue.sh`，与 `ci.yml` 共用，各用各的标签）；之后全绿的运行评论并关闭它。

主窗口侧栏几何矩阵属于第二层，由 `apple_post` 选择。合并队列跳过该矩阵。带 `ci:apple` 标签或因改动路径而启用第二层检查的 PR 提前运行矩阵，结果仅供评审参考。main 的合并后检查要求四个语言与外观分片全部成功，截图纳入基线比对。每个候选及正式 tag 均须由 `require-post-merge.sh` 核实目标提交的四个分片全部通过。

按每个组合启动应用 8 次、截取 336 张窗口图估算，构建完成后几何检查增加约 12–20 分钟，四个分片合计约 48–80 分钟运行器时间。此估算不含排队和基线比对，实际耗时以首次完整运行为准。

合并队列的关键路径为运行时构建（约 6.6 分钟）和应用构建（约 7.7 分钟），共约 15 分钟。此前完整界面测试和截图均在队列内运行时，实测约 41 分钟。

## 合并后失败的处理

- main 上第 2 层的 job 失败，`post-merge-issue` job 自动开一个标签为 `post-merge-failure` 的 issue（已有未关闭的则评论），点名自上一次这些 job 全绿以来合入的 PR，规则是**当天修根因**：不重跑掩盖，不放宽断言、容差或超时。
- 之后 main 上这些 job 全绿的运行会在 issue 里评论并关闭它。
- 截图变化的确认仍然写在合入 PR 的描述里（`界面变化：` 行，见 `docs/ui-ux.md`）；合并后的比对读这个描述，未确认的变化照样失败。截图基线只从全绿的 main 运行升级（`post-merge-baseline` job）。

## 发布 tag 前的检查

- `release-tag.yml` 的第一个步骤调用 `.github/scripts/require-post-merge.sh`：目标提交上必须有一个已完成且成功的 `ci.yml` 运行，事件为 main 的 push 或 main 上的 `workflow_dispatch`（不接受 `schedule` 和 `merge_group`），且 `.github/scripts/post-merge-jobs.txt` 列出的每个 job 都是 `success`；否则输出 `::error::` 并说明怎么补跑。
- 之后沿用原有的闸门：同一提交上的 CI 运行必须所有 job 都运行并成功，`release.yml` 的 CI 闸门同样要求。队列运行里合并后的 Apple job 是跳过的，所以不能单独作为发布依据。
- 只改文档的提交，push 运行里所有构建 job 都跳过；但发布候选提交（见下节）的 push 会跑完整矩阵，不需要再手动触发。

## 左移与只验证一次

目标：同一件事不在 PR、合并后、发布前反复验证。

**Apple 界面改动在 PR 上就跑第 2 层。** `ci.yml` 的 Classify 步骤在 `pull_request` 事件里，只要 diff 触及 `apps/ios/`、`apps/macos/`（目前 Apple 应用都在 `apps/ios/`）或 `docs/parity/`（对齐清单，iOS 和 macOS 对齐闸门读它），就等同于加了 `ci:apple` 标签：`apple_post=true`，Apple UI 测试、截图和 iOS/macOS 功能对齐闸门在 PR 上运行，对齐或界面回归在合入前就能看到。谓词在 `.github/scripts/ci-path-rules.sh apple-ui`，测试在 `ci-path-rules.test.sh`。结果在 PR 上仍是显示不必需（与标签一致），合并队列行为不变（仍只跑第 1 层）。Windows、Linux、Android 的对齐闸门本来就按路径在 PR 上运行（`windows_native`、`linux_native`、`android_native`），没有标签门槛，无需改动。`ci:apple` 标签仍可用于其他改动想提前看 Apple 结果的情况。

**发布候选只验证一次。** 发布候选提交指改动了 `docs/release-notes/**`（或 `.github/release-platforms.json`）的提交；版本号文件（根 `Cargo.toml`、Windows 的 `Directory.Build.props` 和 `app.manifest`、`apps/ios/project.yml`、Android `build.gradle.kts` 的 `versionName`/`versionCode`）本来就不属于“只改文档”，改了就跑完整矩阵。Classify 步骤对 main 的 push 里含候选文件的提交，和 `workflow_dispatch` 一样跑完整矩阵（含合并后的 Apple job，`apple_post=true`）。流程：

1. 开**一个**发布候选 PR，同时包含发布说明、版本号提升和 `release-platforms.json` 的改动（需要时）。
2. 合并后，这次合并的 push 运行就是完整验证，不必再手动触发 `ci.yml`。
3. 在这个提交上打 tag。`require-post-merge.sh` 接受 main 上的 push 运行，且该运行里 `post-merge-jobs.txt` 列出的 job 都跑了并成功。
4. 之后又合入的只改文档的 PR 不影响发布：tag 的目标提交只需是 main 的祖先，不必是 main 的最新提交。

没有放宽任何闸门：没有 job 因此被跳过，容差不变，`release-tag.yml` 的检查不变；只是把原来要手动补跑的完整运行改成发布候选 push 自动运行。
