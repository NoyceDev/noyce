<!-- README.md をコミット d392770b から翻訳しました。正式な内容は英語版 README です。 -->

<h1 align="center"><img src="media/logo.svg" alt="Noyce logo" width="56" align="absmiddle"> Noyce</h1>

<h2 align="center">Claude Code、Codex、Antigravity、OpenCode、そして任意の CLI エージェントを並べて実行します。</h2>

<p align="center"><b><a href="https://github.com/NoyceDev/noyce/releases/latest">ダウンロード</a></b> &middot; <a href="https://noyce.dev">ウェブサイト</a> &middot; <a href="https://noyce.dev/docs">ドキュメント</a> &middot; <a href="https://noyce.dev/changelog">変更履歴</a> &middot; <a href="https://discord.gg/PbGx9hz766">Discord</a></p>

<p align="center">
  <a href="https://github.com/NoyceDev/noyce/releases/latest"><img src="https://img.shields.io/github/v/release/NoyceDev/noyce?color=8CB518" alt="Latest release"></a>
  <a href="https://github.com/NoyceDev/noyce/releases"><img src="https://img.shields.io/github/downloads/NoyceDev/noyce/total?color=8CB518" alt="Downloads"></a>
  <a href="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml"><img src="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="https://discord.gg/PbGx9hz766"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Join the Noyce Discord"></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-444" alt="Platforms: Windows, macOS, Linux, Android">
</p>

<p align="center"><sub><a href="https://github.com/NoyceDev/noyce/blob/main/README.md">English</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.zh-CN.md">简体中文</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ja.md">日本語</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.es.md">Español</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.pt-BR.md">Português (Brasil)</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ko.md">한국어</a></sub></p>

<p align="center"><a href="https://github.com/NoyceDev/noyce/releases/latest"><picture><source srcset="media/parallel.webp" type="image/webp"><img src="media/parallel.poster.jpg" alt="Claude Code、Codex、Antigravity のチャットが 1 つのウィンドウに並び、上限が近づいた Claude Code がワンクリックで Codex にタスクを引き継ぐ" width="960"></picture></a></p>

## Noyce とは

Noyce, the open-source Agentic Development Environment(オープンソースのエージェント開発環境)は、すでに使っている AI コーディングエージェントを動かすデスクトップアプリです。対応するのは Claude Code、Codex、Antigravity、OpenCode と、その他の CLI エージェントです。各エージェントには専用の Git worktree、ブランチ、ターミナルが割り当てられます。差分をレビューし、プルリクエストを作成し、続きはスマートフォンから進められます。自分のコンピューター上で動作し、SSH で接続する自分の別のマシンでもエージェントを動かせます。開始にアカウントは不要で、テレメトリもありません。コーディングはエージェントとそのプロバイダーが、あなた自身のサインインで行います。Noyce がそのサインイン情報を保存したり置き換えたりするのは、Claude の長期トークンを保存したときか、サインインの同期をオンにしたときだけです。

**ステータス:** Noyce はまだ新しく、急速に変化しています。問題があれば [issue を作成](https://github.com/NoyceDev/noyce/issues/new/choose)するか、[Discord](https://discord.gg/PbGx9hz766) でお知らせください。

## Noyce を選ぶ理由

- **エージェントごとに 1 つの worktree。** 同じチェックアウトを編集せずに、エージェントを並行して動かせます。
- **自分のマシンで。** このコンピューター、WSL、SSH マシンでエージェントを動かせ、それぞれで完全なターミナルを使えます。
- **レビューを 1 か所に。** 行コメント付きの差分、Git ペイン、プルリクエストのレビューがチャットの隣にあります。
- **上限と引き継ぎ。** 各エージェントの使用量と上限を確認でき、上限に達したときは、残っている依頼、決定、変更をまとめた要約で別のエージェントがタスクを引き継げます。
- **メッセージで頼めるアシスタント Jake。** 必要なことを伝えると、Jake があなたのエージェントに作業させます。あなたが承認するまで、外には何も送られません。
- **実機でテスト。** チャットの隣の Device ペインで、エージェントが Android スマートフォンや iOS シミュレーターを操作し、そのタップをすべて見届けられます。
- **スマートフォンのリモート。** エンドツーエンド暗号化された接続で、スマートフォンやブラウザーからチャットを確認し、承認に答え、ターミナルを使えます。
- **ローカルで動作、テレメトリなし。** サーバーは `127.0.0.1` にだけバインドし、`noyce doctor --network` で Noyce が行える接続をすべて確認できます。

## ダウンロード

最終確認: 2026-12-24 (v2.5.0)

| プラットフォーム | Noyce を入手 |
| :--- | :--- |
| **macOS, Linux** (警告なし) | `curl -fsSL https://noyce.dev/downloads/install.sh \| bash`、続けて `noyce console` でブラウザーに Noyce が開きます |
| **すべてのプラットフォーム** (警告なし) | `npm install -g @noycedev/cli`、続けて `noyce console` |
| **Homebrew** (macOS, Linux) | `brew install noycedev/noyce/noyce`、続けて `noyce console` |
| **Scoop** (Windows デスクトップアプリ) | `scoop bucket add noyce https://github.com/NoyceDev/scoop-noyce`、続けて `scoop install noyce` |
| **Windows** | [Noyce-Setup.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup.exe) (x64), [Noyce-Setup-arm64.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup-arm64.exe) (Windows on ARM、ARM64 向けのネイティブビルド)。ユーザー単位のインストールで管理者権限は不要、更新は自動 |
| **macOS デスクトップアプリ** | `Noyce-<version>-arm64.dmg` (Apple シリコン), `Noyce-<version>-x64.dmg` (Intel), 入手先: [最新リリース](https://noyce.dev/downloads) |
| **Linux デスクトップアプリ** | `noyce-desktop_<version>_amd64.deb`, `Noyce-linux-x64-<version>.zip`, 入手先: [最新リリース](https://noyce.dev/downloads) |
| **Android** | `noyce-android-<version>.apk` (Android 8 以降。ブラウザーで求められたらインストールを許可してください) |
| **CLI アーカイブ** | リリースページの CLI アーカイブと `SHA256SUMS` |

各ファイルの SHA-256 チェックサムは次のページに掲載しています: [noyce.dev/downloads](https://noyce.dev/downloads).

<details>
<summary>サイレントインストール、チェックサム、WSL</summary>

```powershell
# Windows (PowerShell)
irm https://noyce.dev/downloads/install.ps1 | iex

# サイレントインストール (Windows on ARM の Noyce-Setup-arm64.exe も同じオプションを使えます)
Noyce-Setup.exe /VERYSILENT /TASKS="desktopicon,addtopath"
```

Windows のインストーラーにはAuthenticode 署名がないため、SmartScreen が警告を出すことがあります。macOS アプリは公証されていないため、Gatekeeper が確認を求めることがあります。デスクトップアプリは Windows (x64 と ARM64)、macOS、Linux で自動的に更新されます。Windows on ARM 版のデスクトップアプリ (Noyce-Setup-arm64.exe) は ARM64 向けにネイティブビルドされているため、x64 エミュレーションなしで動作します。Windows では、実行中の WSL ディストリビューションを読み取り、その中でエージェントを起動します。更新や再インストールをしてもデータは `~/.noyce` に残ります。 [noyce.dev/docs/install-unsigned](https://noyce.dev/docs/install-unsigned)

</details>

## クイックスタート

1. `claude`、`codex`、`agy`、`opencode` など、エージェント CLI を少なくとも 1 つ自分でインストールしてサインインします。
2. デスクトップアプリから Noyce を起動するか、`noyce console` を実行してブラウザーで開きます。ローカルのデーモンは `127.0.0.1` にだけバインドします。
3. プロジェクトのフォルダーかリポジトリと、エージェントを選び、初回のプロンプトをワークスペースターミナルで済ませて、チャットを始めます。
4. `noyce doctor` を実行して、検出された CLI、ログフォルダー、すべての外向き接続を確認します。

## Jake

Jake は Noyce のアシスタントです。パソコン、スマートフォン、または自分のボットを使った Slack や Discord から、普通の言葉でメッセージを送れます。

- **仕事。** Linear、GitHub、GitLab、Jira のチケット、レビュー、コードについての質問を任せられます。エージェント、モデル、コンピューターを指定することも、Jake に任せることもできます。タップすると、Jake が始めたチャットが開きます。
- **複数のエージェントを複数のコンピューターで。** 「Codex に計画を確認させて、それから Mac mini で Antigravity に作らせて」と一言送るだけです。ステップは順番に進み、コードはプッシュもマージもされずに渡され、誰がどこで何をしているかが 1 つのメッセージに表示されます。
- **日常のこと。** リマインダー、タイマー、リスト。カレンダーとメールは接続すると使えます。
- **離れている間。** Jake が自分からチケットを始めるのは、あなたが決めたルールに合うときだけです。行き詰まると止まり、理由を伝えます。
- **あなたの承認。** プッシュ、マージ、削除、コメント、送信の前に必ず確認します。操作の種類ごとに許可できますが、メールは毎回確認します。

Jake はあなたがすでに使っているエージェントで考えるので、追加の契約は不要です。作業はそのエージェントの上限に含まれます。あなたのコンピューターのうち 1 台は起動している必要があります。

## 動作を見る

以下のクリップはすべて、架空のデモデータで実際のアプリを動かした映像です。

<table>
<tr>
<td width="40%" valign="top">

<h3>上限とフォールバック</h3>

Claude Code が上限に近づいています。ボタンを 1 回押すと、チャットが Codex に移ります。短いチャットはそのまま、長いチャットは残っている依頼、決定、変更、失敗をまとめた要約で渡されます。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/limits.webp" type="image/webp"><img src="media/limits.poster.jpg" alt="上限の通知で Switch to Codex を押すと、チャットが Codex で続く" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Device ペイン</h3>

エージェントが実機でテストします。USB か Wi-Fi で接続した Android スマートフォン、エミュレーター、または Mac の iOS シミュレーターの画面が、チャットの隣にライブで表示されます。エージェントは `noyce_device` ツールで画面のレイアウトを読み、タップや入力をし、ログとクラッシュを確認します。インストールと起動はバインドしたアプリだけに限られ、いつでも止められます。

<a href="https://noyce.dev/docs/devices-and-targets">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/devices.webp" type="image/webp"><img src="media/devices.poster.jpg" alt="Device ペインで、エージェントが Android スマートフォン上のデモアプリをタップして進める様子" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>SSH マシン上のエージェント</h3>

SSH で接続するマシンを追加すると、そこにどのエージェントがインストールされ、サインイン済みかを Noyce が確認します。そのマシンで完全なターミナルを開いたり、インストールやサインインのコマンドをボタン 1 つで実行したりできます。チャットには "Codex on build-box" のようにマシン名が付きます。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/machines.webp" type="image/webp"><img src="media/machines.poster.jpg" alt="設定の Machines: SSH マシンとそのエージェント、そこで開いたターミナル、Run in terminal が Codex のサインインコマンドを入力するところ" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>リポジトリから始める</h3>

GitHub、GitLab、Bitbucket からリポジトリを選ぶか、クローン用のアドレスを貼り付けます。Noyce がクローンし、チャット用の worktree を作り、エージェントの起動前にプロジェクトをどこまで信頼するかを確認します。SSH マシンでも使えます。クローンはそのマシン上に作られ、このコンピューターのサインインはそのクローンにだけ使われ、マシンには保存されません。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/repository.webp" type="image/webp"><img src="media/repository.poster.jpg" alt="新しいチャット用に GitHub のリポジトリを選び、クローンの手順が進み、エージェントの起動前にプロジェクトの信頼についての質問が出るところ" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>ワーカー</h3>

作業の一部を他のエージェントに任せます。各ワーカーは専用の worktree で動き、先のワーカーが終わると Noyce が次を開始します。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/workers.webp" type="image/webp"><img src="media/workers.poster.jpg" alt="作業を他のエージェントに任せるためのワーカーペインと New plan ボタン" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>差分のレビュー</h3>

変更されたファイルを開き、行にコメントを付けて、レビューをエージェントに送ります。コメントは該当の行に固定されたままです。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/review.webp" type="image/webp"><img src="media/review.poster.jpg" alt="差分の行にレビューコメントを追加し、エージェントに送信する" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>プルリクエスト</h3>

Noyce を離れずに、プルリクエストの状態、チェック、レビュースレッドを確認し、失敗したチェックをエージェントに送れます。GitHub、GitLab、Bitbucket に対応します。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/pr.webp" type="image/webp"><img src="media/pr.poster.jpg" alt="会話、変更ファイル、失敗したチェックが 1 つあるプルリクエスト" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>スマートフォンのリモート</h3>

コンピューターがオンラインの間、エンドツーエンド暗号化されたリレー経由で、スマートフォンや任意のブラウザーから同じワークスペースを開けます。チャット、承認、ターミナルもそこで使えます。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/phone.webp" type="image/webp"><img src="media/phone.poster.jpg" alt="スマートフォン上の Noyce ワークスペース。チャットを開き、上限の通知で Switch to Codex を押す" width="100%"></picture>

</td>
</tr>
</table>

<details>
<summary><b>さらに多くの機能</b></summary>

<table>
<tr>
<td width="40%" valign="top">

<h3>ワークスペース、エディター、ターミナル</h3>

ペインをグリッドに配置し、Quick Open で任意のファイルへ移動し、Monaco で編集し、チャットの隣のワークスペースターミナルでコマンドを実行できます。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/workspace.webp" type="image/webp"><img src="media/workspace.poster.jpg" alt="Quick Open でファイルをエディターに開き、その下にワークスペースターミナルがある" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Git ペイン</h3>

Noyce を離れずに、変更のステージ、コミットメッセージの入力、コミットができます。ブランチ、スタッシュ、最近のコミットも同じペインにあります。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/git.webp" type="image/webp"><img src="media/git.poster.jpg" alt="Git ペインで変更されたファイルをステージし、メッセージ付きでコミットする" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>エージェントグラフ</h3>

ターン、ツール呼び出し、サブエージェントをグラフで見渡し、あなたの返答を待っているリクエストを見つけられます。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/graph.webp" type="image/webp"><img src="media/graph.poster.jpg" alt="ウィンドウ全体に広がるエージェントグラフと、回答待ちの権限リクエスト" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>使用量と上限</h3>

各エージェントのトークン数、API 価格での概算、上限のウィンドウを表示します。推定値は推定とわかる形 (~$1.20) で示され、読み取れない値がゼロと表示されることはありません。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/insights.webp" type="image/webp"><img src="media/insights.poster.jpg" alt="期間を切り替える Insights 画面。アクティビティのヒートマップ、エージェントごとの費用、上限が表示されている" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>オートメーション</h3>

スケジュールや GitHub での出来事をきっかけにプロンプトを実行し、各実行で何が変わったかをレビューします。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/automations.webp" type="image/webp"><img src="media/automations.poster.jpg" alt="スケジュールされたタスクと直近の実行、続いて対応が必要な実行の一覧" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>ボット</h3>

Slack、Discord、GitHub、Linear からのリクエストを受け付けるボットを追加します。登録した人のリクエストはすぐに実行され、それ以外は承認を待ちます。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/bots.webp" type="image/webp"><img src="media/bots.poster.jpg" alt="オートメーションのボットタブと Add a bot フォーム" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>プラグイン</h3>

カラーテーマ、プロンプト、ターミナルエージェントのプリセット、パネルを追加できます。有効にする前に、Noyce が各プラグインの追加内容とアクセスの可能性を表示します。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/plugins.webp" type="image/webp"><img src="media/plugins.poster.jpg" alt="2 つのプラグインがインストールされたプラグイン設定と Add a plugin ダイアログ" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>MCP サーバー</h3>

MCP サーバーの一覧を 1 つだけ管理すれば、どのエージェントが動かすチャットにも Noyce が追加します。各チャットには、そのエージェントが受け取ったサーバーと、追加されなかったサーバーとその理由が表示されます。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/mcp.webp" type="image/webp"><img src="media/mcp.poster.jpg" alt="チャットの概要に、エージェントが受け取った MCP サーバーと、理由付きで追加されなかったサーバーが表示されているところ" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>プロジェクトの信頼</h3>

プロジェクトごとに Ask、Trust edits、Trust fully、Skip all permissions を選びます。後の 2 つは保存前に警告が表示されます。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/trust.webp" type="image/webp"><img src="media/trust.poster.jpg" alt="Trust edits を選び、続いて警告付きの Trust fully を選ぶ" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>問題を報告</h3>

ステータスバーからバグ報告やフィードバックを送れます。ログはチェックしたときだけ添付され、マスク済みの内容を先にプレビューできます。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/report.webp" type="image/webp"><img src="media/report.poster.jpg" alt="問題を報告フォームにメッセージを入力し、Include Noyce logs をチェックする" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>初回起動のチェック</h3>

初回起動時に Noyce が各エージェント CLI を確認し、不足している手順を直すコマンドを表示します。

<a href="https://noyce.dev/docs">詳しく見る</a>

</td>
<td width="60%">

<picture><source srcset="media/onboarding.webp" type="image/webp"><img src="media/onboarding.poster.jpg" alt="初回セットアップが、インストール済みのエージェント CLI を確認している" width="100%"></picture>

</td>
</tr>
</table>

### その他の機能

- **タスク。** GitHub の Issue、Linear、Jira を 1 つのページにまとめます。自分に割り当てられたものに絞り込み、Issue ごとにチャットや worktree を開始できます。このコンピューターでも SSH マシンでも始められ、作業中のチャットに送ることもできます。
- **Worktree。** 各エージェントを専用の worktree で動かせ、ブランチ名はチャットのヘッダーに表示されます。
- **比較。** 1 つのリクエストを 2 つのエージェントに送り、それぞれ専用の worktree で動かして、気に入った答えを残せます。
- **サイドチャット。** 返信の文章を選択して、メインのチャットを邪魔せずにサイドチャットで質問できます。
- **選択してエージェントへ。** 開いているファイルのテキストを選択するか、画像や PDF ページの一部をドラッグして囲み、ファイル名と行番号付きで送れます。
- **アクティビティフィード。** worktree をまたいでエージェントの動きを 1 つのフィードにまとめ、対応が必要なものを先頭に表示します。
- **ブラウザーペインと Annotate。** デスクトップアプリで、ページにメモを付けてスクリーンショットと要素のコードと一緒にエージェントへ送れます。
- **リモートホスト。** `noyce account login` でヘッドレスホストにサインインして `noyce host` で登録するか、Settings > Machines で SSH マシンを追加します。
- **`noyce` CLI。** worktree、セッション、ワーカー、スケジュール、ブラウザーをスクリプトで操作します。
- **質問カードとプランモード。** Claude Code や Codex の質問に、デスクトップでもスマートフォンでもカードで答えられます。プランモードを持つエージェントには Plan mode の切り替えが表示されます。
- **すべてのスラッシュコマンド。** `/` を入力すると、エージェント自身のコマンドが一覧表示されます。エージェント自身の画面が必要なコマンドは、Open in terminal ボタンとともにそのターミナルで開きます。
- **思考の深さと compact。** Claude Code の思考の深さをチャットごとに選び、長いコンテキストをボタン 1 つで compact できます。
- **長いチャットの引き継ぎ。** 長いチャットを別のエージェントに移すとき、残っている依頼、決定、変更したファイル、失敗しているテスト、最新の会話をまとめた要約が渡されます。先に読んで編集し、次にすることを書き添えたり、元のエージェントに要約を追加させたりできます。
- **チャットの状態。** Overview に、Noyce がチャットから見つけた未完了の依頼、タスク、テスト、決定、変更ファイルが表示されます。完了にしたり、修正したり、自分でメッセージに印を付けたりできます。
- **ブラウザーペインのエージェント。** エージェントは、あなたが見ている前で自分のチャットのブラウザーペインをクリック、入力、スクロールでき、Stop ボタンで止められます。パスワード欄にも入力できますが、Noyce が表示するのは長さだけで値は返さず、カード、銀行、ワンタイムコードの欄には入力できません。
- **Running。** 各チャットのエージェントが動かしたままのバックグラウンドタスク、プロセス、ポートに加え、このコンピューターと SSH マシンの Docker コンテナと Kubernetes Pod を確認できます。Stop は Codex が起動したバックグラウンドのターミナルも終了します。
- **連携ツール。** GitHub、GitLab、Bitbucket、Jira、Linear にサインインできます。エージェントは型付きのツールでそれらを使い、書き込みは Agent tools で許可しない限り毎回先に確認されます。Linear では、エージェントは Issue の一覧表示、閲覧、作成、コメント、状態の変更ができます。
- **エージェントによるペイン配置。** エージェントは自分のチャットのワークスペースのペインを確認し、開き、分割し、サイズを変えられます。
- **ターミナルのコピーと貼り付け。** Ctrl+C は選択範囲をコピーし、選択がなければ中断します。Ctrl+V または Shift+Insert で貼り付け、右クリックでコピーまたは貼り付けができます。
- **Claude モデルのバージョン。** モデルメニューは、チャットで実際に動いたバージョン (Opus 5.5 など) で Claude モデルを表示します。
- **好みの色。** 既定の真っ黒なダークテーマと、温かみのあるライトテーマ。Settings > Appearance で、それぞれのプリセット、背景、文字、アクセントの色と、文字サイズを選べます。
- **待機中のメッセージ。** エージェントの作業中に送ったメッセージは、チャットの末尾で待ちます。その場ですぐ送信、編集、削除ができます。
- **通知。** チャット名とエージェントの発言の冒頭が表示され、スマートフォン向けには暗号化されます。受け取る通知を選び、通知を控える時間帯も設定できます。
- **Android で接続を維持。** 任意の機能です。エージェントの作業中に接続を保ち、誰が作業中で誰があなたを必要としているかを小さな通知で示します。
- **エージェントの習慣。** 長い作業の前に上限を確認し、プルリクエストの前に証拠を添付するよう、すべてのエージェントに頼めます。全体でもプロジェクトごとでも設定できます。
- **すべてのプロバイダーの正確な上限。** Settings > Agents の各エージェントのカードに、Claude、Codex、Antigravity それぞれのスイッチがあります。
- **シェルの選択。** ワークスペースのターミナルを PowerShell、コマンドプロンプト、Git Bash、WSL ディストリビューション、または `/etc/shells` にある任意のシェルで開けます。
- **Discord ボット。** `/noyce` コマンドと Approve、Deny ボタンで Discord からリクエストを受け付けます。2 台のコンピューターが同じボットトークンを使っている場合、応答するのは 1 台だけです。ボットのロールへのメンションでも動き、応答しなかったメッセージは理由とともに記録されます。
- **すべてのボットの既定値。** Default のままのすべてのボットに使うエージェント、モデル、思考の深さを 1 つ設定できます。
- **環境ごとのサインイン。** このコンピューターと各 WSL ディストリビューションは、それぞれ自分の Claude サインイン(そのディストリビューションでサインインの同期をオンにした場合を除く)と長期トークンを持ちます。ボットとスケジュールは開始前にエージェントがサインイン済みか確認し、そうでなければ直し方を示します。
- **サインインの同期。** Settings > Machines でオンにするまでオフです。選んだ Claude Code、Codex、OpenCode のサインインを、SSH マシン、WSL ディストリビューション、そして 20 桁のコードを入力して承認した、Noyce が動く他のコンピューターで同じに保ちます。コンピューター間ではアカウントを通じてエンドツーエンドで暗号化されて届きます。SSH マシンや WSL で更新された Codex と Claude Code のサインインは同じアカウントのときだけ戻り、そこで更新された OpenCode のサインインは取り込みません。このコンピューターでの更新は常にそちらへ送られます。
- **Codex の MCP ツール承認。** Codex のプロトコルチャットでは、MCP ツールを実行したいという Codex の要求が、デスクトップとスマートフォンに承認カードとして表示されます。
- **スマートフォンのオフラインチャット。** スマートフォンは最近の 30 件のチャットを暗号化して保存し、デスクトップの電源が切れていても読めます。
- **メディアプレーヤー。** 再生中の内容をステータスバーで確認し、操作できます。Spotify を接続すると、キュー、デバイス、ライブラリも使えます。

</details>

## 対応エージェント

Noyce はインストール済みの公式 CLI を実行します。各エージェントで何ができるかは、CLI のバージョン、サインイン状態、プロバイダーのプランによって変わります。

<p align="center"><b>Claude Code</b> &middot; <b>Codex</b> &middot; <b>Antigravity</b> &middot; <b>OpenCode</b> &middot; PATH 上の任意の CLI エージェント</p>

| エージェント | セッション、使用量、上限 | 起動と再開 | リモート承認 | 引き継ぎ先 |
| :--- | :--- | :--- | :--- | :--- |
| **Claude Code** | はい | はい | はい | はい |
| **Codex** | はい | はい | プロトコルモードを有効にした場合 | はい |
| **Antigravity** | はい | はい | プロトコルモードを有効にした場合 | はい |
| **OpenCode** | ログアダプター | ランチャー | 未対応 | 未対応 |
| **その他の CLI** | いいえ | ターミナルエージェント(専用の worktree で動作) | いいえ | いいえ |

承認はプロバイダーが公開している内容に左右されます。エージェントを観察できても、ホスト制御、完全な履歴、モデル切り替え、上限の把握までは保証されません。お使いの CLI バージョンで試してください。

## プラットフォーム

| プラットフォーム | 配布形式 | 検証の場 |
| :--- | :--- | :--- |
| **Windows x64** | `Noyce-Setup.exe`、zip、npm、Scoop | CI(インストール、再インストール、アンインストールを含む) |
| **Windows arm64** | `Noyce-Setup-arm64.exe`、ポータブル zip、CLI zip、npm、Scoop | Windows on ARM ランナーでの CI(インストール、再インストール、アンインストールを含む) |
| **macOS**(Apple シリコン、Intel) | `Noyce-<version>-arm64.dmg`、`Noyce-<version>-x64.dmg`、zip、CLI、npm | CI のビルドとパッケージのスモークテスト |
| **Linux x64** | `noyce-desktop_<version>_amd64.deb`、zip、CLI、npm | CI のビルドとパッケージのスモークテスト |
| **Linux arm64** | CLI、npm | CI のネイティブビルド |
| **Android 8+** | APK | デスクトップアプリとペアリング |

## プライバシーと信頼

- **ループバックのみ。** ローカルサーバーは `127.0.0.1` にバインドし、bearer トークンと `Host`、`Origin` の確認を必要とします。
- **テレメトリなし。** 分析も外部への自動送信もありません。`noyce doctor --network` で、更新確認、任意のベンダー上限の更新、任意の暗号化リレーなど、すべての外向きエンドポイントを確認できます。
- **マスクされた履歴。** アクティビティの要約は保存前にマスクされます。マスクは露出を減らしますが、機密性の保証ではありません。エージェントが持つログは読み取り専用です。
- **権限を勝手に上げない。** Noyce が `--dangerously-skip-permissions`(Claude Code、Antigravity)や `--dangerously-bypass-approvals-and-sandbox`(Codex)を渡すのは、Skip all permissions に設定したプロジェクトだけです。自動再開、スケジュールタスク、ボットの実行では渡しません。
- **正直な数値。** すべてのトークン数、費用、上限は、どう測ったかとともに保存されます。推定値はわかりやすい言葉でそう示され、エージェントが報告しない値は未報告と表示されます。
- **暗号化されたリモート。** スマートフォンとブラウザーからのアクセスは、エンドツーエンド暗号化されたリレーを通ります。独立したセキュリティレビューはまだ受けていません。

## 他のツールとの比較

類似のオープンソースツールとの機能比較です。機能は頻繁に変わるため、各行を当てにする前に各プロジェクトを確認してください。

| 機能 | Noyce | ccusage | CodexBar | Happy | Vibe Kanban |
| :--- | :--- | :--- | :--- | :--- | :--- |
| エージェントのログから使用量と費用を算出 | はい | はい | はい | いいえ | 一部 |
| リアルタイムの上限ウィンドウ | はい | 一部 | はい | いいえ | いいえ |
| エージェントの起動と再開 | はい | いいえ | いいえ | 一部 | はい |
| 上限に達したとき別のエージェントへ引き継ぎ | はい | いいえ | いいえ | いいえ | いいえ |
| スマートフォンやブラウザーのリモート(エンドツーエンド暗号化) | はい | いいえ | いいえ | はい | 一部 |
| Windows と Linux | はい | はい | macOS 中心 | 場合による | はい |

Noyce は単機能のツールより新しく、リモートと引き継ぎの経路は実際の利用実績がまだ少なめです。詳細は次を参照してください: [docs/comparison.md](../../docs/comparison.md).

## よくある質問

<details>
<summary><b>アカウントは必要ですか?</b></summary>

いいえ。Noyce はアカウントなしで起動します。エージェント CLI へのサインインはご自身で行う必要があります。Noyce のアカウントが必要なのは、スマートフォンとブラウザーのリモートだけです。

</details>

<details>
<summary><b>どのエージェントが使えますか?</b></summary>

Claude Code、Codex、Antigravity は第一級のサポートです。OpenCode にはログアダプターとランチャーがあります。PATH 上のその他の CLI は、専用の worktree でターミナルエージェントとして動きますが、構造化されたチャット、使用量、上限、再開、引き継ぎはありません。

</details>

<details>
<summary><b>コードはどこかに送られますか?</b></summary>

Noyce 自体にテレメトリはなく、状態は `~/.noyce` に保存されます。エージェント CLI は、これまでどおり各プロバイダーと通信します。`noyce doctor --network` を実行すると、Noyce が行える接続をすべて確認できます。

</details>

<details>
<summary><b>ターミナルでエージェントを動かすのと何が違いますか?</b></summary>

各エージェントに専用の worktree、ブランチ、ターミナルが付き、差分レビュー、プルリクエスト、使用量と上限、引き継ぎ、スマートフォンのリモートが 1 つのアプリで使えます。エージェントは引き続き公式の CLI です。

</details>

<details>
<summary><b>インストール時に Windows や macOS が警告を出します。</b></summary>

Windows のインストーラーにはAuthenticode 署名がなく、macOS アプリは公証されていません。各リリースで SHA-256 チェックサムを公開しているので、ファイルを検証できます。

</details>

<details>
<summary><b>データはどこに保存されますか?</b></summary>

`~/.noyce`、または `NOYCE_HOME` で指定したフォルダーです。`~/.claude`、`~/.codex`、`~/.gemini` にあるエージェントのログは読み取るだけです。

</details>

<details>
<summary><b>問題はどう報告しますか?</b></summary>

ステータスバーのフラグボタンを使うか、[issue](https://github.com/NoyceDev/noyce/issues/new/choose) を作成してください。個人のプロンプト、コード、キーを含む生のエージェントログは貼り付けないでください。

</details>

## コミュニティ

- 質問やアイデアは [Discussions](https://github.com/NoyceDev/noyce/discussions) へ。
- バグ報告や機能リクエストは [Issues](https://github.com/NoyceDev/noyce/issues/new/choose) へ。新しいエージェントはアダプターリクエストのフォームで依頼できます。
- 最初のタスクは [good first issues](https://github.com/NoyceDev/noyce/contribute) から探せます。

## コントリビュート

コントリビュートを歓迎します。[docs/CONTRIBUTING.md](../CONTRIBUTING.md)(DCO サインオフが必要)、[SECURITY.md](../../SECURITY.md)、[CODE_OF_CONDUCT.md](../../CODE_OF_CONDUCT.md) をお読みください。ビジネスロジックは `crates/` 以下の Rust、アプリは `web/` と `apps/desktop/` 以下の TypeScript です。

<details>
<summary>開発用コマンド</summary>

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
cd web && npm ci && npm test
```

</details>

## アーキテクチャ

<details>
<summary>crate の構成</summary>

依存の向き: `core` <- `adapters`、`store`、`platform`、`pty` <- `ingest` <- `daemon` <- `cli`。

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

## ライセンス

Noyce は [Apache License 2.0](../../LICENSE) でライセンスされています。名称とロゴには [TRADEMARKS.md](../../TRADEMARKS.md) が適用されます。
