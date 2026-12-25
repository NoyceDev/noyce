<!-- README.md를 커밋 d392770b 기준으로 번역했습니다. 기준 문서는 영어 README입니다. -->

<h1 align="center"><img src="media/logo.svg" alt="Noyce logo" width="56" align="absmiddle"> Noyce</h1>

<h2 align="center">Claude Code, Codex, Antigravity, OpenCode, 그리고 모든 CLI 에이전트를 나란히 실행하세요.</h2>

<p align="center"><b><a href="https://github.com/NoyceDev/noyce/releases/latest">다운로드</a></b> &middot; <a href="https://noyce.dev">웹사이트</a> &middot; <a href="https://noyce.dev/docs">문서</a> &middot; <a href="https://noyce.dev/changelog">변경 내역</a> &middot; <a href="https://discord.gg/PbGx9hz766">Discord</a></p>

<p align="center">
  <a href="https://github.com/NoyceDev/noyce/releases/latest"><img src="https://img.shields.io/github/v/release/NoyceDev/noyce?color=8CB518" alt="Latest release"></a>
  <a href="https://github.com/NoyceDev/noyce/releases"><img src="https://img.shields.io/github/downloads/NoyceDev/noyce/total?color=8CB518" alt="Downloads"></a>
  <a href="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml"><img src="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="https://discord.gg/PbGx9hz766"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Join the Noyce Discord"></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-444" alt="Platforms: Windows, macOS, Linux, Android">
</p>

<p align="center"><sub><a href="https://github.com/NoyceDev/noyce/blob/main/README.md">English</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.zh-CN.md">简体中文</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ja.md">日本語</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.es.md">Español</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.pt-BR.md">Português (Brasil)</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ko.md">한국어</a></sub></p>

<p align="center"><a href="https://github.com/NoyceDev/noyce/releases/latest"><picture><source srcset="media/parallel.webp" type="image/webp"><img src="media/parallel.poster.jpg" alt="Claude Code, Codex, Antigravity 채팅이 한 창에 나란히 열리고, 한도에 가까워진 Claude Code가 클릭 한 번으로 Codex에 작업을 넘긴다" width="960"></picture></a></p>

## Noyce란

Noyce, the open-source Agentic Development Environment(오픈 소스 에이전트 개발 환경)는 이미 쓰고 있는 AI 코딩 에이전트를 실행하는 데스크톱 앱입니다. Claude Code, Codex, Antigravity, OpenCode와 그 밖의 모든 CLI 에이전트를 지원합니다. 각 에이전트는 자신만의 Git worktree, 브랜치, 터미널을 갖습니다. diff를 검토하고, 풀 리퀘스트를 열고, 나머지는 휴대폰에서 이어서 할 수 있습니다. 내 컴퓨터에서 실행되며, SSH로 접속하는 내 다른 머신에서도 에이전트를 실행할 수 있습니다. 시작할 때 계정이 필요 없고, 텔레메트리도 없습니다. 코딩은 에이전트와 그 제공업체가 내 제공업체 로그인으로 하며, Noyce는 Claude 장기 토큰을 저장하거나 로그인 동기화를 켰을 때만 그 로그인 정보를 저장하거나 대체합니다.

**상태:** Noyce는 새 프로젝트이며 빠르게 바뀌고 있습니다. 문제가 생기면 [이슈를 열거나](https://github.com/NoyceDev/noyce/issues/new/choose) [Discord](https://discord.gg/PbGx9hz766)에서 알려 주세요.

## Noyce를 쓰는 이유

- **에이전트마다 worktree 하나.** 같은 체크아웃을 건드리지 않고 에이전트를 병렬로 실행합니다.
- **내 머신에서.** 이 컴퓨터, WSL, SSH 머신에서 에이전트를 실행하고, 머신마다 완전한 터미널을 씁니다.
- **검토는 한곳에서.** 줄 단위 댓글이 달린 diff, Git 패널, 풀 리퀘스트 검토가 채팅 옆에 있습니다.
- **한도와 인수인계.** 에이전트별 사용량과 한도를 보고, 한도가 다 되면 남은 요청, 결정, 변경 사항을 정리한 요약으로 다른 에이전트가 작업을 이어받습니다.
- **메시지로 부탁하는 비서 Jake.** 필요한 것을 말하면 Jake가 내 에이전트에게 일을 맡깁니다. 내가 승인하기 전에는 아무것도 밖으로 나가지 않습니다.
- **실제 기기에서 테스트.** 채팅 옆 Device 패널에서 에이전트가 Android 휴대폰이나 iOS 시뮬레이터를 조작하고, 모든 탭을 지켜볼 수 있습니다.
- **휴대폰 원격 제어.** 종단간 암호화 연결로 휴대폰이나 브라우저에서 채팅을 보고, 승인 요청에 응답하고, 터미널을 씁니다.
- **로컬 실행, 텔레메트리 없음.** 서버는 `127.0.0.1`에만 바인딩하며, `noyce doctor --network`로 Noyce가 만들 수 있는 모든 연결을 확인할 수 있습니다.

## 다운로드

마지막 확인: 2026-12-24 (v2.5.0)

| 플랫폼 | Noyce 받기 |
| :--- | :--- |
| **macOS, Linux** (경고 없음) | `curl -fsSL https://noyce.dev/downloads/install.sh \| bash`, 그다음 `noyce console`로 브라우저에서 Noyce를 엽니다 |
| **모든 플랫폼** (경고 없음) | `npm install -g @noycedev/cli`, 그다음 `noyce console` |
| **Homebrew** (macOS, Linux) | `brew install noycedev/noyce/noyce`, 그다음 `noyce console` |
| **Scoop** (Windows 데스크톱 앱) | `scoop bucket add noyce https://github.com/NoyceDev/scoop-noyce`, 그다음 `scoop install noyce` |
| **Windows** | [Noyce-Setup.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup.exe) (x64), [Noyce-Setup-arm64.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup-arm64.exe) (Windows on ARM, ARM64용 네이티브 빌드). 사용자 단위 설치, 관리자 권한 불필요, 자동 업데이트 |
| **macOS 데스크톱 앱** | `Noyce-<version>-arm64.dmg` (Apple 실리콘), `Noyce-<version>-x64.dmg` (Intel), 받는 곳: [최신 릴리스](https://noyce.dev/downloads) |
| **Linux 데스크톱 앱** | `noyce-desktop_<version>_amd64.deb`, `Noyce-linux-x64-<version>.zip`, 받는 곳: [최신 릴리스](https://noyce.dev/downloads) |
| **Android** | `noyce-android-<version>.apk` (Android 8 이상, 브라우저가 물어보면 설치를 허용하세요) |
| **CLI 압축 파일** | 릴리스 페이지의 CLI 압축 파일과 `SHA256SUMS` |

모든 파일과 SHA-256 체크섬은 다음 페이지에 나열되어 있습니다: [noyce.dev/downloads](https://noyce.dev/downloads).

<details>
<summary>자동 설치, 체크섬, WSL</summary>

```powershell
# Windows (PowerShell)
irm https://noyce.dev/downloads/install.ps1 | iex

# 자동 설치 (Windows on ARM용 Noyce-Setup-arm64.exe도 같은 옵션을 사용합니다)
Noyce-Setup.exe /VERYSILENT /TASKS="desktopicon,addtopath"
```

Windows 설치 프로그램에는 Authenticode 서명이 없어서 SmartScreen이 경고할 수 있습니다. macOS 앱은 공증되지 않아 Gatekeeper가 확인을 요청할 수 있습니다. 데스크톱 앱은 Windows(x64와 ARM64), macOS, Linux에서 스스로 업데이트됩니다. Windows on ARM용 데스크톱 앱(Noyce-Setup-arm64.exe)은 ARM64용으로 네이티브 빌드되어 x64 에뮬레이션 없이 실행됩니다. Windows에서는 실행 중인 WSL 배포판을 읽어 그 안에서 에이전트를 실행합니다. 업데이트하거나 다시 설치해도 데이터는 `~/.noyce`에 그대로 남습니다. [noyce.dev/docs/install-unsigned](https://noyce.dev/docs/install-unsigned)

</details>

## 빠른 시작

1. `claude`, `codex`, `agy`, `opencode` 같은 에이전트 CLI를 하나 이상 직접 설치하고 로그인합니다.
2. 데스크톱 앱에서 Noyce를 실행하거나, `noyce console`을 실행해 브라우저에서 엽니다. 로컬 데몬은 `127.0.0.1`에만 바인딩합니다.
3. 프로젝트 폴더나 저장소와 에이전트를 고르고, 처음 실행할 때 나오는 안내는 작업 공간 터미널에서 마친 뒤 채팅을 시작합니다.
4. `noyce doctor`를 실행해 감지된 CLI, 로그 폴더, 모든 외부 연결을 확인합니다.

## Jake

Jake는 Noyce의 비서입니다. 컴퓨터나 휴대폰에서, 또는 내 봇을 연결한 Slack이나 Discord에서 평소 말하듯 메시지를 보냅니다.

- **일.** Linear, GitHub, GitLab, Jira의 티켓이나 리뷰, 코드에 대한 질문을 맡깁니다. 에이전트, 모델, 컴퓨터를 지정하거나 Jake에게 맡길 수 있습니다. 탭하면 Jake가 시작한 채팅이 열립니다.
- **여러 에이전트, 여러 컴퓨터.** "Codex에게 계획을 검토하게 하고, 그다음 Mac mini에서 Antigravity로 만들어 줘"처럼 한 번만 말하면 됩니다. 단계는 순서대로 진행되고, 코드는 푸시나 병합 없이 함께 옮겨지며, 누가 어디서 무엇을 하는지 메시지 하나에 표시됩니다.
- **일상.** 미리 알림, 타이머, 목록, 그리고 연결한 뒤에는 캘린더와 메일.
- **자리를 비운 동안.** 내가 정한 규칙에 맞을 때만 스스로 티켓을 시작합니다. 막히면 멈추고 이유를 알려 줍니다.
- **내 승인.** 푸시, 병합, 삭제, 댓글, 전송 전에 먼저 묻습니다. 작업 종류별로 허용할 수 있지만, 메일은 항상 묻습니다.

Jake는 이미 쓰고 있는 에이전트로 생각하므로 추가 구독이 없으며, 그 일은 해당 에이전트의 한도에 포함됩니다. 내 컴퓨터 중 한 대는 켜져 있어야 합니다.

## 실제 동작 보기

아래 클립은 모두 가상의 데모 데이터로 실제 앱을 실행한 화면입니다.

<table>
<tr>
<td width="40%" valign="top">

<h3>한도와 대체 실행</h3>

Claude Code가 한도에 가까워졌습니다. 한 번 누르면 채팅이 Codex로 넘어갑니다. 짧은 채팅은 그대로, 긴 채팅은 남은 요청, 결정, 변경, 실패를 정리한 요약으로 전달됩니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/limits.webp" type="image/webp"><img src="media/limits.poster.jpg" alt="한도 알림에서 Switch to Codex를 누르면 채팅이 Codex로 이어지는 모습" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Device 패널</h3>

에이전트가 실제 휴대폰에서 테스트합니다. USB나 Wi-Fi로 연결한 Android 휴대폰, 에뮬레이터, 또는 Mac의 iOS 시뮬레이터 화면이 채팅 옆에 실시간으로 보입니다. 에이전트는 `noyce_device` 도구로 화면 구조를 읽고, 탭하고, 입력하고, 로그와 비정상 종료를 확인합니다. 설치와 실행은 연결해 둔 앱에만 하며, 언제든 멈출 수 있습니다.

<a href="https://noyce.dev/docs/devices-and-targets">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/devices.webp" type="image/webp"><img src="media/devices.poster.jpg" alt="Device 패널의 Android 휴대폰에서 에이전트가 데모 앱을 탭하며 진행하는 모습" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>SSH 머신의 에이전트</h3>

SSH로 접속하는 머신을 추가하면 Noyce가 그곳에 어떤 에이전트가 설치되어 있고 로그인되어 있는지 확인합니다. 그 머신에서 완전한 터미널을 열거나, 설치나 로그인 명령을 버튼 하나로 실행합니다. 그 머신의 채팅에는 "Codex on build-box"처럼 머신 이름이 붙습니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/machines.webp" type="image/webp"><img src="media/machines.poster.jpg" alt="설정의 Machines: SSH 머신과 그 에이전트, 그 머신에서 연 터미널, Run in terminal이 Codex 로그인 명령을 입력하는 모습" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>저장소에서 시작</h3>

GitHub, GitLab, Bitbucket에서 저장소를 고르거나 클론 주소를 붙여 넣습니다. Noyce가 클론하고, 채팅용 worktree를 만들고, 에이전트가 시작되기 전에 프로젝트를 얼마나 신뢰할지 묻습니다. SSH 머신에서도 됩니다. 클론은 그 머신에 만들어지고, 이 컴퓨터의 로그인은 그 클론에만 쓰이며 머신에 저장되지 않습니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/repository.webp" type="image/webp"><img src="media/repository.poster.jpg" alt="새 채팅에 쓸 GitHub 저장소를 고르고, 클론 단계가 진행되고, 에이전트가 시작되기 전에 프로젝트 신뢰 질문이 나오는 모습" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>워커</h3>

작업의 일부를 다른 에이전트에게 맡깁니다. 각 워커는 자신의 worktree에서 실행되고, 앞선 워커가 끝나면 Noyce가 다음 워커를 시작합니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/workers.webp" type="image/webp"><img src="media/workers.poster.jpg" alt="작업의 일부를 다른 에이전트에게 맡기는 워커 패널과 New plan 버튼" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>diff 검토</h3>

변경된 파일을 열고, 줄에 댓글을 달고, 검토 내용을 에이전트에게 보냅니다. 댓글은 해당 줄에 고정된 채로 유지됩니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/review.webp" type="image/webp"><img src="media/review.poster.jpg" alt="diff의 한 줄에 검토 댓글을 달고 에이전트에게 보내는 모습" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>풀 리퀘스트</h3>

Noyce를 떠나지 않고 풀 리퀘스트의 상태, 검사, 검토 스레드를 보고 실패한 검사를 에이전트에게 보낼 수 있습니다. GitHub, GitLab, Bitbucket을 지원합니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/pr.webp" type="image/webp"><img src="media/pr.poster.jpg" alt="대화, 변경된 파일, 실패한 검사 하나가 있는 풀 리퀘스트" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>휴대폰 원격 제어</h3>

컴퓨터가 온라인인 동안 종단간 암호화 릴레이를 통해 휴대폰이나 모든 브라우저에서 같은 작업 공간을 엽니다. 채팅, 승인, 터미널 모두 그곳에서 쓸 수 있습니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/phone.webp" type="image/webp"><img src="media/phone.poster.jpg" alt="휴대폰에서 본 Noyce 작업 공간: 채팅을 열고 한도 알림에서 Switch to Codex를 누른다" width="100%"></picture>

</td>
</tr>
</table>

<details>
<summary><b>더 많은 기능</b></summary>

<table>
<tr>
<td width="40%" valign="top">

<h3>작업 공간, 편집기, 터미널</h3>

패널을 격자로 배치하고, Quick Open으로 어떤 파일이든 열고, Monaco에서 편집하고, 채팅 옆의 작업 공간 터미널에서 명령을 실행합니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/workspace.webp" type="image/webp"><img src="media/workspace.poster.jpg" alt="Quick Open으로 파일을 편집기에서 열고, 아래에 작업 공간 터미널이 있는 모습" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Git 패널</h3>

Noyce를 떠나지 않고 변경 사항을 스테이징하고, 커밋 메시지를 쓰고, 커밋합니다. 브랜치, 스태시, 최근 커밋도 같은 패널에 있습니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/git.webp" type="image/webp"><img src="media/git.poster.jpg" alt="Git 패널에서 변경된 파일을 스테이징하고 메시지와 함께 커밋하는 모습" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>에이전트 그래프</h3>

턴, 도구 호출, 하위 에이전트를 그래프로 보고, 내 응답을 기다리는 요청을 찾아냅니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/graph.webp" type="image/webp"><img src="media/graph.poster.jpg" alt="창 전체를 채운 에이전트 그래프와 응답이 필요한 권한 요청" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>사용량과 한도</h3>

에이전트별 토큰 수, API 가격 기준 추정치, 한도 기간을 봅니다. 추정치는 추정치로 보이고(~$1.20), 읽지 못한 값은 0으로 표시되지 않습니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/insights.webp" type="image/webp"><img src="media/insights.poster.jpg" alt="기간을 바꾸는 Insights 화면. 활동 히트맵, 에이전트별 비용, 한도가 보인다" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>자동화</h3>

일정에 따라, 또는 GitHub에서 무언가 일어났을 때 프롬프트를 실행하고, 매 실행이 무엇을 바꿨는지 검토합니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/automations.webp" type="image/webp"><img src="media/automations.poster.jpg" alt="예약된 작업과 마지막 실행, 그리고 확인이 필요한 실행 목록" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>봇</h3>

Slack, Discord, GitHub, Linear의 요청을 받는 봇을 추가합니다. 목록에 올린 사람의 요청은 바로 실행되고, 그 밖의 요청은 승인을 기다립니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/bots.webp" type="image/webp"><img src="media/bots.poster.jpg" alt="자동화의 봇 탭과 Add a bot 양식" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>플러그인</h3>

색상 테마, 프롬프트, 터미널 에이전트 프리셋, 패널을 플러그인으로 추가합니다. 켜기 전에 Noyce가 각 플러그인이 무엇을 추가하고 무엇에 접근할 수 있는지 보여 줍니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/plugins.webp" type="image/webp"><img src="media/plugins.poster.jpg" alt="플러그인 두 개가 설치된 플러그인 설정과 Add a plugin 대화 상자" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>MCP 서버</h3>

MCP 서버 목록을 하나만 관리하면, 어떤 에이전트가 실행하는 채팅이든 Noyce가 추가합니다. 채팅마다 그 에이전트가 받은 서버와, 빠진 서버와 그 이유가 표시됩니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/mcp.webp" type="image/webp"><img src="media/mcp.poster.jpg" alt="채팅 개요에 에이전트가 받은 MCP 서버와, 이유와 함께 빠진 서버 하나가 표시된 모습" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>프로젝트 신뢰</h3>

프로젝트마다 Ask, Trust edits, Trust fully, Skip all permissions 중에서 고릅니다. 뒤의 두 가지는 저장하기 전에 경고가 표시됩니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/trust.webp" type="image/webp"><img src="media/trust.poster.jpg" alt="Trust edits를 고른 다음 경고와 함께 Trust fully를 고르는 모습" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>문제 신고</h3>

상태 표시줄에서 버그 신고나 의견을 보냅니다. 로그는 직접 체크해야만 첨부되며, 민감 정보를 가린 내용을 먼저 미리 볼 수 있습니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/report.webp" type="image/webp"><img src="media/report.poster.jpg" alt="문제 신고 양식에 메시지를 입력하고 Include Noyce logs를 체크하는 모습" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>처음 실행 점검</h3>

처음 실행하면 Noyce가 각 에이전트 CLI를 확인하고, 빠진 단계를 해결하는 명령을 보여 줍니다.

<a href="https://noyce.dev/docs">자세히 보기</a>

</td>
<td width="60%">

<picture><source srcset="media/onboarding.webp" type="image/webp"><img src="media/onboarding.poster.jpg" alt="설치된 에이전트 CLI를 확인하는 처음 실행 설정 화면" width="100%"></picture>

</td>
</tr>
</table>

### 그 밖의 기능

- **작업.** GitHub 이슈, Linear, Jira를 한 페이지에서 봅니다. 나에게 할당된 것만 걸러 보고, 이슈마다 채팅이나 worktree를 이 컴퓨터 또는 SSH 머신에서 시작하거나, 이미 작업 중인 채팅으로 보낼 수 있습니다.
- **Worktree.** 에이전트마다 자신의 worktree에서 실행할 수 있고, 브랜치는 채팅 헤더에 표시됩니다.
- **비교.** 하나의 요청을 두 에이전트에게 보내 각자의 worktree에서 실행하고, 마음에 드는 답을 남깁니다.
- **사이드 채팅.** 답변의 글을 선택해 메인 채팅을 방해하지 않고 사이드 채팅에서 질문합니다.
- **선택해서 에이전트에게.** 열려 있는 파일에서 텍스트를 선택하거나 이미지나 PDF 페이지의 일부를 드래그해 파일 이름과 줄 번호와 함께 보냅니다.
- **활동 피드.** 여러 worktree에서 에이전트가 한 일을 하나의 피드로 모아 보여 주고, 내가 처리할 항목을 맨 위에 둡니다.
- **브라우저 패널과 Annotate.** 데스크톱 앱에서 페이지에 메모를 고정하고, 스크린샷과 요소 코드와 함께 에이전트에게 보냅니다.
- **원격 호스트.** `noyce account login`으로 헤드리스 호스트에 로그인하고 `noyce host`로 등록하거나 Settings > Machines에서 SSH 머신을 추가합니다.
- **`noyce` CLI.** worktree, 세션, 워커, 일정, 브라우저를 스크립트로 제어합니다.
- **질문 카드와 플랜 모드.** Claude Code나 Codex의 질문에 데스크톱이나 휴대폰에서 카드로 답합니다. 플랜 모드가 있는 에이전트에는 Plan mode 토글이 나타납니다.
- **모든 슬래시 명령.** `/`를 입력하면 에이전트 자체 명령이 나열됩니다. 에이전트 자체 화면이 필요한 명령은 Open in terminal 버튼과 함께 그 터미널에서 열립니다.
- **사고 수준과 compact.** 채팅마다 Claude Code의 사고 수준을 고르고, 긴 컨텍스트를 버튼 하나로 compact합니다.
- **긴 채팅 인계.** 긴 채팅을 다른 에이전트로 옮기면 남은 요청, 결정, 변경된 파일, 실패한 테스트, 최근 대화를 정리한 요약이 전달됩니다. 먼저 읽고 고치거나, 다음에 할 일을 적거나, 기존 에이전트에게 요약을 더하게 할 수 있습니다.
- **채팅 상태.** Overview에서 Noyce가 채팅에서 찾은 남은 요청, 작업, 테스트, 결정, 변경된 파일을 봅니다. 완료로 표시하거나, 바로잡거나, 메시지를 직접 표시할 수 있습니다.
- **브라우저 패널의 에이전트.** 에이전트는 내가 지켜보는 동안 자기 채팅의 브라우저 패널에서 클릭하고, 입력하고, 스크롤할 수 있으며, Stop 버튼으로 멈출 수 있습니다. 비밀번호 칸을 채울 수는 있지만 Noyce는 길이만 보여 주고 값은 돌려주지 않으며, 카드, 은행, 일회용 코드 칸에는 입력할 수 없습니다.
- **Running.** 각 채팅의 에이전트가 실행 중으로 남긴 백그라운드 작업, 프로세스, 포트와 함께 이 컴퓨터와 SSH 머신의 Docker 컨테이너와 Kubernetes 파드를 봅니다. Stop은 Codex가 시작한 백그라운드 터미널도 종료합니다.
- **연동 도구.** GitHub, GitLab, Bitbucket, Jira, Linear에 로그인합니다. 에이전트는 이들을 타입이 정해진 도구로 쓰고, Agent tools에서 허용하지 않는 한 쓰기 작업은 매번 먼저 묻습니다. Linear에서는 에이전트가 이슈를 나열하고, 읽고, 만들고, 댓글을 달고, 상태를 바꿀 수 있습니다.
- **에이전트의 패널 배치.** 에이전트는 자기 채팅의 작업 공간 패널을 보고, 열고, 분할하고, 크기를 바꿀 수 있습니다.
- **터미널 복사와 붙여넣기.** Ctrl+C는 선택한 내용을 복사하고 선택이 없으면 중단하며, Ctrl+V나 Shift+Insert로 붙여 넣고, 오른쪽 클릭으로 복사하거나 붙여 넣습니다.
- **Claude 모델 버전.** 모델 메뉴는 채팅이 실제로 실행한 버전(예: Opus 5.5)으로 Claude 모델을 표시합니다.
- **내 색상.** 기본값인 완전한 검정의 다크 테마와 따뜻한 라이트 테마. Settings > Appearance에서 각각의 프리셋, 배경, 글자, 강조 색과 글꼴 크기를 고릅니다.
- **대기 중인 메시지.** 에이전트가 일하는 동안 보낸 메시지는 채팅 끝에서 기다립니다. 그 자리에서 바로 보내거나, 고치거나, 지울 수 있습니다.
- **알림.** 채팅 이름과 에이전트가 한 말의 첫 부분을 보여 주며, 휴대폰으로는 암호화해 보냅니다. 받을 알림을 고르고 방해 금지 시간을 정할 수 있습니다.
- **Android에서 연결 유지.** 선택 기능입니다. 에이전트가 일하는 동안 연결을 유지하고, 누가 일하고 누가 나를 기다리는지 작은 알림으로 알려 줍니다.
- **에이전트 습관.** 긴 작업 전에 한도를 확인하고 풀 리퀘스트 전에 증거를 첨부하도록 모든 에이전트에 요청합니다. 전체 또는 프로젝트별로 설정합니다.
- **모든 제공자의 정확한 한도.** Settings > Agents의 각 에이전트 카드에 Claude, Codex, Antigravity마다 스위치가 하나씩 있습니다.
- **셸 선택.** 작업 공간 터미널을 PowerShell, 명령 프롬프트, Git Bash, WSL 배포판 또는 `/etc/shells`의 아무 셸로 엽니다.
- **Discord 봇.** `/noyce` 명령과 Approve, Deny 버튼으로 Discord에서 요청을 받습니다. 두 컴퓨터가 봇 토큰을 공유하면 한 대만 응답합니다. 봇 역할을 멘션해도 되고, 응답하지 않은 메시지는 이유와 함께 기록됩니다.
- **모든 봇의 기본값.** Default로 둔 모든 봇에 쓸 에이전트, 모델, 사고 수준을 하나로 정합니다.
- **환경별 로그인.** 이 컴퓨터와 각 WSL 배포판은 저마다 Claude 로그인(그 배포판에 로그인 동기화를 켠 경우는 제외)과 장기 토큰을 따로 가집니다. 봇과 일정은 시작 전에 에이전트가 로그인되어 있는지 확인하고, 아니면 해결 방법을 알려 줍니다.
- **로그인 동기화.** Settings > Machines에서 켜기 전까지는 꺼져 있습니다. 고른 Claude Code, Codex, OpenCode 로그인을 SSH 머신, WSL 배포판, 그리고 20자리 코드를 입력해 승인한, Noyce가 실행 중인 다른 컴퓨터에서 똑같이 유지합니다. 컴퓨터 사이에서는 계정을 거쳐 종단 간 암호화되어 전달됩니다. SSH 머신이나 WSL에서 갱신된 Codex와 Claude Code 로그인은 같은 계정일 때만 돌아오고, 그곳에서 갱신된 OpenCode 로그인은 가져오지 않습니다. 이 컴퓨터에서 갱신된 로그인은 항상 그곳으로 보내집니다.
- **Codex의 MCP 도구 승인.** Codex 프로토콜 채팅에서 MCP 도구를 실행하려는 Codex의 요청이 데스크톱과 휴대폰에 승인 카드로 표시됩니다.
- **휴대폰의 오프라인 채팅.** 휴대폰은 최근 채팅 30개를 암호화해 보관하므로 데스크톱이 꺼져 있어도 읽을 수 있습니다.
- **미디어 플레이어.** 재생 중인 항목을 상태 표시줄에서 보고 제어합니다. Spotify를 연결하면 대기열, 기기, 라이브러리도 쓸 수 있습니다.

</details>

## 지원하는 에이전트

Noyce는 설치되어 있는 공식 CLI를 실행합니다. 각 에이전트에서 무엇이 되는지는 CLI 버전, 로그인 상태, 제공업체 요금제에 따라 달라집니다.

<p align="center"><b>Claude Code</b> &middot; <b>Codex</b> &middot; <b>Antigravity</b> &middot; <b>OpenCode</b> &middot; PATH에 있는 모든 CLI 에이전트</p>

| 에이전트 | 세션, 사용량, 한도 | 실행과 재개 | 원격 승인 | 인수인계 대상 |
| :--- | :--- | :--- | :--- | :--- |
| **Claude Code** | 예 | 예 | 예 | 예 |
| **Codex** | 예 | 예 | 프로토콜 모드를 켠 경우 | 예 |
| **Antigravity** | 예 | 예 | 프로토콜 모드를 켠 경우 | 예 |
| **OpenCode** | 로그 어댑터 | 런처 | 미지원 | 미지원 |
| **그 밖의 CLI** | 아니요 | 터미널 에이전트(자신의 worktree에서 실행) | 아니요 | 아니요 |

승인은 제공업체가 노출하는 범위에 따라 달라집니다. 에이전트를 관찰할 수 있다고 해서 호스트 제어, 전체 기록, 모델 전환, 한도 확인이 보장되는 것은 아니므로 사용하는 CLI 버전으로 직접 시험해 보세요.

## 플랫폼

| 플랫폼 | 배포 형태 | 검증 위치 |
| :--- | :--- | :--- |
| **Windows x64** | `Noyce-Setup.exe`, zip, npm, Scoop | CI (설치, 재설치, 제거 포함) |
| **Windows arm64** | `Noyce-Setup-arm64.exe`, 포터블 zip, CLI zip, npm, Scoop | Windows on ARM 러너의 CI (설치, 재설치, 제거 포함) |
| **macOS** (Apple 실리콘, Intel) | `Noyce-<version>-arm64.dmg`, `Noyce-<version>-x64.dmg`, zip, CLI, npm | CI 빌드와 패키지 스모크 테스트 |
| **Linux x64** | `noyce-desktop_<version>_amd64.deb`, zip, CLI, npm | CI 빌드와 패키지 스모크 테스트 |
| **Linux arm64** | CLI, npm | CI 네이티브 빌드 |
| **Android 8+** | APK | 데스크톱 앱과 페어링 |

## 개인정보와 신뢰

- **루프백만 사용.** 로컬 서버는 `127.0.0.1`에 바인딩하며 bearer 토큰과 `Host`, `Origin` 검사를 요구합니다.
- **텔레메트리 없음.** 분석도, 자동 전송도 없습니다. `noyce doctor --network`가 업데이트 확인, 선택 사항인 제공업체 한도 갱신, 선택 사항인 암호화 릴레이 등 모든 외부 엔드포인트를 보여 줍니다.
- **민감 정보를 가린 기록.** 활동 요약은 저장되기 전에 민감 정보가 가려집니다. 노출을 줄여 주지만 기밀성을 보장하지는 않습니다. 에이전트가 소유한 로그는 읽기 전용입니다.
- **스스로 권한을 올리지 않음.** Noyce는 Skip all permissions로 설정한 프로젝트에서만 `--dangerously-skip-permissions`(Claude Code, Antigravity)나 `--dangerously-bypass-approvals-and-sandbox`(Codex)를 넘기며, 자동 재개, 예약 작업, 봇 실행에서는 절대 넘기지 않습니다.
- **정직한 숫자.** 모든 토큰 수, 비용, 한도는 어떻게 측정했는지와 함께 저장됩니다. 추정치는 쉬운 말로 그렇다고 알려 주고, 에이전트가 보고하지 않는 값은 보고되지 않음으로 표시합니다.
- **암호화된 원격 접속.** 휴대폰과 브라우저 접속은 종단간 암호화 릴레이를 거칩니다. 독립적인 보안 검토는 아직 받지 않았습니다.

## 다른 도구와의 비교

비슷한 오픈 소스 도구와의 기능 비교입니다. 기능은 자주 바뀌므로 각 행을 믿기 전에 해당 프로젝트를 직접 확인하세요.

| 기능 | Noyce | ccusage | CodexBar | Happy | Vibe Kanban |
| :--- | :--- | :--- | :--- | :--- | :--- |
| 에이전트 로그에서 사용량과 비용 집계 | 예 | 예 | 예 | 아니요 | 일부 |
| 실시간 한도 구간 | 예 | 일부 | 예 | 아니요 | 아니요 |
| 에이전트 실행과 재개 | 예 | 아니요 | 아니요 | 일부 | 예 |
| 한도가 소진되면 다른 에이전트로 인수인계 | 예 | 아니요 | 아니요 | 아니요 | 아니요 |
| 휴대폰 또는 브라우저 원격 제어(종단간 암호화) | 예 | 아니요 | 아니요 | 예 | 일부 |
| Windows와 Linux | 예 | 예 | macOS 중심 | 다름 | 예 |

Noyce는 단일 목적 도구보다 새로운 제품이며, 원격 접속과 인수인계 경로는 실사용 경험이 더 적습니다. 자세한 내용은 다음 문서를 참고하세요: [docs/comparison.md](../../docs/comparison.md).

## 자주 묻는 질문

<details>
<summary><b>계정이 필요한가요?</b></summary>

아니요. Noyce는 계정 없이 시작합니다. 에이전트 CLI에는 직접 로그인해야 합니다. Noyce 계정은 휴대폰과 브라우저 원격 접속에만 필요합니다.

</details>

<details>
<summary><b>어떤 에이전트가 동작하나요?</b></summary>

Claude Code, Codex, Antigravity는 완전하게 지원합니다. OpenCode에는 로그 어댑터와 런처가 있습니다. PATH에 있는 그 밖의 CLI는 자신의 worktree에서 터미널 에이전트로 실행되며, 구조화된 채팅, 사용량, 한도, 재개, 인수인계는 없습니다.

</details>

<details>
<summary><b>내 코드가 어딘가로 전송되나요?</b></summary>

Noyce 자체에는 텔레메트리가 없고 상태를 `~/.noyce`에 보관합니다. 에이전트 CLI는 평소처럼 각자의 제공업체와 통신합니다. `noyce doctor --network`를 실행하면 Noyce가 만들 수 있는 모든 연결을 볼 수 있습니다.

</details>

<details>
<summary><b>터미널에서 에이전트를 실행하는 것과 무엇이 다른가요?</b></summary>

각 에이전트가 자신의 worktree, 브랜치, 터미널을 갖고, diff 검토, 풀 리퀘스트, 사용량과 한도, 인수인계, 휴대폰 원격 제어를 하나의 앱에서 쓸 수 있습니다. 에이전트는 그대로 공식 CLI입니다.

</details>

<details>
<summary><b>설치할 때 Windows나 macOS가 경고를 띄웁니다.</b></summary>

Windows 설치 프로그램에는 Authenticode 서명이 없고 macOS 앱은 공증되지 않았습니다. 릴리스마다 SHA-256 체크섬을 공개하므로 파일을 직접 검증할 수 있습니다.

</details>

<details>
<summary><b>내 데이터는 어디에 저장되나요?</b></summary>

`~/.noyce` 또는 `NOYCE_HOME`에 지정한 폴더입니다. `~/.claude`, `~/.codex`, `~/.gemini`에 있는 에이전트 로그는 읽기만 합니다.

</details>

<details>
<summary><b>문제는 어떻게 신고하나요?</b></summary>

상태 표시줄의 깃발 버튼을 쓰거나 [이슈](https://github.com/NoyceDev/noyce/issues/new/choose)를 열어 주세요. 개인 프롬프트, 코드, 키가 들어 있는 원본 에이전트 로그는 붙여 넣지 마세요.

</details>

## 커뮤니티

- 질문이나 아이디어는 [Discussions](https://github.com/NoyceDev/noyce/discussions)에 남겨 주세요.
- 버그 신고나 기능 요청은 [Issues](https://github.com/NoyceDev/noyce/issues/new/choose)에, 새 에이전트는 어댑터 요청 양식으로 요청할 수 있습니다.
- 첫 작업은 [good first issues](https://github.com/NoyceDev/noyce/contribute)에서 찾아보세요.

## 기여하기

기여를 환영합니다. [docs/CONTRIBUTING.md](../CONTRIBUTING.md)(DCO 서명 필요), [SECURITY.md](../../SECURITY.md), [CODE_OF_CONDUCT.md](../../CODE_OF_CONDUCT.md)를 읽어 주세요. 비즈니스 로직은 `crates/` 아래의 Rust에, 앱은 `web/`와 `apps/desktop/` 아래의 TypeScript에 있습니다.

<details>
<summary>개발 명령어</summary>

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
cd web && npm ci && npm test
```

</details>

## 아키텍처

<details>
<summary>crate 구성</summary>

의존 방향: `core` <- `adapters`, `store`, `platform`, `pty` <- `ingest` <- `daemon` <- `cli`.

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

## 라이선스

Noyce는 [Apache License 2.0](../../LICENSE)으로 배포됩니다. 이름과 로고에는 [TRADEMARKS.md](../../TRADEMARKS.md)가 적용됩니다.
