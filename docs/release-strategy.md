# 发布与 CI 策略

本文是 CI 分层和发布闸门的权威说明；其他文档（`docs/architecture/` 下的 iOS 设计文档）引用本文的“签名、产物矩阵和回滚门禁”时，以本文和 `release.yml` 为准。

## 三层 CI

| 层 | 何时运行 | 是否阻塞 | 内容 |
| --- | --- | --- | --- |
| 1. 快速检查 | PR、合并队列、main 的 push、schedule、手动 | `CI summary` 必需（PR 和队列里阻塞合入） | 各平台编译和单元测试：Rust、Swift 包、Windows 原生、Linux 原生、Android 原生和模拟器冒烟、iOS 运行时、“iOS and macOS Xcode build”、“iOS and macOS Release compile”（Apple 应用和功能对等清单的改动在 PR 上也要通过编译与单测，其余 Apple 输入可推迟到合并队列）；界面规则、`ui_lint`、规则覆盖、UI self-check、第三方声明 |
| 2. 合并后 | main 的 push、每天的 `schedule`、`workflow_dispatch`；涉及 Apple 的 PR 加 `ci:apple` 标签时提前预览 | main 上必须全部通过，PR 的 `CI summary` 不等待预览 | “macOS UI tests and accessibility audit”（分片）、“iOS UI tests (entry)”和“iOS UI tests (mesh-audit)”、macOS 颜色对比度、主窗口侧栏几何矩阵（“macOS sidebar geometry”四个分片）、“macOS screenshots and comparison with main”、iOS 截图分片和合并 job “iOS screenshots”、iOS 与 macOS 功能对等检查 |
| 3. 发布 tag | 每个 tag（rc 和正式） | `release-tag.yml` 失败即不打 tag | 第 2 层的 job 在目标提交上全部 `success` |

### 控制 macOS 分钟

GitHub 托管的 `macos-26` runner 全组织共享约 5 个并发位，第 2 层又占了大部分分钟（每次完整运行约 280 macOS 分钟）。下面几条只减少重复运行，不放宽任何必需检查：main 的每个提交的合并后 Apple 层、合并队列的第 1 层、发布 tag 的要求（`require-post-merge.sh`、`release-tag.yml`）都和以前一样严格。

- **push 合并。** main 和 `release/**` 的 push 运行按分支分组且不取消正在运行的：同一分支同时只执行一个，只有最新的一个排队，被更新的 push 顶掉的排队运行直接取消。没有运行的提交由下一个运行覆盖：它测的树包含这些提交，`post-merge-issue.sh` 和 `screenshot-compare.sh` 按“自上次全绿以来的所有提交”点名 PR、计入 PR 描述里的 `界面变化：` 确认，不要求每个 SHA 都有运行。合并队列、`schedule` 以及 main 和 `release/**` 上的 `workflow_dispatch` 仍按 SHA 分组，必定跑完。PR 的新推送取消旧运行，其他分支上的 `workflow_dispatch` 按分支分组，新的取消旧的。
- **其他分支的手动运行按 PR 的方式分类。** 在 main 和 `release/**` 之外的分支上 `workflow_dispatch` 不再是 `all`：改动取自与 `origin/main` 的合并基点，经 `classify-changes.sh` 分类，只有 Apple 路径变了才跑第 2 层的 Apple job（`apple_post = apple`）。main 和 `release/**` 上的手动运行仍是 `all` 加 `apple_post`，只有这样的运行才能满足发布闸门。
- **schedule 不重复验证。** 每天的运行仍然构建所有平台（刷新缓存），但如果当天的提交已经有一个 main 上已完成且成功的 push 或 `workflow_dispatch` 运行，并且 `post-merge-jobs.txt` 列出的 job 都成功（和发布闸门用同一个检查，`ci-schedule-verified.sh` 调 `require-post-merge.sh`），就把 `apple_post` 置为 false，在日志里写出证明它的运行。此时 `CI summary` 不要求第 2 层，也不更新基线和 issue（那次验证的运行已经做过）。找不到这样的运行则照常运行全部。
- **预览和分支手动运行按平台缩小范围。** 只对 `ci:apple` 的 PR 和其他分支上的手动运行：改动里所有被 `classify-changes.sh` 视为 Apple 相关的路径，如果都只属于 macOS（`apps/ios/Sources/NetworkCoreMac/`、`apps/ios/Sources/NetworkCoreMacTunnel/`、`apps/ios/UITests/NetworkCoreMac/`，对应 `project.yml` 中只编进 `NetworkCoreMac`、`NetworkCoreMacTunnel` 和 `NetworkCoreMacUITests` 的目录），就只跑 macOS 的第 2 层 job（UI 测试、侧栏几何、截图、功能对等）；都只属于 iOS（`apps/ios/UITests/NetworkCoreApp/`、`apps/ios/Sources/NetworkCoreWidget/`）就只跑 iOS 的 job；其他情况（共享 Swift、`UITests/Shared`、Rust crate、脚本、workflow、功能对等清单、未知路径）两个平台都跑。范围由 `.github/scripts/ci-apple-scope.sh` 计算（用例在 `ci-apple-scope.test.sh`），输出 `apple_post_mac` 和 `apple_post_ios`。`Apple preview report` 把被范围排除的 job 记为“skipped by scope”，不是失败。push、schedule、main 和 `release/**` 的手动运行两个输出都等于 `apple_post`。
- **使用约定。** `ci:apple` 在 PR 的 Apple 代码定稿后再加（它让每次推送都重跑整个 Apple 层）；已经有 PR 在跑同样检查的分支上不要手动触发 `ci.yml`；发布候选的 push 运行如果被更新的 push 顶掉（取消），在 main 上手动触发 `ci.yml`，通过后再打 tag。

`release.yml`（打包 Windows MSI 和 Linux 包，并在安装后的包上跑功能对等闸门，15–45 分钟）按同样的思路分层，不删任何检查，只改它们什么时候运行：

| 事件 | 运行内容 |
| --- | --- |
| `pull_request`（无 `ci:release` 标签） | 只跑 Release policy（含扣留策略、版本和 Android 策略校验）；打包和闸门跳过。其他标签的 `labeled` 事件不启动任何 job |
| `pull_request`（有 `ci:release` 标签） | 与分层之前完全一样：Release policy、第三方声明、Linux 和 Windows 打包及拉取请求模式的闸门。标签要在推送 commit 前加好，re-run 看不到后加的标签 |
| 推送到 main | Release policy 总是运行；改动了原先触发 PR 运行的那些路径时，再跑第三方声明、Linux 和 Windows 打包及闸门（拉取请求模式，对比推送前的提交）。只验证，不证明、不签名、不发布 |
| `schedule`（每天 04:43 UTC） | 与推送到 main 相同的完整打包和闸门（对比 head 的父提交） |
| tag 推送、`workflow_dispatch` | 与以前一样：CI 闸门、全部打包、强制模式的闸门、证明、发布；这是第 3 层，每个 tag 都要完整通过 |

main 的推送和每日运行失败时，`post-merge-issue` job 开（或更新）标签为 `release-validation-failure` 的 issue，点名自上一次成功且做过打包的运行以来合入的 PR（脚本 `.github/scripts/post-merge-issue.sh`，与 `ci.yml` 共用，各用各的标签）；之后全绿的运行评论并关闭它。

预期：合并队列的关键路径是 iOS 运行时（约 6.6 分钟）加 Xcode build（约 7.7 分钟），共约 15 分钟，Windows 原生约 12.8 分钟；此前把 Apple UI 测试和截图放在队列里，实测约 41 分钟。

## 合并后失败的处理

- main 上第 2 层的 job 失败，`post-merge-issue` job 自动开一个标签为 `post-merge-failure` 的 issue（已有未关闭的则评论），点名自上一次这些 job 全绿以来合入的 PR，规则是**当天修根因**：不重跑掩盖，不放宽断言、容差或超时。
- 之后 main 上这些 job 全绿的运行会在 issue 里评论并关闭它。
- 截图变化的确认仍然写在合入 PR 的描述里（`界面变化：` 行，见 `docs/ui-ux.md`）；合并后的比对读这个描述，未确认的变化照样失败。截图基线只从全绿的 main 运行升级（`post-merge-baseline` job）。

## 发布 tag 前的检查

- `release-tag.yml` 的第一个步骤调用 `.github/scripts/require-post-merge.sh`：目标提交上必须有一个已完成且成功的 `ci.yml` 运行，事件为 main 的 push 或 main 上的 `workflow_dispatch`（不接受 `schedule` 和 `merge_group`），且 `.github/scripts/post-merge-jobs.txt` 列出的每个 job 都是 `success`；否则输出 `::error::` 并说明怎么补跑。
- 之后沿用原有的闸门：同一提交上的 CI 运行必须所有 job 都运行并成功，`release.yml` 的 CI 闸门同样要求。队列运行里合并后的 Apple job 是跳过的，所以不能单独作为发布依据。
- 只改文档的提交，push 运行里所有构建 job 都跳过；但发布候选提交（见下节）的 push 会跑完整矩阵，不需要再手动触发。

## PR 检查与发布候选

PR 的检查范围取两份差异的并集，一份是分支从共同祖先起的改动，另一份是测试用合并提交相对目标分支的改动。目标分支上其他人的提交不会单独触发本 PR 的平台测试。跨目录移动同时检查原路径和新路径。

| PR 条件 | 必须通过 | 提前运行的 Apple UI、截图和功能对等检查 |
| --- | --- | --- |
| 改动 `apps/ios/`、`apps/macos/` 或 `docs/parity/` | Swift 包、五个运行时目标、Xcode Debug 和 Release | 默认不运行 |
| 其他需要 Apple 验证的输入 | 队列已启用时在队列验证，规则缺失或查询失败时在 PR 验证 | 默认不运行 |
| 以上两类 PR 在推送前加了 `ci:apple` | PR 与队列均验证编译和单测 | 在 PR 运行全套预览 |
| 不涉及 Apple 的改动 | 依路径运行其他平台检查 | 不运行 |

每次运行只有一个名为 `CI summary` 的必需检查。在 PR 上，它汇总第 1 层，已选中的任务失败、取消、跳过或缺失都会阻止合并。可选预览单独写到 `Apple preview report`。合并队列在待合入提交上验证第 1 层。main 的非纯文档推送、定时及手动完整运行仍由 `CI summary` 检查两层，只有全绿的 main 运行才能更新截图基线。

Xcode 始终执行原有的 `build-for-testing` 和产物检查。仅当本次运行有预览或合并后检查时才打包测试产物。每个下游任务只下载同一运行中本平台的 Debug 目录及相应的 `.xctestrun`。发布构建不读取这些包。

**发布候选只验证一次。** 发布候选提交指改动了 `docs/release-notes/**`（或 `.github/release-platforms.json`）的提交；版本号文件（根 `Cargo.toml`、Windows 的 `Directory.Build.props` 和 `app.manifest`、`apps/ios/project.yml`、Android `build.gradle.kts` 的 `versionName`/`versionCode`）本来就不属于“只改文档”，改了就跑完整矩阵。Classify 步骤对 main 的 push 里含候选文件的提交，和 `workflow_dispatch` 一样跑完整矩阵（含合并后的 Apple job，`apple_post=true`）。流程：

1. 开**一个**发布候选 PR，同时包含发布说明、版本号提升和 `release-platforms.json` 的改动（需要时）。
2. 合并后，这次合并的 push 运行就是完整验证，不必再手动触发 `ci.yml`。
3. 在这个提交上打 tag。`require-post-merge.sh` 接受 main 上的 push 运行，且该运行里 `post-merge-jobs.txt` 列出的 job 都跑了并成功。
4. 之后又合入的只改文档的 PR 不影响发布：tag 的目标提交只需是 main 的祖先，不必是 main 的最新提交。

没有放宽任何闸门：没有 job 因此被跳过，容差不变，`release-tag.yml` 的检查不变；只是把原来要手动补跑的完整运行改成发布候选 push 自动运行。

## 版本线与 release 分支

| 线 | 分支 | 用途 |
| --- | --- | --- |
| 1.3.x | `release/1.3`（2026-12 从 main 的 `6a186c9e` 切出） | 长期稳定线：只收补丁（1.3.x、`v1.3.2-rc.1`、`v1.3.2` 等）；tag 从这条分支打 |
| 1.4 | `main` | 1.4 开发（内核 0.6）；1.4 的 rc 和正式版在 `release/1.4` 切出之前仍从 main 打 |

规则：

- **补丁流程。** 先在 main 修（或同时修），再把同一修复回补到 `release/1.3`：回补 PR 的 base 是 `release/1.3`，从 `release/1.3` 切分支、cherry-pick，PR 描述写明对应的 main PR。回补 PR 与 main 的 PR 一样要求 `CI summary` 全绿。发布候选（发布说明、版本号、`release-platforms.json`、固定的内核版本）直接做在 `release/1.3` 上，不进 main。
- **合并方式。** `release/*` 没有合并队列：所有检查全绿后直接 squash 合并，不使用 auto-merge 排队。因为没有队列，macOS 编译在 `release/*` 的 PR 上照常运行，不推迟（`ci-apple-pr.sh` 按 PR 的 base 分支查询队列规则，release/* 没有队列）。
- **CI 范围。** `ci.yml` 和 `release.yml` 对 `release/**` 的 push 与 main 的 push 做同样的验证（含合并后的 Apple UI 测试、截图比对和功能对等，包括截图基线 job；缓存仍只由 main 写入）。`post-merge-failure` 和 `release-validation-failure` 两个 issue job 仍只对 main 开 issue，release 分支上的失败由负责回补的线程直接修。
- **发布闸门接受哪些运行。** 版本 `vX.Y.Z[-pre]` 的目标提交必须是 `main` 或 `release/X.Y` 的祖先（只认 tag 自己的 MAJOR.MINOR，不认其他 release 分支）；同一提交上要有已完成且成功的 `ci.yml` 运行，事件为 push 或 `workflow_dispatch`，分支为 `main` 或 `release/X.Y`（或 main 的合并队列运行），且所有 job 都运行并成功、`CI summary` 成功。三处同步执行：`release-tag.yml`（`verify` 和 `tag` job）、`release.yml` 的 CI 闸门、`require-post-merge.sh`（合并后的 Apple job）。`schedule` 运行仍不接受。其余检查（版本号、`stable-core-pin.py`、发布说明、扣留平台策略、Android 策略、功能对等）一字不改；扣留平台和 Android 策略仍与保护分支 `main` 的策略合并取并集。
- **从哪里运行。** 打 tag 的 `release-tag.yml` 永远从 `main` 运行（`workflow_dispatch` 的 ref 必须是 main），`commit` 填 `release/1.3` 上要发布的提交的完整 SHA；tag 创建后 `release.yml` 在 tag 上运行，使用的是该提交里的 workflow，所以闸门的这些改动必须同时存在于 `release/1.3`（和 main 一样的内容）。
- **规则集。** `release/*` 的分支规则集（禁止删除、禁止强推、必须经 PR、必需检查 `CI summary`）由仓库管理员在 GitHub 设置，步骤见 `docs/manual-intervention.md`「release/* 分支规则集」。
