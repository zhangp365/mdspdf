# npm 发布配置与认证排查

`.github/workflows/ci.yml` 在 GitHub Release 发布后，通过 `publish_npm` 任务依次暂存四个平台包，最后暂存 `@mdspdf/cli`。任务运行于 GitHub 托管 runner，使用 `npm-release` 环境并授予 `id-token: write`，默认执行 `npm stage publish --provenance`。

## 推荐：配置 OIDC Trusted Publisher

在以下每个 npm 包的 Settings → Trusted publishing 中添加 GitHub Actions 连接。每个包都需要单独配置：

- `@mdspdf/cli-win32-x64`
- `@mdspdf/cli-linux-x64-gnu`
- `@mdspdf/cli-linux-arm64-gnu`
- `@mdspdf/cli-darwin-arm64`
- `@mdspdf/cli`

配置值必须与当前工作流完全一致，区分大小写：

| 字段 | 值 |
| --- | --- |
| Organization or user | `zhangp365` |
| Repository | `mdspdf` |
| Workflow filename | `ci.yml`（只填文件名） |
| Environment name | `npm-release` |
| Allowed actions | 允许 `npm stage publish` |

发布任务曾使用 `publish-npm.yml`，现已合并到 `ci.yml`。如果 npm 端仍绑定旧文件名，需删除旧连接并按上表重新创建；仅修改 GitHub 端权限不能修复这个不匹配。

新建连接后须在 npm 规定的有效期内完成首次成功发布；当前为 2 天。未验证而过期的连接需要重新创建。详见 [npm Trusted publishing 文档](https://docs.npmjs.com/trusted-publishers/)。

## 手动运行 NPM 暂存

在 GitHub Actions → **CI** → **Run workflow** 中，选择包含本次修复的分支：

1. 勾选 `publish_npm_only`。
2. 在 `npm_release_tag` 填写已发布的 GitHub Release 标签，例如 `v0.9.7`；留空则选择最新正式 Release。预发布版本请显式指定标签。
3. 点击 **Run workflow**。

该模式跳过版本检查、四平台构建和 GitHub Release 创建，只下载已有 Release 的归档、校验 SHA-256、打包并暂存到 npm。`publish_release`、`draft`、`prerelease` 在该模式下不生效；草稿 Release 会被脚本拒绝。稳定版默认使用 `latest`，预发布版默认使用 `next`。

手动入口仍位于 `ci.yml`，使用同一个 `npm-release` 环境和 OIDC 权限，npm 端无需配置另一个工作流。

## 修复后重试

若 npm 显示 **Status: Expired**，先删除该连接并按上表重新创建，再尽快使用手动入口暂存。重跑 CI 无法续期 npm 端连接。若只修改 npm 端连接，也可在原 CI 运行中重试失败的 NPM 任务。旧运行不会采用新工作流或脚本代码。脚本会跳过已正式发布的相同版本。

任务成功表示已暂存。维护者仍需在 npmjs.com 使用 2FA 批准：先批准四个平台包，最后批准 `@mdspdf/cli`。

`ENEEDAUTH` 表示此次操作没有取得可用认证，日志中的 2FA 政策提示本身不是失败原因。按上面的 OIDC 配置修复即可；CI 中无需运行交互式 `npm login`。`npm whoami` 不能用于检查 OIDC 发布权限。
