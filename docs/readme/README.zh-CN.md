<!-- 翻译自 README.md,对应提交 d392770b。英文 README 是准确来源。 -->

<h1 align="center"><img src="media/logo.svg" alt="Noyce logo" width="56" align="absmiddle"> Noyce</h1>

<h2 align="center">并排运行 Claude Code、Codex、Antigravity、OpenCode 和任何命令行智能体。</h2>

<p align="center"><b><a href="https://github.com/NoyceDev/noyce/releases/latest">下载</a></b> &middot; <a href="https://noyce.dev">官网</a> &middot; <a href="https://noyce.dev/docs">文档</a> &middot; <a href="https://noyce.dev/changelog">更新日志</a> &middot; <a href="https://discord.gg/PbGx9hz766">Discord</a></p>

<p align="center">
  <a href="https://github.com/NoyceDev/noyce/releases/latest"><img src="https://img.shields.io/github/v/release/NoyceDev/noyce?color=8CB518" alt="Latest release"></a>
  <a href="https://github.com/NoyceDev/noyce/releases"><img src="https://img.shields.io/github/downloads/NoyceDev/noyce/total?color=8CB518" alt="Downloads"></a>
  <a href="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml"><img src="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="https://discord.gg/PbGx9hz766"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Join the Noyce Discord"></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-444" alt="Platforms: Windows, macOS, Linux, Android">
</p>

<p align="center"><sub><a href="https://github.com/NoyceDev/noyce/blob/main/README.md">English</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.zh-CN.md">简体中文</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ja.md">日本語</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.es.md">Español</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.pt-BR.md">Português (Brasil)</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ko.md">한국어</a></sub></p>

<p align="center"><a href="https://github.com/NoyceDev/noyce/releases/latest"><picture><source srcset="media/parallel.webp" type="image/webp"><img src="media/parallel.poster.jpg" alt="Claude Code、Codex 和 Antigravity 的聊天在同一窗口中并排运行，随后 Claude Code 接近上限，一键把任务交给 Codex" width="960"></picture></a></p>

## Noyce 是什么

Noyce, the open-source Agentic Development Environment(开源的智能体开发环境),是一款桌面应用,用来运行你已经在用的 AI 编码智能体:Claude Code、Codex、Antigravity、OpenCode 以及任何其他命令行智能体。每个智能体都有自己的 Git 工作树、分支和终端。你可以审查差异、创建拉取请求,还能在手机上继续操作。它运行在你自己的电脑上,智能体也可以通过 SSH 在你自己的其他机器上运行。无需账号即可开始,也没有遥测。编码由智能体及其服务商使用你自己的服务商登录完成;只有在你保存 Claude 长期令牌或开启登录同步时,Noyce 才会保存或替换这些登录信息。

**状态：** Noyce 还很新，变化很快。如果遇到问题，请[提交 issue](https://github.com/NoyceDev/noyce/issues/new/choose) 或在 [Discord](https://discord.gg/PbGx9hz766) 告诉我们。

## 为什么选择 Noyce

- **每个智能体一个工作树。** 多个智能体并行工作,不会修改同一份检出。
- **你的机器。** 在这台电脑、WSL 或 SSH 机器上运行智能体,每台机器都有完整的终端。
- **集中审查。** 带行评论的差异、Git 面板和拉取请求审查都在对话旁边。
- **额度与交接。** 查看每个智能体的用量和额度,某个智能体额度用完时,用一份列出未完成事项、决定和改动的摘要让另一个智能体接手任务。
- **可以发消息的助手 Jake。** 告诉他你需要什么,他会让你的智能体去做。在你同意之前,什么都不会发出去。
- **在真机上测试。** 智能体在对话旁的 Device 窗格中操作 Android 手机或 iOS 模拟器,每一次点按你都看得到。
- **手机遥控。** 通过端到端加密连接,在手机或浏览器上查看对话、回应审批并使用终端。
- **本地运行,无遥测。** 服务只绑定 `127.0.0.1`,`noyce doctor --network` 会列出 Noyce 可能建立的每一个连接。

## 下载

最后核实: 2026-12-24 (v2.5.0)

| 平台 | 获取 Noyce |
| :--- | :--- |
| **macOS、Linux** (无警告提示) | `curl -fsSL https://noyce.dev/downloads/install.sh \| bash`,然后运行 `noyce console` 在浏览器中打开 Noyce |
| **任意平台** (无警告提示) | `npm install -g @noycedev/cli`,然后运行 `noyce console` |
| **Homebrew** (macOS, Linux) | `brew install noycedev/noyce/noyce`,然后运行 `noyce console` |
| **Scoop** (Windows 桌面应用) | `scoop bucket add noyce https://github.com/NoyceDev/scoop-noyce`,然后运行 `scoop install noyce` |
| **Windows** | [Noyce-Setup.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup.exe) (x64), [Noyce-Setup-arm64.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup-arm64.exe) (Windows on ARM,为 ARM64 原生构建);按用户安装,无需管理员权限,可自动更新 |
| **macOS 桌面应用** | `Noyce-<version>-arm64.dmg` (Apple 芯片), `Noyce-<version>-x64.dmg` (Intel), 见 [最新发布版本](https://noyce.dev/downloads) |
| **Linux 桌面应用** | `noyce-desktop_<version>_amd64.deb`, `Noyce-linux-x64-<version>.zip`, 见 [最新发布版本](https://noyce.dev/downloads) |
| **Android** | `noyce-android-<version>.apk` (需要 Android 8 或更高版本,浏览器提示时请允许安装) |
| **CLI 压缩包** | 发布页上的 CLI 压缩包和 `SHA256SUMS` |

每个文件及其 SHA-256 校验值都列在 [noyce.dev/downloads](https://noyce.dev/downloads).

<details>
<summary>静默安装、校验值和 WSL</summary>

```powershell
# Windows (PowerShell)
irm https://noyce.dev/downloads/install.ps1 | iex

# 静默安装(Windows on ARM 上的 Noyce-Setup-arm64.exe 使用相同参数)
Noyce-Setup.exe /VERYSILENT /TASKS="desktopicon,addtopath"
```

Windows 安装程序没有 Authenticode 签名,SmartScreen 可能会提示警告。macOS 应用未经过公证,Gatekeeper 可能要求你确认。桌面应用在 Windows(x64 和 ARM64)、macOS 和 Linux 上都会自动更新。Windows on ARM 桌面应用(Noyce-Setup-arm64.exe)为 ARM64 原生构建,无需 x64 模拟即可运行。在 Windows 上,Noyce 会读取正在运行的 WSL 发行版,并在其中启动智能体。更新或重新安装时,你的数据仍保留在 `~/.noyce`。 [noyce.dev/docs/install-unsigned](https://noyce.dev/docs/install-unsigned)

</details>

## 快速开始

1. 自行安装并登录至少一个智能体命令行,例如 `claude`、`codex`、`agy` 或 `opencode`。
2. 从桌面应用启动 Noyce,或运行 `noyce console` 在浏览器中打开。本地守护进程只绑定 `127.0.0.1`。
3. 选择项目文件夹或代码仓库以及智能体,在工作区终端里完成首次运行的提示,然后开始对话。
4. 运行 `noyce doctor`,检查已发现的命令行、日志文件夹和所有对外连接。

## Jake

Jake 是 Noyce 里的助手。你可以在电脑、手机上,或通过你自己的机器人在 Slack 或 Discord 里,用平常的话给他发消息。

- **工作。** 把 Linear、GitHub、GitLab 或 Jira 的工单、一次评审或一个关于代码的问题交给他。你可以指定智能体、模型和电脑,也可以让他决定。点一下就能打开他开启的对话。
- **多个智能体,多台电脑。** 一条消息就够:“让 Codex 检查计划,然后让 Antigravity 在 Mac mini 上实现。”各步骤按顺序进行,代码随之传过去,不推送也不合并,一条消息就能看到谁在哪里做什么。
- **日常事务。** 提醒、计时器、清单,以及连接之后的日历和邮件。
- **你不在的时候。** 只有符合你设定的规则时,他才会自己开始处理工单。遇到困难时,他会停下来并告诉你原因。
- **由你同意。** 推送、合并、删除、评论或发送之前,他都会先问你。你可以放行某一类操作;邮件每次都会询问。

他用你已有的智能体来思考,所以不需要额外订阅,他的工作会计入该智能体的额度。你的电脑中至少要有一台开着。

## 实际效果

下面每一段演示都是真实应用在虚构演示数据上运行的画面。

<table>
<tr>
<td width="40%" valign="top">

<h3>额度与自动切换</h3>

Claude Code 的额度快用完了。按一下,对话就会转到 Codex:短对话完整转过去,长对话则带着一份列出未完成事项、决定、改动和失败项的摘要。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/limits.webp" type="image/webp"><img src="media/limits.poster.jpg" alt="在额度提示上按下 Switch to Codex,对话随后由 Codex 继续" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Device 窗格</h3>

让智能体在真机上测试。通过 USB 或 Wi-Fi 连接的 Android 手机、模拟器,或 Mac 上的 iOS 模拟器,其屏幕会实时显示在对话旁边。智能体通过 `noyce_device` 工具读取界面布局、点按、输入,并检查日志和崩溃。它只安装和启动你绑定的应用,你随时可以让它停下。

<a href="https://noyce.dev/docs/devices-and-targets">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/devices.webp" type="image/webp"><img src="media/devices.poster.jpg" alt="智能体在 Device 窗格中的 Android 手机上点按一个演示应用" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>SSH 机器上的智能体</h3>

添加一台你通过 SSH 访问的机器,Noyce 会检查那里安装了哪些智能体、是否已登录。你可以在那台机器上打开完整的终端,或一键在那里运行安装或登录命令。它的对话会以机器命名,例如 "Codex on build-box"。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/machines.webp" type="image/webp"><img src="media/machines.poster.jpg" alt="设置中的 Machines 页面:一台 SSH 机器及其智能体,在其上打开的终端,以及 Run in terminal 输入 Codex 登录命令" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>从代码仓库开始</h3>

从 GitHub、GitLab 或 Bitbucket 选择一个仓库,或粘贴克隆地址。Noyce 会克隆它,创建对话的工作树,并在智能体启动前询问你对这个项目的信任程度。在 SSH 机器上也可以:克隆会放在那台机器上,本机的登录只用于这次克隆,不会保存在那台机器上。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/repository.webp" type="image/webp"><img src="media/repository.poster.jpg" alt="为新对话选择一个 GitHub 仓库,接着是克隆步骤,以及智能体启动前的项目信任问题" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>工作者</h3>

把任务的一部分交给其他智能体。每个工作者在自己的工作树中运行,前一批完成后 Noyce 会启动下一批。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/workers.webp" type="image/webp"><img src="media/workers.poster.jpg" alt="工作者面板和用于把任务分给其他智能体的 New plan 按钮" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>审查差异</h3>

打开已修改的文件,在某一行写评论,再把审查发给智能体。评论会一直锚定在对应的行上。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/review.webp" type="image/webp"><img src="media/review.poster.jpg" alt="在差异的某一行添加审查评论并发送给智能体" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>拉取请求</h3>

无需离开 Noyce,就能查看拉取请求的状态、检查和审查讨论,并把失败的检查发给智能体。支持 GitHub、GitLab 和 Bitbucket。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/pr.webp" type="image/webp"><img src="media/pr.poster.jpg" alt="一个拉取请求,包含讨论、已修改文件和一个失败的检查" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>手机遥控</h3>

你的电脑在线时,可以通过端到端加密中继,在手机或任何浏览器上打开同一个工作区。对话、审批和终端在那里都能用。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/phone.webp" type="image/webp"><img src="media/phone.poster.jpg" alt="手机上的 Noyce 工作区:打开一个对话,并在额度提示上按下 Switch to Codex" width="100%"></picture>

</td>
</tr>
</table>

<details>
<summary><b>更多功能</b></summary>

<table>
<tr>
<td width="40%" valign="top">

<h3>工作区、编辑器与终端</h3>

把面板排成网格,用 Quick Open 跳到任意文件,在 Monaco 里编辑,并在对话旁边的工作区终端里运行命令。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/workspace.webp" type="image/webp"><img src="media/workspace.poster.jpg" alt="用 Quick Open 把文件打开到编辑器里,下方是工作区终端" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Git 面板</h3>

无需离开 Noyce,就能暂存更改、写提交说明并提交。分支、暂存栈和最近提交都在同一个面板里。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/git.webp" type="image/webp"><img src="media/git.poster.jpg" alt="在 Git 面板里暂存一个已修改的文件,并带说明提交" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>智能体图</h3>

用图的形式查看回合、工具调用和子智能体,并找到正在等你回应的请求。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/graph.webp" type="image/webp"><img src="media/graph.poster.jpg" alt="智能体图占满窗口,其中有一个等待回应的权限请求" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>用量与额度</h3>

每个智能体的令牌数、按 API 价格估算的费用和额度窗口。估算值会明确显示为估算(~$1.20),读不到的数值也不会显示为零。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/insights.webp" type="image/webp"><img src="media/insights.poster.jpg" alt="Insights 页面切换时间范围,显示活动热力图、各智能体花费和额度" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>自动化</h3>

按计划运行提示,或在 GitHub 上发生某件事时运行,并审查每次运行改动了什么。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/automations.webp" type="image/webp"><img src="media/automations.poster.jpg" alt="计划任务及其最近一次运行,然后是需要处理的运行列表" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>机器人</h3>

添加一个接收 Slack、Discord、GitHub 或 Linear 请求的机器人。你列出的人发起的请求会立即运行,否则每个请求都要等你批准。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/bots.webp" type="image/webp"><img src="media/bots.poster.jpg" alt="自动化中的机器人标签页和 Add a bot 表单" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>插件</h3>

添加插件来提供配色主题、提示、终端智能体预设和面板。启用前,Noyce 会显示每个插件会添加什么、可以访问什么。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/plugins.webp" type="image/webp"><img src="media/plugins.poster.jpg" alt="插件设置页,有两个已安装的插件和 Add a plugin 对话框" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>MCP 服务器</h3>

只维护一份 MCP 服务器列表,Noyce 会把它加到每个对话中,无论由哪个智能体运行。每个对话都会显示它的智能体拿到了哪些服务器,以及哪些没有加上、原因是什么。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/mcp.webp" type="image/webp"><img src="media/mcp.poster.jpg" alt="对话的概览中列出其智能体拿到的 MCP 服务器,以及一个没有加上的服务器和原因" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>项目信任</h3>

为每个项目选择 Ask、Trust edits、Trust fully 或 Skip all permissions。后两项在保存前会先显示警告。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/trust.webp" type="image/webp"><img src="media/trust.poster.jpg" alt="先选择 Trust edits,再选择 Trust fully 并显示警告" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>报告问题</h3>

在状态栏里发送错误报告或反馈。只有勾选才会附上日志,并且可以先预览脱敏后的内容。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/report.webp" type="image/webp"><img src="media/report.poster.jpg" alt="在报告问题表单中输入消息并勾选 Include Noyce logs" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>首次运行检查</h3>

首次运行时,Noyce 会检查每个智能体命令行,并显示修复缺失步骤的命令。

<a href="https://noyce.dev/docs">了解更多</a>

</td>
<td width="60%">

<picture><source srcset="media/onboarding.webp" type="image/webp"><img src="media/onboarding.poster.jpg" alt="首次运行设置正在检查已安装的智能体命令行" width="100%"></picture>

</td>
</tr>
</table>

### 其他功能

- **任务。** GitHub issue、Linear 和 Jira 集中在一个页面。筛选分配给你的事项,然后为某个 issue 在本机或 SSH 机器上开始对话或工作树,或把它发给已在工作的对话。
- **工作树。** 每个智能体都可以在自己的工作树中运行,分支显示在对话标题栏里。
- **对比。** 把一个请求同时发给两个智能体,各自在自己的工作树中运行,保留你更喜欢的答案。
- **侧边对话。** 选中回复中的文字,在侧边对话里提问,不打扰主对话。
- **选中即发给智能体。** 在任何打开的文件中选中文字,或在图片、PDF 页面上框选一块区域,连同文件名和行号一起发送。
- **活动流。** 汇总各工作树中智能体所做的事,需要你处理的条目排在最上面。
- **浏览器面板与 Annotate。** 在桌面应用中,可在页面上标注笔记,并连同截图和元素代码一起发给智能体。
- **远程主机。** 用 `noyce account login` 登录无界面主机并用 `noyce host` 注册,或在 Settings > Machines 中添加 SSH 机器。
- **`noyce` 命令行。** 用脚本控制工作树、会话、工作者、计划任务和浏览器。
- **问题卡片与计划模式。** 在桌面或手机上用卡片回答 Claude Code 或 Codex 的提问。支持计划模式的智能体会显示 Plan mode 开关。
- **所有斜杠命令。** 输入 `/` 列出智能体自己的命令。需要智能体自身界面的命令会在它的终端中打开,并附带 Open in terminal 按钮。
- **思考强度与压缩。** 按对话选择 Claude Code 的思考强度,一键压缩过长的上下文。
- **长对话交接。** 长对话转给另一个智能体时,会带上一份摘要:未完成的事项、已作的决定、改动的文件、失败的测试和最近的对话。你可以先阅读和编辑,写明下一步做什么,或让原来的智能体补充一段总结。
- **对话状态。** Overview 会显示 Noyce 在对话中找到的未完成请求、任务、测试、决定和改动的文件。你可以勾选完成、更正,或自己标记一条消息。
- **浏览器面板中的智能体。** 智能体可以在你观看时,在自己对话的浏览器面板中点击、输入和滚动,并有 Stop 按钮可随时停止。它们可以填写密码框,但 Noyce 只显示密码长度、从不返回其值,也不能在银行卡、银行或一次性验证码输入框中输入。
- **Running。** 查看每个对话的智能体留在后台运行的任务、进程和端口,以及本机和 SSH 机器上的 Docker 容器和 Kubernetes Pod。Stop 还会结束 Codex 启动的后台终端。
- **集成工具。** 登录 GitHub、GitLab、Bitbucket、Jira 和 Linear。智能体通过类型化工具使用它们,每次写入都会先询问你,除非你在 Agent tools 中允许。在 Linear 中,智能体可以列出、阅读、创建和评论 issue,并更改其状态。
- **智能体安排面板。** 智能体可以查看、打开、拆分并调整自己对话中的工作区面板。
- **终端复制与粘贴。** Ctrl+C 复制所选内容,没有选中时则中断;Ctrl+V 或 Shift+Insert 粘贴,右键可复制或粘贴。
- **Claude 模型版本。** 模型菜单按对话实际运行的版本显示 Claude 模型,例如 Opus 5.5。
- **自选颜色。** 默认的纯黑深色主题和温暖的浅色主题。在 Settings > Appearance 中,可以分别选择预设、背景、文字和强调色,以及字号。
- **等待中的消息。** 智能体工作时你发送的消息会在对话末尾等待。你可以在那里立即发送、编辑或移除。
- **通知。** 通知会写明对话名称和智能体所说内容的开头,发往手机时经过加密。你可以选择接收哪些通知,并设置免打扰时段。
- **在 Android 上保持连接。** 可选:智能体工作时保持连接,并用一条小通知告诉你谁在工作、谁在等你。
- **智能体习惯。** 让每个智能体在长时间工作前检查用量限制、在提交拉取请求前附上证明,可全局设置,也可按项目设置。
- **所有提供商的精确限额。** 在 Settings > Agents 中每个代理的卡片上,Claude、Codex 和 Antigravity 各有一个开关。
- **Shell 选择。** 在 PowerShell、命令提示符、Git Bash、某个 WSL 发行版或 `/etc/shells` 中的任意 shell 里打开工作区终端。
- **Discord 机器人。** 通过 `/noyce` 命令以及 Approve 和 Deny 按钮接收来自 Discord 的请求。两台电脑共用一个机器人令牌时,只有一台会回应。提及机器人的角色同样有效,它未回应的消息会连同原因一起记录。
- **所有机器人的默认设置。** 为所有保持 Default 的机器人统一设置智能体、模型和思考强度。
- **按环境区分的登录。** 本机和每个 WSL 发行版各自保存 Claude 登录(除非你为该发行版开启了登录同步)和长期令牌。机器人和计划任务在开始前会检查智能体是否已登录,未登录时会说明如何解决。
- **登录同步。** 在 Settings > Machines 中开启前一直关闭。让你选择的 Claude Code、Codex 和 OpenCode 登录在你的 SSH 机器、WSL 发行版,以及你输入 20 位代码批准的其他运行 Noyce 的电脑上保持一致。电脑之间通过你的账号端到端加密传输。在 SSH 机器或 WSL 中续期的 Codex 和 Claude Code 登录只有属于同一账号时才会同步回来;在那里续期的 OpenCode 登录从不取回。本机上的续期总会同步过去。
- **Codex 的 MCP 工具审批。** 在 Codex 协议对话中,Codex 运行 MCP 工具的请求会以审批卡片的形式显示在桌面和手机上。
- **手机上的离线对话。** 手机会加密保存你最近的 30 个对话,桌面关机时也能阅读。
- **媒体播放器。** 在状态栏查看正在播放的内容并进行控制。连接 Spotify 后还能使用播放队列、设备和音乐库。

</details>

## 支持的智能体

Noyce 运行你已安装的官方命令行。每个智能体能做什么,取决于命令行版本、你的登录状态和服务商套餐。

<p align="center"><b>Claude Code</b> &middot; <b>Codex</b> &middot; <b>Antigravity</b> &middot; <b>OpenCode</b> &middot; PATH 中的任何命令行智能体</p>

| 智能体 | 会话、用量、额度 | 启动与恢复 | 远程审批 | 作为交接目标 |
| :--- | :--- | :--- | :--- | :--- |
| **Claude Code** | 是 | 是 | 是 | 是 |
| **Codex** | 是 | 是 | 需手动开启协议模式 | 是 |
| **Antigravity** | 是 | 是 | 需手动开启协议模式 | 是 |
| **OpenCode** | 日志适配器 | 启动器 | 未覆盖 | 未覆盖 |
| **其他命令行** | 否 | 终端智能体,在自己的工作树中运行 | 否 | 否 |

审批取决于服务商开放了什么。观察到某个智能体并不能证明它支持托管控制、完整历史、模型切换或额度覆盖,请用你自己的命令行版本测试。

## 平台

| 平台 | 分发形式 | 验证方式 |
| :--- | :--- | :--- |
| **Windows x64** | `Noyce-Setup.exe`、zip、npm、Scoop | CI,包括安装、重装和卸载 |
| **Windows arm64** | `Noyce-Setup-arm64.exe`、便携版 zip、CLI zip、npm、Scoop | Windows on ARM 运行器上的 CI,包括安装、重装和卸载 |
| **macOS**(Apple 芯片、Intel) | `Noyce-<version>-arm64.dmg`、`Noyce-<version>-x64.dmg`、zip、CLI、npm | CI 构建和打包冒烟测试 |
| **Linux x64** | `noyce-desktop_<version>_amd64.deb`、zip、CLI、npm | CI 构建和打包冒烟测试 |
| **Linux arm64** | CLI、npm | CI 原生构建 |
| **Android 8+** | APK | 与桌面应用配对 |

## 隐私与信任

- **仅限回环地址。** 本地服务绑定 `127.0.0.1`,需要 bearer 令牌并检查 `Host` 与 `Origin`。
- **没有遥测。** 没有分析,也不会主动回传。`noyce doctor --network` 会列出每个对外端点:更新检查、可选的服务商额度刷新和可选的加密中继。
- **历史已脱敏。** 活动摘要在保存前会先脱敏。脱敏能降低暴露风险,但不是保密保证。智能体自己的日志只读。
- **不会自行提升权限。** 只有当你把项目设为 Skip all permissions 时,Noyce 才会传递 `--dangerously-skip-permissions`(Claude Code、Antigravity)或 `--dangerously-bypass-approvals-and-sandbox`(Codex),自动恢复、计划任务和机器人运行永远不会这样做。
- **诚实的数字。** 每个令牌数、费用和额度都会连同测量方式一起保存。估算值会用普通的话说明,智能体没有报告的数值会显示为未报告。
- **加密远程。** 手机和浏览器访问经过端到端加密中继。它还没有经过独立的安全审查。

## Noyce 与同类工具

与类似开源工具的功能对比。功能经常变化,引用某一行之前请先查看各项目。

| 功能 | Noyce | ccusage | CodexBar | Happy | Vibe Kanban |
| :--- | :--- | :--- | :--- | :--- | :--- |
| 从智能体日志统计用量和费用 | 是 | 是 | 是 | 否 | 部分 |
| 实时额度窗口 | 是 | 部分 | 是 | 否 | 否 |
| 启动并恢复智能体 | 是 | 否 | 否 | 部分 | 是 |
| 额度用完时交接给另一个智能体 | 是 | 否 | 否 | 否 | 否 |
| 手机或浏览器遥控,端到端加密 | 是 | 否 | 否 | 是 | 部分 |
| Windows 和 Linux | 是 | 是 | 偏重 macOS | 不一定 | 是 |

Noyce 比单一用途的工具更新,它的远程和交接功能经过的实际使用较少。更多细节见 [docs/comparison.md](../../docs/comparison.md).

## 常见问题

<details>
<summary><b>需要账号吗?</b></summary>

不需要,Noyce 无需账号即可启动。你需要自己登录各个智能体命令行。只有手机和浏览器远程才需要 Noyce 账号。

</details>

<details>
<summary><b>支持哪些智能体?</b></summary>

Claude Code、Codex 和 Antigravity 是一等支持。OpenCode 有日志适配器和启动器。PATH 中的其他命令行会作为终端智能体在自己的工作树里运行,没有结构化对话、用量、额度、恢复或交接。

</details>

<details>
<summary><b>我的代码会被发送到别处吗?</b></summary>

Noyce 本身没有遥测,状态保存在 `~/.noyce`。你的智能体命令行仍像往常一样与各自的服务商通信。运行 `noyce doctor --network` 可以看到 Noyce 可能建立的所有连接。

</details>

<details>
<summary><b>这和直接在终端里运行智能体有什么不同?</b></summary>

每个智能体都有自己的工作树、分支和终端,同时在一个应用里获得差异审查、拉取请求、用量与额度、交接和手机遥控。智能体仍然是官方命令行。

</details>

<details>
<summary><b>安装时 Windows 或 macOS 弹出警告。</b></summary>

Windows 安装程序没有 Authenticode 签名,macOS 应用未经过公证。每个版本都会发布 SHA-256 校验值,方便你验证文件。

</details>

<details>
<summary><b>我的数据存在哪里?</b></summary>

在 `~/.noyce`,或 `NOYCE_HOME` 指定的文件夹。`~/.claude`、`~/.codex` 和 `~/.gemini` 下由智能体拥有的日志只会被读取。

</details>

<details>
<summary><b>如何报告问题?</b></summary>

使用状态栏里的旗标按钮,或提交 [issue](https://github.com/NoyceDev/noyce/issues/new/choose)。请不要粘贴包含私人提示、代码或密钥的原始智能体日志。

</details>

## 社区

- 在 [Discussions](https://github.com/NoyceDev/noyce/discussions) 提问或分享想法。
- 在 [Issues](https://github.com/NoyceDev/noyce/issues/new/choose) 报告 bug 或提出功能请求,也可以用适配器请求表单申请新的智能体。
- 在 [good first issues](https://github.com/NoyceDev/noyce/contribute) 里寻找入门任务。

## 参与贡献

欢迎贡献。请阅读 [docs/CONTRIBUTING.md](../CONTRIBUTING.md)(需要 DCO 签名)、[SECURITY.md](../../SECURITY.md) 和 [CODE_OF_CONDUCT.md](../../CODE_OF_CONDUCT.md)。业务逻辑在 `crates/` 下的 Rust 中,应用是 `web/` 和 `apps/desktop/` 下的 TypeScript。

<details>
<summary>开发命令</summary>

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
cd web && npm ci && npm test
```

</details>

## 架构

<details>
<summary>crate 结构</summary>

依赖方向:`core` <- `adapters`、`store`、`platform`、`pty` <- `ingest` <- `daemon` <- `cli`。

```text
crates/
├── core        Domain types, pricing, quota math, routing, redactor (no I/O)
├── adapters    Parsers for Claude Code, Codex, Antigravity and OpenCode logs
├── store       SQLite schema, migrations and rollups
├── platform    OS paths, process scan, window focus, autostart, sleep inhibition
├── pty         Managed PTY host and prompt and limit state detection
├── ingest      Filesystem watcher, reconciler and checkpoints
├── daemon      axum HTTP and WebSocket API, IPC server, relay client, scheduler
└── cli         The `noyce` binary

web/            Website and the shared app (desktop, browser, website, Android)
apps/desktop/   Electron shell and tray
```

</details>

## 许可证

Noyce 采用 [Apache License 2.0](../../LICENSE) 许可。名称和标志适用 [TRADEMARKS.md](../../TRADEMARKS.md)。
