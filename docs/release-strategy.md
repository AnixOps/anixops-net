# 发布与 CI 策略

本文是 CI 分层和发布闸门的权威说明；其他文档（`docs/architecture/` 下的 iOS 设计文档）引用本文的“签名、产物矩阵和回滚门禁”时，以本文和 `release.yml` 为准。

## 三层 CI

**GitHub 托管的 macOS（`macos-26`）白天不得用于任何事。** 所有 macOS job（Apple 编译和合并后的 UI、截图、功能对等）只在两处运行：每天伦敦时间 04:00 的夜间运行（main 上 `ci.yml` 的 `workflow_dispatch`，输入 `nightly=true`，运行名为 `CI nightly`，由外部定时任务每天伦敦时间 04:00 触发；`ci.yml` 不用 GitHub `schedule`，它会晚点 11–19 小时，使 macOS 在白天运行）全量运行，以及发布验证（main 或 `release/**` 上的 `workflow_dispatch`、改动发布说明或 `release-platforms.json` 的发布候选 push 到 main、对 `release/**` 的 push）。PR、合并队列、main 的普通 push、其他分支上的手动运行都不跑任何 macOS job，不论有没有标签（`ci:apple` 已取消）。

| 层 | 何时运行 | 是否阻塞 | 内容 |
| --- | --- | --- | --- |
| 1. 快速检查 | PR、合并队列、main 的 push、手动 | `CI summary` 必需（PR 和队列里阻塞合入） | 除 Apple 外各平台的编译和单元测试：Rust、Windows 原生、Linux 原生、Android 原生和模拟器冒烟；界面规则、`ui_lint`、规则覆盖、UI self-check、第三方声明 |
| 2. 夜间和发布 | 每天的夜间运行（`workflow_dispatch`，`nightly=true`）；发布验证（见上） | 这些运行里 `CI summary` 要求全部通过 | Apple 编译（Swift 包、iOS 运行时、“iOS and macOS Xcode build”、“iOS and macOS Release compile”）和合并后检查：“macOS UI tests and accessibility audit”（分片）、“iOS UI tests (entry)”和“iOS UI tests (mesh-audit)”、macOS 颜色对比度、主窗口侧栏几何矩阵、“macOS screenshots and comparison with main”、iOS 截图、iOS 与 macOS 功能对等检查 |
| 3. 发布 tag | 每个 tag（rc 和正式） | `release-tag.yml` 失败即不打 tag | 第 2 层的合并后 job 在目标提交上全部 `success`（`post-merge-jobs.txt`）；同一次运行的 `CI summary` 成功，因此 Apple 编译 job 也必须成功；夜间运行与普通手动运行同规则：跳过了后置 job（见下文）的不算 |

### 控制 macOS 分钟

macOS runner 全组织共享约 5 个并发位，所以白天一律不用。Apple 的破坏在第二天早上由夜间运行发现：`post-merge-issue` 把 Apple 编译 job 和合并后 job 一起监控，失败时开 `post-merge-failure` issue，点名自上一次全绿运行（夜间运行是常态来源，也可以是发布验证运行）以来合入的 PR，规则是**当天修根因**。

- **push 合并。** main 和 `release/**` 的 push 运行按分支分组且不取消正在运行的：同一分支同时只执行一个，只有最新的一个排队，被更新的 push 顶掉的排队运行直接取消。没有运行的提交由下一个运行覆盖：它测的树包含这些提交，`post-merge-issue.sh` 和 `screenshot-compare.sh` 按“自上次全绿以来的所有提交”点名 PR、计入 PR 描述里的 `界面变化：` 确认，不要求每个 SHA 都有运行。合并队列、`schedule` 以及 main 和 `release/**` 上的 `workflow_dispatch` 仍按 SHA 分组，必定跑完。PR 的新推送取消旧运行，其他分支上的 `workflow_dispatch` 按分支分组，新的取消旧的。
- **其他分支的手动运行按 PR 的方式分类。** 改动取自与 `origin/main` 的合并基点，经 `classify-changes.sh` 分类，只选择非 Apple 平台。main 和 `release/**` 上的手动运行是完整的发布验证，只有这样的运行（或发布候选的 push）才能满足发布闸门。
- **夜间运行怎么触发。** 外部定时任务每天伦敦时间 04:00 执行 `gh api repos/AnixOps/anixops-net/actions/workflows/ci.yml/dispatches -X POST -f ref=main -f 'inputs[nightly]=true'`；`ci.yml` 没有 `schedule:`（GitHub 的 schedule 曾晚点 11–19 小时，macOS 跑进白天）。`nightly=true` 的 main 运行行为等同原来的 schedule 运行：完整矩阵含 macOS、允许保存缓存（各 `save-if`）、失败时开 `post-merge-failure` issue、已被验证的提交跳过后置 Apple job。运行名为 `CI nightly`（REST 接口不返回 dispatch 输入，`post-merge-issue.sh` 靠运行名识别夜间运行）。
- **夜间运行不重复验证。** 每天的夜间运行（`nightly=true`，只在 main 上生效；在别的分支上 `nightly` 不改变行为）构建所有平台（刷新缓存、检查 Apple 编译）；如果当天的提交已经有一个 main 上已完成且成功的 push 或 `workflow_dispatch` 运行，并且 `post-merge-jobs.txt` 列出的 job 都成功（`ci-nightly-verified.sh` 调 `require-post-merge.sh`），就把 `apple_post` 置为 false，只跳过合并后的 UI 层，Apple 编译仍然运行。
- **使用约定。** 已经有 PR 在跑同样检查的分支上不要手动触发 `ci.yml`；发布候选的 push 运行如果被更新的 push 顶掉（取消），在 main 上手动触发 `ci.yml`，通过后再打 tag。

`release.yml`（打包 Windows MSI 和 Linux 包，并在安装后的包上跑功能对等闸门，15–45 分钟）按同样的思路分层，不删任何检查，只改它们什么时候运行：

| 事件 | 运行内容 |
| --- | --- |
| `pull_request`（无 `ci:release` 标签） | 只跑 Release policy（含扣留策略、版本和 Android 策略校验）；打包和闸门跳过。其他标签的 `labeled` 事件不启动任何 job |
| `pull_request`（有 `ci:release` 标签） | 与分层之前完全一样：Release policy、第三方声明、Linux 和 Windows 打包及拉取请求模式的闸门。标签要在推送 commit 前加好，re-run 看不到后加的标签 |
| 推送到 main | Release policy 总是运行；改动了原先触发 PR 运行的那些路径时，再跑第三方声明、Linux 和 Windows 打包及闸门（拉取请求模式，对比推送前的提交）。只验证，不证明、不签名、不发布 |
| `schedule`（每天 04:43 UTC） | 与推送到 main 相同的完整打包和闸门（对比 head 的父提交） |
| tag 推送、`workflow_dispatch` | 与以前一样：CI 闸门、全部打包、强制模式的闸门、证明、发布；这是第 3 层，每个 tag 都要完整通过 |

main 的推送和每日运行失败时，`post-merge-issue` job 开（或更新）标签为 `release-validation-failure` 的 issue，点名自上一次成功且做过打包的运行以来合入的 PR（脚本 `.github/scripts/post-merge-issue.sh`，与 `ci.yml` 共用，各用各的标签）；之后全绿的运行评论并关闭它。


## 合并后失败的处理

- 夜间或发布验证运行里第 2 层的 job（Apple 编译和合并后检查）失败，`post-merge-issue` job 自动开一个标签为 `post-merge-failure` 的 issue（已有未关闭的则评论），点名自上一次这些 job 全绿的运行以来合入的 PR，规则是**当天修根因**：不重跑掩盖，不放宽断言、容差或超时。
- 之后这些 job 全绿的运行（含夜间运行）会在 issue 里评论并关闭它。
- 截图变化的确认仍然写在合入 PR 的描述里（`界面变化：` 行，见 `docs/ui-ux.md`）；合并后的比对读这个描述，未确认的变化照样失败。截图基线只从全绿的 main 运行升级（`post-merge-baseline` job）。

## 发布 tag 前的检查

- `release-tag.yml` 的第一个步骤调用 `.github/scripts/require-post-merge.sh`：目标提交上必须有一个已完成且成功的 `ci.yml` 运行，事件为 main 的 push 或 main 上的 `workflow_dispatch`（不接受 `merge_group`；夜间运行是 main 上的 `workflow_dispatch`，按同一规则：所有后置 job 都 `success` 才算，被“已验证”捷径跳过的不算），且 `.github/scripts/post-merge-jobs.txt` 列出的每个 job 都是 `success`；否则输出 `::error::` 并说明怎么补跑。
- 之后沿用原有的闸门：同一提交上的 CI 运行必须所有 job 都运行并成功（Apple 编译 job 也在其中），`release.yml` 的 CI 闸门同样要求。队列和普通 push 运行里 Apple job 是跳过的，所以不能单独作为发布依据。
- 只改文档的提交，push 运行里所有构建 job 都跳过；但发布候选提交（见下节）的 push 会跑完整矩阵，不需要再手动触发。

## 每日依赖公告检查

公告的发布与本仓库是否有 PR 无关，而 `ci.yml` 的 `rust-deps` 只在改到 Rust 的 PR 上运行。`dependency-advisories.yml` 由 GitHub `schedule` 每天在 main 上运行同一版本的 `cargo deny --locked check advisories`（Linux 托管 runner；晚几个小时无妨），也可手动触发。失败时开一条 `dependency-advisory` issue（已有则追加评论），不点名任何 PR，之后通过的运行评论并关闭它；公告内容只在运行日志里。它不是发布闸门。GitHub 会停用长期没有活动的公开仓库的 `schedule`，停用后需在 Actions 页面重新启用。

## PR 检查与发布候选

PR 的检查范围取两份差异的并集，一份是分支从共同祖先起的改动，另一份是测试用合并提交相对目标分支的改动。目标分支上其他人的提交不会单独触发本 PR 的平台测试。跨目录移动同时检查原路径和新路径。PR 不运行任何 Apple job：`apps/ios/`、`apps/macos/`、`docs/parity/` 的改动也一样，它们的编译、UI、截图和功能对等检查在当晚的运行里，失败会点名这个 PR（见上）。

每次运行只有一个名为 `CI summary` 的必需检查：PR 上由快速检查汇总，已选中的任务失败、取消、跳过或缺失都会阻止合并；合并队列和 push 上由 `CI summary` job 汇总，没有 Apple job 时照常通过。夜间、发布验证和发布候选 push 的 `CI summary` 要求 Apple 编译和合并后检查全部成功，只有全绿的 main 运行才能更新截图基线。

Xcode 始终执行原有的 `build-for-testing` 和产物检查。仅当本次运行有合并后检查时才打包测试产物。每个下游任务只下载同一运行中本平台的 Debug 目录及相应的 `.xctestrun`。发布构建不读取这些包。

**发布候选只验证一次。** 发布候选提交指改动了 `docs/release-notes/**`（或 `.github/release-platforms.json`）的提交；版本号文件（根 `Cargo.toml`、Windows 的 `Directory.Build.props` 和 `app.manifest`、`apps/ios/project.yml`、Android `build.gradle.kts` 的 `versionName`/`versionCode`）本来就不属于“只改文档”，改了就跑完整矩阵。Classify 步骤对 main 的 push 里含候选文件的提交，和 `workflow_dispatch` 一样跑完整矩阵（含 Apple 编译和合并后的 Apple job）。流程：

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
- **合并方式。** `release/*` 没有合并队列：所有检查全绿后直接 squash 合并，不使用 auto-merge 排队。`release/*` 的 PR 同样不跑 macOS；Apple 检查在该分支 push 之后运行。
- **CI 范围。** `ci.yml` 和 `release.yml` 对 `release/**` 的 push 与 main 的 push 做同样的验证（含合并后的 Apple UI 测试、截图比对和功能对等，包括截图基线 job；缓存仍只由 main 写入）。`post-merge-failure` 和 `release-validation-failure` 两个 issue job 仍只对 main 开 issue，release 分支上的失败由负责回补的线程直接修。
- **发布闸门接受哪些运行。** 版本 `vX.Y.Z[-pre]` 的目标提交必须是 `main` 或 `release/X.Y` 的祖先（只认 tag 自己的 MAJOR.MINOR，不认其他 release 分支）；同一提交上要有已完成且成功的 `ci.yml` 运行，事件为 push 或 `workflow_dispatch`，分支为 `main` 或 `release/X.Y`（或 main 的合并队列运行），且所有 job 都运行并成功、`CI summary` 成功。三处同步执行：`release-tag.yml`（`verify` 和 `tag` job）、`release.yml` 的 CI 闸门、`require-post-merge.sh`（合并后的 Apple job）。夜间运行（`nightly=true` 的手动运行）没有单独的规则：它与手动发布验证运行同一矩阵，所有 job 都运行并成功时按手动运行接受；因“该提交已被更早的运行验证”而跳过后置 Apple job 的夜间运行有 skipped job，被“所有 job 都运行并成功”这一条挡住，以那个更早的运行为依据。其余检查（版本号、`stable-core-pin.py`、发布说明、扣留平台策略、Android 策略、功能对等）一字不改；扣留平台和 Android 策略仍与保护分支 `main` 的策略合并取并集。
- **客户端与内核版本对应。** `stable-core-pin.py` 的映射：1.2 → 内核 0.4，1.3 → 0.5，1.4 → 0.6.0（1.4.1 起 0.6.1，1.4.2 起 0.6.2，1.4.3 起 0.6.3）。正式 tag（`v1.4.x`）固定映射对应的已发布内核正式版；预发布 tag（`v1.4.0-rc.N` 等）可以固定内核 `v0.6.0-rc.N`（内核 0.6 尚无正式版，所以 1.4 线允许预发布 tag 固定所需版本自己的预发布版），或固定内核正式版 `v0.6.0`。两种情况都要求对应内核 tag 已发布、非草稿、预发布标记正确，并指向 `Cargo.toml`、`Cargo.lock` 固定的提交。1.2、1.3 线的规则不变。
- **从哪里运行。** 打 tag 的 `release-tag.yml` 永远从 `main` 运行（`workflow_dispatch` 的 ref 必须是 main），`commit` 填 `release/1.3` 上要发布的提交的完整 SHA；tag 创建后 `release.yml` 在 tag 上运行，使用的是该提交里的 workflow，所以闸门的这些改动必须同时存在于 `release/1.3`（和 main 一样的内容）。
- **规则集。** `release/*` 的分支规则集（禁止删除、禁止强推、必须经 PR、必需检查 `CI summary`）由仓库管理员在 GitHub 设置，步骤见 `docs/manual-intervention.md`「release/* 分支规则集」。
