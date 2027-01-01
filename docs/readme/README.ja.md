<!-- README.md を 2027-01-01 (v2.7.0) に翻訳しました。正式な内容は英語版 README です。 -->

<h1 align="center"><img src="media/logo.svg" alt="Noyce logo" width="56" align="absmiddle"> Noyce</h1>

<p align="center"><a href="https://noyce.dev"><picture><source srcset="media/hero.webp" type="image/webp"><img src="media/hero.poster.jpg" alt="1 つのエージェントが上限に達したら、次のエージェントが続けます。Noyce で Claude Code の残りが少ないという通知に Switch to Codex が表示され、1 回押すと同じチャットが Codex で続く" width="960"></picture></a></p>

<p align="center"><b><a href="https://github.com/NoyceDev/noyce/releases/latest">ダウンロード</a></b> &middot; <b><a href="https://noyce.dev/demo">デモを試す</a></b> &middot; <a href="https://noyce.dev">ウェブサイト</a> &middot; <a href="https://noyce.dev/docs">ドキュメント</a> &middot; <a href="https://noyce.dev/changelog">変更履歴</a> &middot; <a href="https://discord.gg/PbGx9hz766">Discord</a></p>

<p align="center">
  <a href="https://github.com/NoyceDev/noyce/releases/latest"><img src="https://img.shields.io/github/v/release/NoyceDev/noyce?color=8CB518" alt="Latest release"></a>
  <a href="https://github.com/NoyceDev/noyce/releases"><img src="https://img.shields.io/github/downloads/NoyceDev/noyce/total?color=8CB518" alt="Downloads"></a>
  <a href="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml"><img src="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="https://discord.gg/PbGx9hz766"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Join the Noyce Discord"></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-444" alt="Platforms: Windows, macOS, Linux, Android">
</p>

<p align="center"><sub><a href="https://github.com/NoyceDev/noyce/blob/main/README.md">English</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.zh-CN.md">简体中文</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ja.md">日本語</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.es.md">Español</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.pt-BR.md">Português (Brasil)</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ko.md">한국어</a></sub></p>

Noyce, the open-source Agentic Development Environment(オープンソースのエージェント開発環境)は、すでに使っているコーディングエージェントを動かす無料のデスクトップアプリです。対応するのは Claude Code、Codex、Antigravity、OpenCode と、その他の CLI エージェントです。

## 1 つのエージェントが上限に達しても、別のエージェントが続けます

Noyce はエージェントの上限を見守ります。Claude Code の残りが少なくなったら、1 回押すだけでチャットが Codex に移ります。残っていること、決まったこと、変更されたファイルも一緒です。コピーも説明のやり直しも要りません。

<p align="center"><img src="media/handoff.png" alt="同じチャットが Codex に移ったところ。タスク、変更された 2 つのファイル、残っている作業を引き継ぎ、足りないテストを書いている" width="960"></p>

## エージェントを並べて動かす

エージェントごとに専用の Git worktree(専用のブランチにあるコードのコピー)を用意すれば、同じファイルを編集し合うことはありません。

<p align="center"><img src="media/side-by-side.png" alt="Noyce で 3 つのチャットが並んでいる。Claude Code は決済フロー、Codex は不安定なテスト、Antigravity はデプロイのパイプラインを担当" width="960"></p>

## チャットの隣で差分をレビュー

コメント付きの差分、Git、プルリクエストがチャットの隣にあります。行にコメントして、エージェントに送れます。

<p align="center"><picture><source srcset="media/diff.webp" type="image/webp"><img src="media/diff.poster.jpg" alt="Noyce で変更されたファイル。16 行目にコメントを付けて、エージェントに送る" width="960"></picture></p>

## Jake の紹介

友だちに送るように、コンピューターやスマートフォンから Jake にメッセージを送ってください。Jake が仕事を引き受け、あなたのエージェントに作業させ、できたら知らせます。

> Codex に計画を確認させて、そのあと Antigravity に Mac mini で作らせて。

- **チケットを引き受けます。** Linear、GitHub、GitLab、Jira のチケットでも、あなたの言葉だけでも大丈夫です。エージェント、モデル、コンピューターは指定しても、任せてもかまいません。
- **離れている間も働きます。** ルールを一度決めておけば、当てはまるチケットに自分で取りかかります。行き詰まったら止まって、理由を伝えます。
- **細かいことも引き受けます。** リマインダー、タイマー、リスト。接続すればカレンダーとメールも扱います。
- **追加の費用はかかりません。** Jake はあなたがすでに持っているエージェントで考え、その作業はそのエージェントの上限に含まれます。あなたのコンピューターが 1 台は起動している必要があります。

[Jake についてもっと見る](https://noyce.dev/jake)

## あなたの「はい」なしには何も出ていきません

Jake は、プッシュ、マージ、削除、コメント、送信の前に必ず確認し、あなたは外に出る内容をそのまま読めます。アクションの種類ごとに、1 つずつ任せることもできます。メールは必ず確認します。

## すべてのエージェントを、すべてのコンピューターで

- **コンピューターがある場所ならどこでも。** このコンピューター、WSL、SSH で接続できるマシンで動きます。
- **スマートフォンから。** エンドツーエンド暗号化された接続で、様子を見て、答えて、承認できます。

[Noyce でできることの一覧](../FEATURES.md)(英語)には、それぞれのクリップがあります。

## ダウンロード

最終確認: 2026-12-31 (v2.7.0)

| プラットフォーム | Noyce を入手 |
| :--- | :--- |
| **macOS, Linux** (警告なし) | `curl -fsSL https://noyce.dev/downloads/install.sh \| bash`、続けて `noyce console` でブラウザーに Noyce が開きます |
| **すべてのプラットフォーム** (警告なし) | `npm install -g @noycedev/cli`、続けて `noyce console` |
| **Homebrew** (macOS, Linux) | `brew install noycedev/noyce/noyce`、続けて `noyce console` |
| **Scoop** (Windows デスクトップアプリ) | `scoop bucket add noyce https://github.com/NoyceDev/scoop-noyce`、続けて `scoop install noyce` |
| **Windows** | [Noyce-Setup.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup.exe) (x64), [Noyce-Setup-arm64.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup-arm64.exe) (Windows on ARM、ARM64 向けのネイティブビルド)。ユーザー単位のインストールで管理者権限は不要、更新は自動 |
| **macOS デスクトップアプリ** | `Noyce-<version>-arm64.dmg` (Apple シリコン), `Noyce-<version>-x64.dmg` (Intel), 入手先: [ダウンロードページ](https://noyce.dev/downloads) |
| **Linux デスクトップアプリ** | `noyce-desktop_<version>_amd64.deb`, `Noyce-linux-x64-<version>.zip`, 入手先: [ダウンロードページ](https://noyce.dev/downloads) |
| **Android** | `noyce-android-<version>.apk` (Android 8 以降。ブラウザーで求められたらインストールを許可してください) |
| **CLI アーカイブ** | リリースページの CLI アーカイブと `SHA256SUMS` |

各ファイルの SHA-256 チェックサムは次のページに掲載しています: [noyce.dev/downloads](https://noyce.dev/downloads).

デスクトップ版のインストーラーには Apple や Microsoft の証明書による署名がありません。各リリースは、タグ付きのソースから公開 CI でビルドされ、チェックサムも公開されています。インストールスクリプトと npm では警告は出ません。ダウンロードしたインストーラーを初めて開くときは、macOS や Windows が一度だけ確認を求めます。手順と、先にファイルを確かめる方法は [Noyce を初めて開く](https://noyce.dev/docs/install-unsigned) にあります。

<details>
<summary>サイレントインストール、チェックサム、WSL</summary>

```powershell
# Windows (PowerShell)
irm https://noyce.dev/downloads/install.ps1 | iex

# サイレントインストール (Windows on ARM の Noyce-Setup-arm64.exe も同じオプションを使えます)
Noyce-Setup.exe /VERYSILENT /TASKS="desktopicon,addtopath"
```

Windows のインストーラーにはAuthenticode 署名がないため、SmartScreen が警告を出すことがあります。警告が出たら More info、続けて Run anyway を選びます。macOS アプリは公証されていないため、macOS が Noyce は壊れている、または検証できないと表示することがあります。システム設定 > プライバシーとセキュリティで許可するか、`xattr -dr com.apple.quarantine /Applications/Noyce.app` を実行してください。すべての手順は [Noyce を初めて開く](https://noyce.dev/docs/install-unsigned) にあります。デスクトップアプリは Windows (x64 と ARM64)、macOS、Linux で自動的に更新されます。Windows on ARM 版のデスクトップアプリ (Noyce-Setup-arm64.exe) は ARM64 向けにネイティブビルドされているため、x64 エミュレーションなしで動作します。Windows では、実行中の WSL ディストリビューションを読み取り、その中でエージェントを起動します。更新や再インストールをしてもデータは `~/.noyce` に残ります。

</details>

## クイックスタート

1. `claude`、`codex`、`agy`、`opencode` など、エージェント CLI を少なくとも 1 つ自分でインストールしてサインインします。
2. デスクトップアプリから Noyce を起動するか、`noyce console` を実行してブラウザーで開きます。ローカルのデーモンは `127.0.0.1` にだけバインドします。
3. プロジェクトのフォルダーかリポジトリと、エージェントを選び、初回のプロンプトをワークスペースターミナルで済ませて、チャットを始めます。
4. `noyce doctor` を実行して、検出された CLI、ログフォルダー、すべての外向き接続を確認します。

Noyce はまだ新しく、急速に変化しています。問題があれば [issue を作成](https://github.com/NoyceDev/noyce/issues/new/choose)するか、[Discord](https://discord.gg/PbGx9hz766) でお知らせください。

## 対応エージェント

Noyce はインストール済みの公式 CLI を実行します。各エージェントで何ができるかは、CLI のバージョン、サインイン状態、プロバイダーのプランによって変わります。

<p align="center"><b>Claude Code</b> &middot; <b>Codex</b> &middot; <b>Antigravity</b> &middot; <b>OpenCode</b> &middot; PATH 上の任意の CLI エージェント</p>

| エージェント | セッション、使用量、上限 | 起動と再開 | リモート承認 | 引き継ぎ先 | 次のメッセージの提案 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Claude Code** | はい | はい | はい | はい | はい(メッセージ欄に表示) |
| **Codex** | はい | はい | プロトコルモードを有効にした場合 | はい | エージェントが作成しません |
| **Antigravity** | はい | はい | プロトコルモードを有効にした場合 | はい | エージェントが作成しません |
| **OpenCode** | ログアダプター | ランチャー | 未対応 | 未対応 | 未対応 |
| **その他の CLI** | いいえ | ターミナルエージェント(専用の worktree で動作) | いいえ | いいえ | いいえ |

承認はプロバイダーが公開している内容に左右されます。エージェントを観察できても、ホスト制御、完全な履歴、モデル切り替え、上限の把握までは保証されません。お使いの CLI バージョンで試してください。

## 設計からプライベート

- **あなたのコンピューターで動きます。** 始めるのにアカウントは要りません。ローカルのサーバーは `127.0.0.1` にだけバインドし、データは `~/.noyce` に残ります。
- **テレメトリなし。** アクセス解析も自動送信もありません。`noyce doctor --network` で、Noyce が行える接続をすべて確認できます。
- **サインインはあなたのもの。** エージェントは、あなた自身がサインインした公式 CLI です。Noyce がサインイン情報を保存するのは、Claude の長期トークンを保存したときか、サインインの同期をオンにしたときだけです。
- **勝手に権限を上げません。** エージェントの許可の確認を省くかどうかは、プロジェクトごとにあなたが決めます。スケジュール、ボット、Jake がオンにすることはありません。
- **リモートはエンドツーエンドで暗号化されます。** リレーは内容を読めません。独立したセキュリティレビューはまだ受けていません。

詳しくは [プラットフォームの対応状況](../PLATFORMS.md) と [リモートの脅威モデル](../remote-threat-model.md)(どちらも英語)をご覧ください。

## コントリビュート

質問やアイデアは [Discussions](https://github.com/NoyceDev/noyce/discussions)、不具合や要望は [Issues](https://github.com/NoyceDev/noyce/issues/new/choose) へどうぞ。[最初に取り組みやすい課題](https://github.com/NoyceDev/noyce/contribute)もあります。プルリクエストの前に [docs/CONTRIBUTING.md](../CONTRIBUTING.md)(DCO のサインオフが必要です)、[SECURITY.md](../../SECURITY.md)、[CODE_OF_CONDUCT.md](../../CODE_OF_CONDUCT.md) をお読みください。中核は `crates/` の Rust、アプリは `web/` と `apps/desktop/` の TypeScript です。全体の地図は [AGENTS.md](../../AGENTS.md) にあります。

## ライセンス

Noyce は [Apache License 2.0](../../LICENSE) でライセンスされています。名称とロゴには [TRADEMARKS.md](../../TRADEMARKS.md) が適用されます。
