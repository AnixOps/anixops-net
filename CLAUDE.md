# Claude Instructions

本仓库的统一代理规范见 [AGENT.md](AGENT.md)。

控制 macOS 分钟（与 AGENT.md 一致）：

- `ci:apple` 标签在 PR 的 Apple 代码定稿后再加，它会让每次推送都重跑整个 Apple 层。
- 已经有 PR 在跑同样检查的分支上，不要对 `ci.yml` 做 `workflow_dispatch`。
- 发布候选的 push 运行如果被更新的 push 顶掉（取消），打 tag 前先在 main 上手动触发 `ci.yml`。
