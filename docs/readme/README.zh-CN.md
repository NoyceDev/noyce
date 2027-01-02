<!-- 翻译自 2027-01-01 的 README.md(v2.7.0)。英文 README 是准确来源。 -->

<h1 align="center"><img src="media/logo.svg" alt="Noyce logo" width="56" align="absmiddle"> Noyce</h1>

<p align="center"><a href="https://noyce.dev"><picture><source srcset="media/hero.webp" type="image/webp"><img src="media/hero.poster.jpg" alt="一个智能体到了额度上限,下一个接着干。在 Noyce 里,通知提示 Claude Code 快用完了,并提供 Switch to Codex;按一下,同一个对话就由 Codex 继续" width="960"></picture></a></p>

<p align="center"><b><a href="https://github.com/NoyceDev/noyce/releases/latest">下载</a></b> &middot; <b><a href="https://noyce.dev/demo">试用演示</a></b> &middot; <a href="https://noyce.dev">网站</a> &middot; <a href="https://noyce.dev/docs">文档</a> &middot; <a href="https://noyce.dev/changelog">更新日志</a> &middot; <a href="https://discord.gg/PbGx9hz766">Discord</a></p>

<p align="center">
  <a href="https://github.com/NoyceDev/noyce/releases/latest"><img src="https://img.shields.io/github/v/release/NoyceDev/noyce?color=8CB518" alt="Latest release"></a>
  <a href="https://github.com/NoyceDev/noyce/releases"><img src="https://img.shields.io/github/downloads/NoyceDev/noyce/total?color=8CB518" alt="Downloads"></a>
  <a href="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml"><img src="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="https://discord.gg/PbGx9hz766"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Join the Noyce Discord"></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-444" alt="Platforms: Windows, macOS, Linux, Android">
</p>

<p align="center"><sub><a href="https://github.com/NoyceDev/noyce/blob/main/README.md">English</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.zh-CN.md">简体中文</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ja.md">日本語</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.es.md">Español</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.pt-BR.md">Português (Brasil)</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ko.md">한국어</a></sub></p>

Noyce, the open-source Agentic Development Environment(开源智能体开发环境)是一款免费的桌面应用,用来运行你已经在用的编程智能体:Claude Code、Codex、Antigravity、OpenCode 以及任何其他命令行智能体。

## 一个智能体用完了,另一个接着干

Noyce 会留意各个智能体的额度。Claude Code 快用完时,按一下就能把对话转给 Codex,连同未完成的事项、已做的决定和改动过的文件。不用复制,也不用重新解释。

<p align="center"><img src="media/handoff.png" alt="同一个对话,现在由 Codex 继续:它接手了任务、两个改动过的文件和剩下的工作,正在写缺少的测试" width="960"></p>

## 智能体并排运行

给每个智能体一个自己的 Git worktree,也就是位于独立分支上的一份代码副本,这样它们就不会编辑同一批文件。

<p align="center"><img src="media/side-by-side.png" alt="Noyce 里并排的三个对话:Claude Code 在做结账流程,Codex 在查一个不稳定的测试,Antigravity 在整理部署流水线" width="960"></p>

## 在对话旁边审阅差异

可以评论的差异、Git 和拉取请求就在对话旁边。在某一行上写评论,然后发给智能体。

<p align="center"><picture><source srcset="media/diff.webp" type="image/webp"><img src="media/diff.poster.jpg" alt="Noyce 里一个改动过的文件:在第 16 行添加评论,然后发给智能体" width="960"></picture></p>

## 认识 Jake

像给朋友发消息一样,从电脑或手机给 Jake 发消息。他接下工作,让你的智能体去做,做好了就告诉你。

> 让 Codex 检查一下计划,然后让 Antigravity 在 Mac mini 上做出来。

- **他接工单。** 来自 Linear、GitHub、GitLab 或 Jira,或者只凭你的一句话。智能体、模型和电脑可以由你指定,也可以交给他。
- **你不在时他也在干活。** 设好一次规则,他就会自己开始处理符合条件的工单。遇到卡住的地方,他会停下来告诉你原因。
- **小事他也管。** 提醒、计时器和清单;连接之后,还有你的日历和邮件。
- **他不额外收费。** 他用你已有的智能体思考,他的工作计入那个智能体的额度。你的电脑中要有一台开着。

[进一步了解 Jake](https://noyce.dev/jake)

## 没有你的同意,什么都不会发出去

Jake 在推送、合并、删除、评论或发送之前都会先问你,你能看到将要发出的全部内容。你可以逐项放心地把某一类操作交给他。邮件每次都会问。

## 所有智能体,所有电脑

- **有电脑的地方都行。** 这台电脑、WSL,或任何你能通过 SSH 连接的机器。
- **用手机也行。** 通过端到端加密的连接查看进展、回答问题和审批。

[Noyce 的全部功能](../FEATURES.md)(英文),每一部分都有短片。

## 下载

最后核实:2026-12-31 (v2.7.0)

| 平台 | 获取 Noyce |
| :--- | :--- |
| **macOS、Linux** (无警告提示) | `curl -fsSL https://noyce.dev/downloads/install.sh \| bash`,然后运行 `noyce console` 在浏览器中打开 Noyce |
| **任意平台** (无警告提示) | `npm install -g @noycedev/cli`,然后运行 `noyce console` |
| **Homebrew** (macOS, Linux) | `brew install noycedev/noyce/noyce`,然后运行 `noyce console` |
| **Scoop** (Windows 桌面应用) | `scoop bucket add noyce https://github.com/NoyceDev/scoop-noyce`,然后运行 `scoop install noyce` |
| **Windows** | [Noyce-Setup.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup.exe) (x64), [Noyce-Setup-arm64.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup-arm64.exe) (Windows on ARM,为 ARM64 原生构建);按用户安装,无需管理员权限,可自动更新 |
| **macOS 桌面应用** | `Noyce-<version>-arm64.dmg` (Apple 芯片), `Noyce-<version>-x64.dmg` (Intel), 见 [下载页面](https://noyce.dev/downloads) |
| **Linux 桌面应用** | `noyce-desktop_<version>_amd64.deb`, `Noyce-linux-x64-<version>.zip`, 见 [下载页面](https://noyce.dev/downloads) |
| **Android** | `noyce-android-<version>.apk` (需要 Android 8 或更高版本,浏览器提示时请允许安装) |
| **CLI 压缩包** | 发布页上的 CLI 压缩包和 `SHA256SUMS` |

每个文件及其 SHA-256 校验值都列在 [noyce.dev/downloads](https://noyce.dev/downloads).

桌面安装程序没有使用 Apple 或 Microsoft 的证书签名。每个版本都在公开的 CI 中由带标签的源代码构建,并公布校验值;安装脚本和 npm 不会出现警告。第一次打开下载的安装程序时,macOS 或 Windows 会要求你确认一次;[首次打开 Noyce](https://noyce.dev/docs/install-unsigned) 说明了做法,以及如何先检查文件。

<details>
<summary>静默安装、校验值和 WSL</summary>

```powershell
# Windows (PowerShell)
irm https://noyce.dev/downloads/install.ps1 | iex

# 静默安装(Windows on ARM 上的 Noyce-Setup-arm64.exe 使用相同参数)
Noyce-Setup.exe /VERYSILENT /TASKS="desktopicon,addtopath"
```

Windows 安装程序没有 Authenticode 签名,SmartScreen 可能会提示警告。如果出现警告,请选择 More info,再选择 Run anyway。macOS 应用未经过公证,macOS 可能会说 Noyce 已损坏或无法验证:请在“系统设置 > 隐私与安全性”中允许,或运行 `xattr -dr com.apple.quarantine /Applications/Noyce.app`。完整步骤见 [首次打开 Noyce](https://noyce.dev/docs/install-unsigned)。桌面应用在 Windows(x64 和 ARM64)、macOS 和 Linux 上都会自动更新。Windows on ARM 桌面应用(Noyce-Setup-arm64.exe)为 ARM64 原生构建,无需 x64 模拟即可运行。在 Windows 上,Noyce 会读取正在运行的 WSL 发行版,并在其中启动智能体。更新或重新安装时,你的数据仍保留在 `~/.noyce`。

</details>

## 快速开始

1. 自行安装并登录至少一个智能体命令行,例如 `claude`、`codex`、`agy` 或 `opencode`。
2. 从桌面应用启动 Noyce,或运行 `noyce console` 在浏览器中打开。本地守护进程只绑定 `127.0.0.1`。
3. 选择项目文件夹或代码仓库以及智能体,在工作区终端里完成首次运行的提示,然后开始对话。
4. 运行 `noyce doctor`,检查已发现的命令行、日志文件夹和所有对外连接。

Noyce 还很新,变化很快。如果遇到问题,请[提交 issue](https://github.com/NoyceDev/noyce/issues/new/choose),或在 [Discord](https://discord.gg/PbGx9hz766) 告诉我们。

## 支持的智能体

Noyce 运行你已安装的官方命令行。每个智能体能做什么,取决于命令行版本、你的登录状态和服务商套餐。

<p align="center"><b>Claude Code</b> &middot; <b>Codex</b> &middot; <b>Antigravity</b> &middot; <b>OpenCode</b> &middot; PATH 中的任何命令行智能体</p>

| 智能体 | 会话、用量、额度 | 启动与恢复 | 远程审批 | 作为交接目标 | 建议你的下一条消息 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Claude Code** | 是 | 是 | 是 | 是 | 是,显示在消息框中 |
| **Codex** | 是 | 是 | 需手动开启协议模式 | 是 | 智能体不提供 |
| **Antigravity** | 是 | 是 | 需手动开启协议模式 | 是 | 智能体不提供 |
| **OpenCode** | 日志适配器 | 启动器 | 未覆盖 | 未覆盖 | 未覆盖 |
| **其他命令行** | 否 | 终端智能体,在自己的工作树中运行 | 否 | 否 | 否 |

审批取决于服务商开放了什么。观察到某个智能体并不能证明它支持托管控制、完整历史、模型切换或额度覆盖,请用你自己的命令行版本测试。

## 从设计上保护隐私

- **在你的电脑上运行。** 开始使用不需要账号。本地服务器只绑定 `127.0.0.1`,你的数据留在 `~/.noyce`。
- **没有遥测。** 没有统计分析,也不会自动上报。`noyce doctor --network` 会列出 Noyce 可能建立的每一个连接。
- **登录信息仍归你所有。** 这些智能体都是由你自己登录的官方命令行。只有当你保存长期 Claude 令牌或开启登录同步时,Noyce 才会保存登录信息。
- **绝不自行提升权限。** 是否跳过智能体的权限询问,由你按项目决定;定时任务、机器人或 Jake 都不会替你开启。
- **远程访问采用端到端加密。** 中继无法读取内容。它尚未经过独立的安全审查。

更多内容见[平台支持](../PLATFORMS.md)和[远程访问威胁模型](../remote-threat-model.md)(均为英文)。

## 参与贡献

问题和想法请发到 [Discussions](https://github.com/NoyceDev/noyce/discussions),错误和需求请发到 [Issues](https://github.com/NoyceDev/noyce/issues/new/choose),也有[适合入门的任务](https://github.com/NoyceDev/noyce/contribute)。提交拉取请求之前,请阅读 [docs/CONTRIBUTING.md](../CONTRIBUTING.md)(需要 DCO 签名)、[SECURITY.md](../../SECURITY.md) 和 [CODE_OF_CONDUCT.md](../../CODE_OF_CONDUCT.md)。核心是 `crates/` 下的 Rust,应用是 `web/` 和 `apps/desktop/` 下的 TypeScript。[AGENTS.md](../../AGENTS.md) 里有整体结构。

## 许可证

Noyce 采用 [Apache License 2.0](../../LICENSE) 许可。名称和标志适用 [TRADEMARKS.md](../../TRADEMARKS.md)。
