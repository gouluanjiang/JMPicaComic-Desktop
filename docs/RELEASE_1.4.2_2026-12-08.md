# JMPicaComic-Desktop 1.4.2 发行记录

状态：2026-12-08（UTC 12:52 公开）。1.4.2 已公开并设为最新版本。本记录写成时，维护者本机还没有做软件内更新。公开发行包不含私人资料、漫画或音频。

## 源码与发行身份

- 发版 PR [#75](https://github.com/gouluanjiang/JMPicaComic-Desktop/pull/75) 已合并。这一版收录 1.4.1 之后的 PR #71—#75：1.4.1 发行记录（#71）、文档整理（#72、#73）、发现页测试等待方式（#74），以及下载记账性能与下载记录容量（#75：检查点单独成文件、校验数据移到内容寻址的证明文件、下载记录升级到第 3 版、正式版 thin LTO）。
- 发版 PR 头：`182d25cdd3881eadf277045214e1d0f35aff43d7`。
- main 合并提交、构建 checkout 与 `v1.4.2` 标签：`eb252a5729f54095db841588a1aec43095109794`，源码树 `a627d4dcd7c264aa8c9ca83281c26d66a527196c`。这一版直接用 main 合并提交上的 CI 构建发行，manifest 中 `sourceRevision` 和 `checkoutRevision` 都是这个提交。

安装名 `MangaMonitor Dev`、应用标识 `com.mangamonitor.workbench.preview`、程序文件名、数据目录和凭据命名空间都没有变。

## CI 与产物核验

| 检查 | main 合并提交 CI | 结果 |
| --- | --- | --- |
| Rust 基线 | [47996001049](https://github.com/gouluanjiang/JMPicaComic-Desktop/actions/runs/47996001049) | 第 1 次运行通过 |
| 前端逻辑／浏览器 | [47996001093](https://github.com/gouluanjiang/JMPicaComic-Desktop/actions/runs/47996001093) | 第 1 次运行通过 |
| Windows 原生／安装 | [47996001052](https://github.com/gouluanjiang/JMPicaComic-Desktop/actions/runs/47996001052) | 第 1 次运行通过：原生构建、NSIS、安装后 WebView、重启、同版本重装、卸载后数据保留、再安装 |

发版分支上的 CI 见 PR #75：Rust 基线 [47989741084](https://github.com/gouluanjiang/JMPicaComic-Desktop/actions/runs/47989741084)（`daa35be`）、Windows 原生／安装 [47987828476](https://github.com/gouluanjiang/JMPicaComic-Desktop/actions/runs/47987828476)（`b03b86f`）通过。

发行使用 Windows CI 的 artifact `16142155055`。核对结果：

- 下载的原始 ZIP 摘要与 CI 记录一致（`cd7732b9…4545`）。
- manifest 中全部 8 个文件的 SHA-256 和字节数一致。
- 包内版本说明与 `docs/RELEASE_NOTES_1.4.2.md` 一致。
- manifest、`package.json`、`tauri.conf.json`、`Cargo.toml` 的版本都是 1.4.2。

草稿中上传后的文件摘要与本地逐个一致，经维护者确认后公开。公开后以匿名方式重新下载全部 5 个文件，摘要一致，`SHA256SUMS.txt` 自检通过。`releases/latest/download/latest.json` 与发行页的 `latest.json` 相同，版本为 1.4.2。

## 公开发行资产

[正式发行页](https://github.com/gouluanjiang/JMPicaComic-Desktop/releases/tag/v1.4.2)，发行 ID `473505518`，非预发行，已设为最新版本，原有发行版本保留。

| 文件 | SHA-256 |
| --- | --- |
| `JMPicaComic-Desktop-1.4.2-windows-x64.zip` | `cd7732b9d56575907c423e6a728ddb5ed245820276abf5e6c370124186774545` |
| `MangaMonitor.Dev_1.4.2_x64-setup.exe` | `28682314094fbc97b7152503d0a5af9d64d3451057bbe4fa1baf6c712fc0b3b7` |
| `manifest.json` | `a67ee1dba5a709b28825476c07f72a1c13ffee585ddd10a68008a2f788b3a26d` |
| `latest.json` | `d91741de870977c6e3e010a82225c9bb97968d76e7d0658bf9a825cc2e2a3e82` |
| `SHA256SUMS.txt` | `89131e7d471e2daa50ed6f1b7c4772c110d9aaf6bc8e38fc4dbbd52c3fe400bb` |

CI 记录的安装后主程序：`e565c182655d62e44ed2ffbce0be153fd5dcb674f435cf9cbcb5c4fd170b8249`（构建出的主程序为 `955891af…4cf8`，差别只在允许的安装类型标记）。许可资源和文档的哈希见公开的 manifest。

按 [UPDATER_RELEASE.md](UPDATER_RELEASE.md) 发布：

- 安装包在仓库外用更新密钥签名。签名不改变安装包，签名前后摘要都是 `28682314…b3b7`。签名里的文件名是 `MangaMonitor.Dev_1.4.2_x64-setup.exe`。
- 在 Windows PowerShell 5.1 中，签名命令里的空密码参数 `-p ""` 会被丢掉，签名命令报参数错误退出，没有生成签名。改为经 `cmd /c` 原样执行文档中的命令后签名成功。
- `latest.json` 由 `scripts/write-update-manifest.mjs` 生成，更新说明为完整的 1.4.2 版本说明。维护者本机 `core.autocrlf=true`，所以这一版 `latest.json` 的说明文字是 CRLF 换行，1.4.1 是 LF。内容与版本说明一致，签名和版本校验不受影响。

## 下载记录格式

1.4.2 把下载记录（`downloads.json`）升级到第 3 版，各任务的校验数据移到 `download-proof-<sha256>.json`。转换后的下载记录，1.4.1 及更早的版本无法读取：它们会报数据版本不受支持，不会改动文件。版本说明的“升级”一节已写明，需要回退时应在升级前备份数据目录。

## 验证边界与后续

- 性能数字来自合成测试（见 PR #75 和版本说明），没有在维护者真实数据上测量。没有发起真实来源请求或下载。
- 软件内从 1.4.1 更新到 1.4.2 还没有实际做过。用户更新后可以对照上面的安装后主程序哈希核对。
- 安装向导的界面没有测试，没有逐一测试从每个旧版本手动升级。
- JM 图片域名仍然只有一个。Windows 安装包没有代码签名。云端自动监控没有启用，`production_enabled=false` 不变。
- 后续路线见[当前交接](DEVELOPMENT_HANDOFF.md)。

本记录之后的提交只补记交付事实，不重新构建、不覆盖已公开的文件，也不移动发行标签。
