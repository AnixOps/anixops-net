# 发布与 CI 策略

本文是 CI 分层和发布闸门的权威说明；其他文档（`docs/architecture/` 下的 iOS 设计文档）引用本文的“签名、产物矩阵和回滚门禁”时，以本文和 `release.yml` 为准。

## 三层 CI

| 层 | 何时运行 | 是否阻塞 | 内容 |
| --- | --- | --- | --- |
| 1. 快速检查 | PR、合并队列、main 的 push、schedule、手动 | `CI summary` 必需（PR 和队列里阻塞合入） | 各平台编译和单元测试：Rust、Swift 包、Windows 原生、Linux 原生、Android 原生和模拟器冒烟、iOS 运行时、“iOS and macOS Xcode build”、“iOS and macOS Release compile”（Apple 的这几个在合并队列和 main 上阻塞；普通 PR 不占 macOS，记为 deferred to merge queue，加 `ci:apple` 标签才在 PR 上跑）；界面规则、`ui_lint`、规则覆盖、UI self-check、第三方声明 |
| 2. 合并后 | main 的 push、每天的 `schedule`、`workflow_dispatch`；PR 加 `ci:apple` 标签时也在 PR 上跑（不必需） | 在 main 上 `CI summary` 必需；PR 和队列里记为 post-merge | “macOS UI tests and accessibility audit”（分片）、“iOS UI tests (entry)”、macOS 颜色对比度、“macOS screenshots and comparison with main”、iOS 截图分片和合并 job “iOS screenshots” |
| 3. 发布 tag | 每个 tag（rc 和正式） | `release-tag.yml` 失败即不打 tag | 第 2 层的 job 在目标提交上全部 `success` |

预期：合并队列的关键路径是 iOS 运行时（约 6.6 分钟）加 Xcode build（约 7.7 分钟），共约 15 分钟，Windows 原生约 12.8 分钟；此前把 Apple UI 测试和截图放在队列里，实测约 41 分钟。

## 合并后失败的处理

- main 上第 2 层的 job 失败，`post-merge-issue` job 自动开一个标签为 `post-merge-failure` 的 issue（已有未关闭的则评论），点名自上一次这些 job 全绿以来合入的 PR，规则是**当天修根因**：不重跑掩盖，不放宽断言、容差或超时。
- 之后 main 上这些 job 全绿的运行会在 issue 里评论并关闭它。
- 截图变化的确认仍然写在合入 PR 的描述里（`界面变化：` 行，见 `docs/ui-ux.md`）；合并后的比对读这个描述，未确认的变化照样失败。截图基线只从全绿的 main 运行升级（`post-merge-baseline` job）。

## 发布 tag 前的检查

- `release-tag.yml` 的第一个步骤调用 `.github/scripts/require-post-merge.sh`：目标提交上必须有一个已完成且成功的 `ci.yml` 运行，事件为 main 的 push 或 main 上的 `workflow_dispatch`（不接受 `schedule` 和 `merge_group`），且 `.github/scripts/post-merge-jobs.txt` 列出的每个 job 都是 `success`；否则输出 `::error::` 并说明怎么补跑。
- 之后沿用原有的闸门：同一提交上的 CI 运行必须所有 job 都运行并成功，`release.yml` 的 CI 闸门同样要求。队列运行里合并后的 Apple job 是跳过的，所以不能单独作为发布依据。
- 只改文档的提交，push 运行里所有构建 job 都跳过；先在 main 上手动触发一次完整的 `ci.yml`，再打 tag。
