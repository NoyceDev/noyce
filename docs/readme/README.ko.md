<!-- README.md를 2027-01-01(v2.7.0) 기준으로 번역했습니다. 기준 문서는 영어 README입니다. -->

<h1 align="center"><img src="media/logo.svg" alt="Noyce logo" width="56" align="absmiddle"> Noyce</h1>

<p align="center"><a href="https://noyce.dev"><picture><source srcset="media/hero.webp" type="image/webp"><img src="media/hero.poster.jpg" alt="한 에이전트가 한도에 도달하면 다음 에이전트가 이어받습니다. Noyce에서 Claude Code의 한도가 거의 끝났다는 알림에 Switch to Codex가 나오고, 한 번 누르면 같은 채팅이 Codex로 이어진다" width="960"></picture></a></p>

<p align="center"><b><a href="https://github.com/NoyceDev/noyce/releases/latest">다운로드</a></b> &middot; <b><a href="https://noyce.dev/demo">데모 써 보기</a></b> &middot; <a href="https://noyce.dev">웹사이트</a> &middot; <a href="https://noyce.dev/docs">문서</a> &middot; <a href="https://noyce.dev/changelog">변경 기록</a> &middot; <a href="https://discord.gg/PbGx9hz766">Discord</a></p>

<p align="center">
  <a href="https://github.com/NoyceDev/noyce/releases/latest"><img src="https://img.shields.io/github/v/release/NoyceDev/noyce?color=8CB518" alt="Latest release"></a>
  <a href="https://github.com/NoyceDev/noyce/releases"><img src="https://img.shields.io/github/downloads/NoyceDev/noyce/total?color=8CB518" alt="Downloads"></a>
  <a href="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml"><img src="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="https://discord.gg/PbGx9hz766"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Join the Noyce Discord"></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-444" alt="Platforms: Windows, macOS, Linux, Android">
</p>

<p align="center"><sub><a href="https://github.com/NoyceDev/noyce/blob/main/README.md">English</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.zh-CN.md">简体中文</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ja.md">日本語</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.es.md">Español</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.pt-BR.md">Português (Brasil)</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ko.md">한국어</a></sub></p>

Noyce, the open-source Agentic Development Environment(오픈 소스 에이전트 개발 환경)는 이미 쓰고 있는 코딩 에이전트를 실행하는 무료 데스크톱 앱입니다. Claude Code, Codex, Antigravity, OpenCode와 그 밖의 CLI 에이전트를 지원합니다.

## 한 에이전트의 한도가 끝나면 다른 에이전트가 이어받습니다

Noyce는 에이전트의 한도를 지켜봅니다. Claude Code의 한도가 거의 끝나면 한 번 눌러 채팅을 Codex로 옮깁니다. 남은 일, 결정한 내용, 바뀐 파일도 함께 넘어갑니다. 복사할 것도, 다시 설명할 것도 없습니다.

<p align="center"><img src="media/handoff.png" alt="Codex로 넘어간 같은 채팅. 작업, 바뀐 파일 두 개, 남은 일을 이어받아 빠진 테스트를 작성하고 있다" width="960"></p>

## 에이전트를 나란히

에이전트마다 자기 Git worktree(자기 브랜치에 있는 코드 사본)를 주면 같은 파일을 함께 편집하지 않습니다.

<p align="center"><img src="media/side-by-side.png" alt="Noyce에 채팅 세 개가 나란히 있다. Claude Code는 결제 흐름, Codex는 불안정한 테스트, Antigravity는 배포 파이프라인을 맡고 있다" width="960"></p>

## 채팅 옆에서 diff 검토

댓글을 달 수 있는 diff, Git, 풀 리퀘스트가 채팅 옆에 있습니다. 줄에 댓글을 달아 에이전트에게 보내세요.

<p align="center"><picture><source srcset="media/diff.webp" type="image/webp"><img src="media/diff.poster.jpg" alt="Noyce에서 바뀐 파일. 16번째 줄에 댓글을 달아 에이전트에게 보낸다" width="960"></picture></p>

## Jake를 소개합니다

친구에게 보내듯 컴퓨터나 휴대폰에서 Jake에게 메시지를 보내세요. Jake가 일을 맡아 에이전트에게 시키고, 다 되면 알려 줍니다.

> Codex에게 계획을 확인하게 하고, 그다음 Antigravity에게 Mac mini에서 만들게 해 줘.

- **티켓을 맡습니다.** Linear, GitHub, GitLab, Jira의 티켓이든, 그냥 말로 한 부탁이든 됩니다. 에이전트, 모델, 컴퓨터를 직접 정해도 되고 맡겨도 됩니다.
- **자리를 비운 동안에도 일합니다.** 규칙을 한 번 정해 두면 맞는 티켓을 스스로 시작합니다. 막히면 멈추고 이유를 알려 줍니다.
- **작은 일도 챙깁니다.** 알림, 타이머, 목록은 물론이고, 연결하면 캘린더와 메일도 챙깁니다.
- **추가 비용이 없습니다.** Jake는 이미 가지고 있는 에이전트로 생각하고, 그 일은 해당 에이전트의 한도에 포함됩니다. 컴퓨터 중 한 대는 켜져 있어야 합니다.

[Jake 더 알아보기](https://noyce.dev/jake)

## 허락 없이는 아무것도 나가지 않습니다

Jake는 푸시, 병합, 삭제, 댓글, 전송 전에 물어보고, 무엇이 나가는지 그대로 읽을 수 있습니다. 작업 종류별로 하나씩 맡길 수도 있습니다. 메일은 항상 물어봅니다.

## 모든 에이전트를, 모든 컴퓨터에서

- **컴퓨터가 있는 곳이면 어디서나.** 이 컴퓨터, WSL, SSH로 접속하는 모든 머신에서 됩니다.
- **휴대폰에서도.** 종단 간 암호화된 연결로 지켜보고, 답하고, 승인합니다.

[Noyce가 하는 모든 일](../FEATURES.md)(영어)에 항목마다 클립이 있습니다.

## 다운로드

마지막 확인: 2026-12-31 (v2.7.0)

| 플랫폼 | Noyce 받기 |
| :--- | :--- |
| **macOS, Linux** (경고 없음) | `curl -fsSL https://noyce.dev/downloads/install.sh \| bash`, 그다음 `noyce console`로 브라우저에서 Noyce를 엽니다 |
| **모든 플랫폼** (경고 없음) | `npm install -g @noycedev/cli`, 그다음 `noyce console` |
| **Homebrew** (macOS, Linux) | `brew install noycedev/noyce/noyce`, 그다음 `noyce console` |
| **Scoop** (Windows 데스크톱 앱) | `scoop bucket add noyce https://github.com/NoyceDev/scoop-noyce`, 그다음 `scoop install noyce` |
| **Windows** | [Noyce-Setup.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup.exe) (x64), [Noyce-Setup-arm64.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup-arm64.exe) (Windows on ARM, ARM64용 네이티브 빌드). 사용자 단위 설치, 관리자 권한 불필요, 자동 업데이트 |
| **macOS 데스크톱 앱** | `Noyce-<version>-arm64.dmg` (Apple 실리콘), `Noyce-<version>-x64.dmg` (Intel), 받는 곳: [다운로드 페이지](https://noyce.dev/downloads) |
| **Linux 데스크톱 앱** | `noyce-desktop_<version>_amd64.deb`, `Noyce-linux-x64-<version>.zip`, 받는 곳: [다운로드 페이지](https://noyce.dev/downloads) |
| **Android** | `noyce-android-<version>.apk` (Android 8 이상, 브라우저가 물어보면 설치를 허용하세요) |
| **CLI 압축 파일** | 릴리스 페이지의 CLI 압축 파일과 `SHA256SUMS` |

모든 파일과 SHA-256 체크섬은 다음 페이지에 나열되어 있습니다: [noyce.dev/downloads](https://noyce.dev/downloads).

데스크톱 설치 프로그램에는 Apple이나 Microsoft 인증서 서명이 없습니다. 모든 릴리스는 태그가 붙은 소스로 공개 CI에서 빌드하고 체크섬을 공개하며, 설치 스크립트와 npm에서는 경고가 나오지 않습니다. 내려받은 설치 프로그램을 처음 열 때 macOS나 Windows가 한 번 확인을 요청합니다. 방법과 파일을 먼저 확인하는 법은 [Noyce 처음 열기](https://noyce.dev/docs/install-unsigned)에 있습니다.

<details>
<summary>자동 설치, 체크섬, WSL</summary>

```powershell
# Windows (PowerShell)
irm https://noyce.dev/downloads/install.ps1 | iex

# 자동 설치 (Windows on ARM용 Noyce-Setup-arm64.exe도 같은 옵션을 사용합니다)
Noyce-Setup.exe /VERYSILENT /TASKS="desktopicon,addtopath"
```

Windows 설치 프로그램에는 Authenticode 서명이 없어서 SmartScreen이 경고할 수 있습니다. 경고가 나오면 More info를 고른 다음 Run anyway를 고르세요. macOS 앱은 공증되지 않아 macOS가 Noyce가 손상되었거나 확인할 수 없다고 할 수 있습니다. 시스템 설정 > 개인정보 보호 및 보안에서 허용하거나 `xattr -dr com.apple.quarantine /Applications/Noyce.app`을 실행하세요. 모든 단계는 [Noyce 처음 열기](https://noyce.dev/docs/install-unsigned)에 있습니다. 데스크톱 앱은 Windows(x64와 ARM64), macOS, Linux에서 스스로 업데이트됩니다. Windows on ARM용 데스크톱 앱(Noyce-Setup-arm64.exe)은 ARM64용으로 네이티브 빌드되어 x64 에뮬레이션 없이 실행됩니다. Windows에서는 실행 중인 WSL 배포판을 읽어 그 안에서 에이전트를 실행합니다. 업데이트하거나 다시 설치해도 데이터는 `~/.noyce`에 그대로 남습니다.

</details>

## 빠른 시작

1. `claude`, `codex`, `agy`, `opencode` 같은 에이전트 CLI를 하나 이상 직접 설치하고 로그인합니다.
2. 데스크톱 앱에서 Noyce를 실행하거나, `noyce console`을 실행해 브라우저에서 엽니다. 로컬 데몬은 `127.0.0.1`에만 바인딩합니다.
3. 프로젝트 폴더나 저장소와 에이전트를 고르고, 처음 실행할 때 나오는 안내는 작업 공간 터미널에서 마친 뒤 채팅을 시작합니다.
4. `noyce doctor`를 실행해 감지된 CLI, 로그 폴더, 모든 외부 연결을 확인합니다.

Noyce는 새 프로젝트이고 빠르게 바뀝니다. 문제가 생기면 [이슈를 열거나](https://github.com/NoyceDev/noyce/issues/new/choose) [Discord](https://discord.gg/PbGx9hz766)에서 알려 주세요.

## 지원하는 에이전트

Noyce는 설치되어 있는 공식 CLI를 실행합니다. 각 에이전트에서 무엇이 되는지는 CLI 버전, 로그인 상태, 제공업체 요금제에 따라 달라집니다.

<p align="center"><b>Claude Code</b> &middot; <b>Codex</b> &middot; <b>Antigravity</b> &middot; <b>OpenCode</b> &middot; PATH에 있는 모든 CLI 에이전트</p>

| 에이전트 | 세션, 사용량, 한도 | 실행과 재개 | 원격 승인 | 인수인계 대상 | 다음 메시지 제안 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Claude Code** | 예 | 예 | 예 | 예 | 예, 메시지 상자에 표시 |
| **Codex** | 예 | 예 | 프로토콜 모드를 켠 경우 | 예 | 에이전트가 만들지 않음 |
| **Antigravity** | 예 | 예 | 프로토콜 모드를 켠 경우 | 예 | 에이전트가 만들지 않음 |
| **OpenCode** | 로그 어댑터 | 런처 | 미지원 | 미지원 | 미지원 |
| **그 밖의 CLI** | 아니요 | 터미널 에이전트(자신의 worktree에서 실행) | 아니요 | 아니요 | 아니요 |

승인은 제공업체가 노출하는 범위에 따라 달라집니다. 에이전트를 관찰할 수 있다고 해서 호스트 제어, 전체 기록, 모델 전환, 한도 확인이 보장되는 것은 아니므로 사용하는 CLI 버전으로 직접 시험해 보세요.

## 처음부터 비공개로 설계

- **내 컴퓨터에서 실행됩니다.** 시작하는 데 계정이 필요 없습니다. 로컬 서버는 `127.0.0.1`에만 바인딩하고, 데이터는 `~/.noyce`에 남습니다.
- **텔레메트리 없음.** 분석도, 자동 전송도 없습니다. `noyce doctor --network`가 Noyce가 할 수 있는 모든 연결을 보여 줍니다.
- **로그인은 그대로 내 것입니다.** 에이전트는 직접 로그인한 공식 CLI입니다. Noyce는 장기 Claude 토큰을 저장하거나 로그인 동기화를 켰을 때만 로그인 정보를 저장합니다.
- **스스로 권한을 올리지 않습니다.** 에이전트의 권한 확인을 건너뛸지는 프로젝트마다 직접 정하며, 예약 작업이나 봇, Jake가 켜는 일은 없습니다.
- **원격은 종단 간 암호화됩니다.** 릴레이는 내용을 읽을 수 없습니다. 독립적인 보안 검토는 아직 받지 않았습니다.

자세한 내용은 [플랫폼 지원](../PLATFORMS.md)과 [원격 위협 모델](../remote-threat-model.md)(모두 영어)에 있습니다.

## 기여하기

질문과 아이디어는 [Discussions](https://github.com/NoyceDev/noyce/discussions)로, 버그와 요청은 [Issues](https://github.com/NoyceDev/noyce/issues/new/choose)로 보내 주세요. [처음 하기 좋은 이슈](https://github.com/NoyceDev/noyce/contribute)도 있습니다. 풀 리퀘스트 전에 [docs/CONTRIBUTING.md](../CONTRIBUTING.md)(DCO 서명 필요), [SECURITY.md](../../SECURITY.md), [CODE_OF_CONDUCT.md](../../CODE_OF_CONDUCT.md)를 읽어 주세요. 핵심은 `crates/`의 Rust이고, 앱은 `web/`과 `apps/desktop/`의 TypeScript입니다. 전체 지도는 [AGENTS.md](../../AGENTS.md)에 있습니다.

## 라이선스

Noyce는 [Apache License 2.0](../../LICENSE)으로 배포됩니다. 이름과 로고에는 [TRADEMARKS.md](../../TRADEMARKS.md)가 적용됩니다.
