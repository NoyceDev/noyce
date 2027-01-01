<!-- Traduzido de README.md em 2027-01-01 (v2.7.0). A fonte de referência é o README em inglês. -->

<h1 align="center"><img src="media/logo.svg" alt="Noyce logo" width="56" align="absmiddle"> Noyce</h1>

<p align="center"><a href="https://noyce.dev"><picture><source srcset="media/hero.webp" type="image/webp"><img src="media/hero.poster.jpg" alt="Um agente chega ao limite. O próximo continua. No Noyce, um aviso diz que o Claude Code está perto do fim e oferece Switch to Codex; com um toque, o mesmo chat segue com o Codex" width="960"></picture></a></p>

<p align="center"><b><a href="https://github.com/NoyceDev/noyce/releases/latest">Baixar</a></b> &middot; <b><a href="https://noyce.dev/demo">Teste a demo</a></b> &middot; <a href="https://noyce.dev">Site</a> &middot; <a href="https://noyce.dev/docs">Documentação</a> &middot; <a href="https://noyce.dev/changelog">Registro de mudanças</a> &middot; <a href="https://discord.gg/PbGx9hz766">Discord</a></p>

<p align="center">
  <a href="https://github.com/NoyceDev/noyce/releases/latest"><img src="https://img.shields.io/github/v/release/NoyceDev/noyce?color=8CB518" alt="Latest release"></a>
  <a href="https://github.com/NoyceDev/noyce/releases"><img src="https://img.shields.io/github/downloads/NoyceDev/noyce/total?color=8CB518" alt="Downloads"></a>
  <a href="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml"><img src="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="https://discord.gg/PbGx9hz766"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Join the Noyce Discord"></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-444" alt="Platforms: Windows, macOS, Linux, Android">
</p>

<p align="center"><sub><a href="https://github.com/NoyceDev/noyce/blob/main/README.md">English</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.zh-CN.md">简体中文</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ja.md">日本語</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.es.md">Español</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.pt-BR.md">Português (Brasil)</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ko.md">한국어</a></sub></p>

Noyce, the open-source Agentic Development Environment (ambiente de desenvolvimento com agentes de código aberto), é um app de desktop gratuito que executa os agentes de programação que você já usa: Claude Code, Codex, Antigravity, OpenCode e qualquer outro agente de linha de comando.

## Quando um agente chega ao limite, outro continua

O Noyce acompanha os limites dos seus agentes. Quando o Claude Code está perto do fim, um toque passa o chat para o Codex, com o que ainda está em aberto, o que foi decidido e quais arquivos mudaram. Sem copiar nada e sem explicar de novo.

<p align="center"><img src="media/handoff.png" alt="O mesmo chat, agora com o Codex: ele recebeu a tarefa, os dois arquivos alterados e o que falta, e está escrevendo o teste pendente" width="960"></p>

## Seus agentes, lado a lado

Dê a cada agente seu próprio worktree do Git, uma cópia do código em seu próprio branch, para que não editem os mesmos arquivos.

<p align="center"><img src="media/side-by-side.png" alt="Três chats lado a lado no Noyce: Claude Code no fluxo de pagamento, Codex em um teste instável e Antigravity no pipeline de deploy" width="960"></p>

## Revise o diff ao lado do chat

Diffs com comentários, Git e pull requests ficam ao lado do chat. Comente uma linha e envie ao agente.

<p align="center"><picture><source srcset="media/diff.webp" type="image/webp"><img src="media/diff.poster.jpg" alt="Um arquivo alterado no Noyce: um comentário é adicionado à linha 16 e enviado ao agente" width="960"></picture></p>

## Conheça o Jake

Escreva ao Jake como escreveria a um amigo, do computador ou do celular. Ele assume o trabalho, põe seus agentes nele e avisa quando está pronto.

> Peça ao Codex para conferir o plano e depois ao Antigravity para fazer no Mac mini.

- **Ele pega o ticket.** Do Linear, GitHub, GitLab ou Jira, ou só das suas palavras. Diga o agente, o modelo e o computador, ou deixe com ele.
- **Ele trabalha enquanto você está fora.** Crie uma regra uma vez e ele começa sozinho os tickets que se encaixam. Quando trava, ele para e diz por quê.
- **Ele cuida das coisas pequenas.** Lembretes, timers e listas, e sua agenda e seu e-mail depois que você os conecta.
- **Ele não custa nada a mais.** Ele pensa com um agente que você já tem, e o trabalho dele conta nos limites desse agente. Um dos seus computadores precisa estar ligado.

[Mais sobre o Jake](https://noyce.dev/jake)

## Nada sai sem o seu sim

O Jake pergunta antes de fazer push, merge, apagar, comentar ou enviar, e você lê exatamente o que vai sair. Você pode confiar a ele tipos específicos de ação, um de cada vez. E-mail sempre pergunta.

## Todos os seus agentes, todos os seus computadores

- **Onde você tiver um computador.** Este, o WSL ou qualquer máquina que você acesse por SSH.
- **Pelo celular.** Acompanhe, responda e aprove por uma conexão criptografada de ponta a ponta.

[Tudo o que o Noyce faz](../FEATURES.md) (em inglês), com um clipe de cada parte.

## Download

Última verificação: 2026-12-31 (v2.7.0)

| Plataforma | Obter o Noyce |
| :--- | :--- |
| **macOS, Linux** (sem avisos) | `curl -fsSL https://noyce.dev/downloads/install.sh \| bash`, depois `noyce console` abre o Noyce no navegador |
| **Qualquer plataforma** (sem avisos) | `npm install -g @noycedev/cli`, depois `noyce console` |
| **Homebrew** (macOS, Linux) | `brew install noycedev/noyce/noyce`, depois `noyce console` |
| **Scoop** (app de desktop do Windows) | `scoop bucket add noyce https://github.com/NoyceDev/scoop-noyce`, depois `scoop install noyce` |
| **Windows** | [Noyce-Setup.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup.exe) (x64), [Noyce-Setup-arm64.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup-arm64.exe) (Windows on ARM, compilado nativamente para ARM64); instalação por usuário, sem pedir permissão de administrador, e se atualiza sozinho |
| **App de desktop para macOS** | `Noyce-<version>-arm64.dmg` (Apple silicon), `Noyce-<version>-x64.dmg` (Intel), na [página de downloads](https://noyce.dev/downloads) |
| **App de desktop para Linux** | `noyce-desktop_<version>_amd64.deb`, `Noyce-linux-x64-<version>.zip`, na [página de downloads](https://noyce.dev/downloads) |
| **Android** | `noyce-android-<version>.apk` (Android 8 ou superior; permita instalações pelo navegador quando solicitado) |
| **Arquivos da CLI** | Os arquivos da CLI e o `SHA256SUMS` na página de versões |

Cada arquivo aparece com a sua soma SHA-256 em [noyce.dev/downloads](https://noyce.dev/downloads).

Os instaladores de desktop não são assinados com certificados da Apple nem da Microsoft. Cada versão é compilada em uma CI pública a partir de código com tag e com somas publicadas, e o script de instalação e o npm nunca mostram um aviso. Na primeira vez que você abre um instalador baixado, o macOS ou o Windows pede uma confirmação; [Abrir o Noyce pela primeira vez](https://noyce.dev/docs/install-unsigned) mostra como fazer isso e como verificar o arquivo antes.

<details>
<summary>Instalação silenciosa, somas de verificação e WSL</summary>

```powershell
# Windows (PowerShell)
irm https://noyce.dev/downloads/install.ps1 | iex

# Instalação silenciosa (o Noyce-Setup-arm64.exe no Windows on ARM aceita as mesmas opções)
Noyce-Setup.exe /VERYSILENT /TASKS="desktopicon,addtopath"
```

Os instaladores do Windows não têm assinatura Authenticode, então o SmartScreen pode exibir um aviso. Se aparecer, escolha More info e depois Run anyway. Os apps do macOS não são notarizados, então o macOS pode dizer que o Noyce está danificado ou não pode ser verificado: permita em Ajustes do Sistema > Privacidade e Segurança, ou execute `xattr -dr com.apple.quarantine /Applications/Noyce.app`. [Abrir o Noyce pela primeira vez](https://noyce.dev/docs/install-unsigned) tem todos os passos. O app de desktop se atualiza sozinho no Windows (x64 e ARM64), no macOS e no Linux. O app de desktop para Windows on ARM (Noyce-Setup-arm64.exe) é compilado nativamente para ARM64, então roda sem emulação x64. No Windows, o Noyce lê as distribuições WSL em execução e inicia os agentes dentro delas. Seus dados continuam em `~/.noyce` ao atualizar ou reinstalar.

</details>

## Início rápido

1. Instale e faça login por conta própria em pelo menos uma CLI de agente, por exemplo `claude`, `codex`, `agy` ou `opencode`.
2. Abra o Noyce pelo app de desktop, ou execute `noyce console` para abri-lo no navegador. O daemon local só escuta em `127.0.0.1`.
3. Escolha uma pasta de projeto ou um repositório e um agente, conclua qualquer aviso de primeiro uso no terminal do espaço de trabalho e comece a conversar.
4. Execute `noyce doctor` para verificar as CLIs detectadas, as pastas de logs e todas as conexões de saída.

O Noyce é novo e muda rápido. Se algo quebrar, [abra uma issue](https://github.com/NoyceDev/noyce/issues/new/choose) ou conte para a gente no [Discord](https://discord.gg/PbGx9hz766).

## Funciona com

O Noyce executa as CLIs oficiais que você instalou. O que funciona em cada uma depende da versão da CLI, do seu login e do plano do seu provedor.

<p align="center"><b>Claude Code</b> &middot; <b>Codex</b> &middot; <b>Antigravity</b> &middot; <b>OpenCode</b> &middot; qualquer agente de linha de comando no seu PATH</p>

| Agente | Sessões, uso, limites | Iniciar e retomar | Aprovações remotas | Destino de transferência | Sugere sua próxima mensagem |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Claude Code** | Sim | Sim | Sim | Sim | Sim, na caixa de mensagem |
| **Codex** | Sim | Sim | Modo de protocolo opcional | Sim | O agente não faz isso |
| **Antigravity** | Sim | Sim | Modo de protocolo opcional | Sim | O agente não faz isso |
| **OpenCode** | Adaptador de logs | Inicializador | Não coberto | Não coberto | Não coberto |
| **Qualquer outra CLI** | Não | Agente de terminal no seu próprio worktree | Não | Não | Não |

As aprovações dependem do que o provedor expõe. Observar um agente não prova controle hospedado, histórico completo, troca de modelo nem cobertura de limites, então teste a sua própria versão da CLI.

## Privado por design

- **Roda no seu computador.** Sem conta para começar. Os servidores locais só escutam em `127.0.0.1`, e seus dados ficam em `~/.noyce`.
- **Sem telemetria.** Sem analytics e sem envios automáticos. `noyce doctor --network` lista todas as conexões que o Noyce pode fazer.
- **Seus logins continuam seus.** Os agentes são as CLIs oficiais, com o login feito por você. O Noyce só guarda um login se você salvar um token de longa duração do Claude ou ativar a sincronização de logins.
- **Nunca aumenta permissões por conta própria.** Pular os pedidos de permissão de um agente é escolha sua em cada projeto, nunca algo que um agendamento, um bot ou o Jake ative.
- **O acesso remoto é criptografado de ponta a ponta.** O relay não consegue ler. Ele não passou por uma revisão de segurança independente.

Mais em [suporte por plataforma](../PLATFORMS.md) e [o modelo de ameaças do Remote](../remote-threat-model.md) (em inglês).

## Contribuindo

Perguntas e ideias vão para [Discussions](https://github.com/NoyceDev/noyce/discussions), erros e pedidos para [Issues](https://github.com/NoyceDev/noyce/issues/new/choose), e há [boas primeiras tarefas](https://github.com/NoyceDev/noyce/contribute) para começar. Leia [docs/CONTRIBUTING.md](../CONTRIBUTING.md) antes de abrir um pull request (a assinatura DCO é obrigatória), além de [SECURITY.md](../../SECURITY.md) e [CODE_OF_CONDUCT.md](../../CODE_OF_CONDUCT.md). O núcleo é Rust em `crates/`; o app é TypeScript em `web/` e `apps/desktop/`. O mapa está em [AGENTS.md](../../AGENTS.md).

## Licença

O Noyce é licenciado sob a [Apache License 2.0](../../LICENSE). O nome e o logotipo são regidos por [TRADEMARKS.md](../../TRADEMARKS.md).
