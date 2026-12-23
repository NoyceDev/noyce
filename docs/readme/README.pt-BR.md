<!-- Traduzido de README.md no commit d392770b. A fonte de referência é o README em inglês. -->

<h1 align="center"><img src="media/logo.svg" alt="Noyce logo" width="56" align="absmiddle"> Noyce</h1>

<h2 align="center">Execute Claude Code, Codex, Antigravity, OpenCode e qualquer agente de linha de comando lado a lado.</h2>

<p align="center"><b><a href="https://github.com/NoyceDev/noyce/releases/latest">Baixar</a></b> &middot; <a href="https://noyce.dev">Site</a> &middot; <a href="https://noyce.dev/docs">Documentação</a> &middot; <a href="https://noyce.dev/changelog">Histórico de mudanças</a> &middot; <a href="https://discord.gg/PbGx9hz766">Discord</a></p>

<p align="center">
  <a href="https://github.com/NoyceDev/noyce/releases/latest"><img src="https://img.shields.io/github/v/release/NoyceDev/noyce?color=B85A2A" alt="Latest release"></a>
  <a href="https://github.com/NoyceDev/noyce/releases"><img src="https://img.shields.io/github/downloads/NoyceDev/noyce/total?color=B85A2A" alt="Downloads"></a>
  <a href="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml"><img src="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="https://discord.gg/PbGx9hz766"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Join the Noyce Discord"></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-444" alt="Platforms: Windows, macOS, Linux, Android">
</p>

<p align="center"><sub><a href="https://github.com/NoyceDev/noyce/blob/main/README.md">English</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.zh-CN.md">简体中文</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ja.md">日本語</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.es.md">Español</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.pt-BR.md">Português (Brasil)</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ko.md">한국어</a></sub></p>

<p align="center"><a href="https://github.com/NoyceDev/noyce/releases/latest"><picture><source srcset="media/parallel.webp" type="image/webp"><img src="media/parallel.poster.jpg" alt="Chats do Claude Code, Codex e Antigravity lado a lado em uma janela; o Claude Code chega perto do limite e passa a tarefa para o Codex com um clique" width="960"></picture></a></p>

## O que é o Noyce

Noyce, the open-source Agentic Development Environment (ambiente de desenvolvimento com agentes de código aberto), é um aplicativo de desktop que executa os agentes de programação com IA que você já usa: Claude Code, Codex, Antigravity, OpenCode e qualquer outro agente de linha de comando. Cada agente tem seu próprio worktree do Git, sua branch e seu terminal. Você revisa os diffs, abre o pull request e continua pelo celular. Ele roda no seu próprio computador, e os agentes também podem rodar nas suas próprias máquinas via SSH. Não exige conta para começar e não tem telemetria. O agente e o provedor fazem a programação com o seu próprio login no provedor; o Noyce só guarda ou substitui esse login se você salvar um token de longa duração do Claude ou ativar a sincronização de logins.

**Status:** O Noyce é novo e está mudando rápido. Se algo quebrar, [abra uma issue](https://github.com/NoyceDev/noyce/issues/new/choose) ou conte para nós no [Discord](https://discord.gg/PbGx9hz766).

## Por que o Noyce

- **Um worktree por agente.** Os agentes trabalham em paralelo sem editar o mesmo checkout.
- **Suas máquinas.** Rode agentes neste computador, no WSL ou em uma máquina SSH, com um terminal completo em cada uma.
- **Um só lugar para revisar.** Diffs com comentários por linha, o painel do Git e a revisão de pull requests ficam ao lado do chat.
- **Limites e transferência.** Uso e limites de cada agente, e um resumo do que está em aberto, decidido e alterado que deixa outro agente continuar a tarefa quando um fica sem cota.
- **Jake, o assistente para quem você escreve.** Diga o que precisa. Ele põe seus agentes para trabalhar, e nada sai sem o seu sim.
- **Testes em um aparelho real.** O agente controla um celular Android ou um Simulador do iOS no painel Device ao lado do chat, e você vê cada toque.
- **Controle pelo celular.** Acompanhe os chats, responda a aprovações e use terminais pelo celular ou por um navegador, com uma conexão criptografada de ponta a ponta.
- **Local e sem telemetria.** Os servidores só escutam em `127.0.0.1`, e `noyce doctor --network` lista todas as conexões que o Noyce pode fazer.

## Download

Última verificação: 2026-12-24 (v2.5.0)

| Plataforma | Obter o Noyce |
| :--- | :--- |
| **macOS, Linux** (sem avisos) | `curl -fsSL https://noyce.dev/downloads/install.sh \| bash`, depois `noyce console` abre o Noyce no navegador |
| **Qualquer plataforma** (sem avisos) | `npm install -g @noycedev/cli`, depois `noyce console` |
| **Homebrew** (macOS, Linux) | `brew install noycedev/noyce/noyce`, depois `noyce console` |
| **Scoop** (app de desktop do Windows) | `scoop bucket add noyce https://github.com/NoyceDev/scoop-noyce`, depois `scoop install noyce` |
| **Windows** | [Noyce-Setup.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup.exe) (x64), [Noyce-Setup-arm64.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup-arm64.exe) (Windows on ARM, compilado nativamente para ARM64); instalação por usuário, sem pedir permissão de administrador, e se atualiza sozinho |
| **App de desktop para macOS** | `Noyce-<version>-arm64.dmg` (Apple silicon), `Noyce-<version>-x64.dmg` (Intel), na [versão mais recente](https://noyce.dev/downloads) |
| **App de desktop para Linux** | `noyce-desktop_<version>_amd64.deb`, `Noyce-linux-x64-<version>.zip`, na [versão mais recente](https://noyce.dev/downloads) |
| **Android** | `noyce-android-<version>.apk` (Android 8 ou superior; permita instalações pelo navegador quando solicitado) |
| **Arquivos da CLI** | Os arquivos da CLI e o `SHA256SUMS` na página de versões |

Cada arquivo aparece com a sua soma SHA-256 em [noyce.dev/downloads](https://noyce.dev/downloads).

<details>
<summary>Instalação silenciosa, somas de verificação e WSL</summary>

```powershell
# Windows (PowerShell)
irm https://noyce.dev/downloads/install.ps1 | iex

# Instalação silenciosa (o Noyce-Setup-arm64.exe no Windows on ARM aceita as mesmas opções)
Noyce-Setup.exe /VERYSILENT /TASKS="desktopicon,addtopath"
```

Os instaladores do Windows não têm assinatura Authenticode, então o SmartScreen pode exibir um aviso. Os apps do macOS não são notarizados, então o Gatekeeper pode pedir confirmação. O Windows (x64 e ARM64) é a única plataforma cujo app de desktop instala as atualizações sozinho. O app de desktop para Windows on ARM (Noyce-Setup-arm64.exe) é compilado nativamente para ARM64, então roda sem emulação x64. No Windows, o Noyce lê as distribuições WSL em execução e inicia os agentes dentro delas. Seus dados continuam em `~/.noyce` ao atualizar ou reinstalar. [noyce.dev/docs/install-unsigned](https://noyce.dev/docs/install-unsigned)

</details>

## Início rápido

1. Instale e faça login por conta própria em pelo menos uma CLI de agente, por exemplo `claude`, `codex`, `agy` ou `opencode`.
2. Abra o Noyce pelo app de desktop, ou execute `noyce console` para abri-lo no navegador. O daemon local só escuta em `127.0.0.1`.
3. Escolha uma pasta de projeto ou um repositório e um agente, conclua qualquer aviso de primeiro uso no terminal do espaço de trabalho e comece a conversar.
4. Execute `noyce doctor` para verificar as CLIs detectadas, as pastas de logs e todas as conexões de saída.

## Jake

Jake é o assistente do Noyce. Você escreve para ele com palavras comuns, no computador, no celular ou pelo Slack ou Discord com o seu próprio bot.

- **Trabalho.** Dê a ele um ticket do Linear, GitHub, GitLab ou Jira, uma revisão ou uma pergunta sobre o código. Diga qual agente, modelo e computador quer, ou deixe com ele. Um toque abre o chat que ele iniciou.
- **Vários agentes, vários computadores.** Basta uma mensagem: "Peça ao Codex para revisar o plano e depois ao Antigravity para construir no Mac mini." As etapas seguem em ordem, o código vai junto sem push nem merge, e uma única mensagem mostra quem faz o quê e onde.
- **Coisas do dia a dia.** Lembretes, timers, listas, e seu calendário e e-mail depois de conectados.
- **Enquanto você está fora.** Ele só começa tickets sozinho quando seguem uma regra que você definiu. Se travar, ele para e diz por quê.
- **O seu sim.** Ele pergunta antes de fazer push, merge, apagar, comentar ou enviar. Você pode liberar tipos de ação específicos; e-mail sempre pergunta.

Ele pensa com um dos agentes que você já tem, então não há outra assinatura, e o trabalho dele conta nos limites desse agente. Um dos seus computadores precisa estar ligado.

## Veja em ação

Cada clipe abaixo é o app real funcionando com dados de demonstração inventados.

<table>
<tr>
<td width="40%" valign="top">

<h3>Limites e alternativa</h3>

O Claude Code está perto do limite. Com um clique, o chat passa para o Codex: inteiro se for curto ou, se não, como um resumo do que está em aberto, decidido, alterado e falhando.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/limits.webp" type="image/webp"><img src="media/limits.poster.jpg" alt="Clicar em Switch to Codex em um aviso de limite, depois do qual o chat continua com o Codex" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Painel Device</h3>

Seu agente testa em um celular de verdade. Conecte um celular Android por USB ou Wi-Fi, um emulador ou um Simulador do iOS em um Mac, e a tela dele aparece ao vivo ao lado do chat. Pela ferramenta `noyce_device` o agente lê a estrutura da tela, toca, digita e confere logs e falhas. Ele só instala e abre o app que você vinculou, e você pode pará-lo a qualquer momento.

<a href="https://noyce.dev/docs/devices-and-targets">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/devices.webp" type="image/webp"><img src="media/devices.poster.jpg" alt="Um agente tocando em um app de demonstração em um celular Android no painel Device ao lado do chat" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Agentes em máquinas SSH</h3>

Adicione uma máquina que você acessa por SSH e o Noyce verifica quais agentes estão instalados e com login feito nela. Abra um terminal completo nela, ou rode ali o comando de instalação ou de login com um botão. Os chats dela levam o nome da máquina, como "Codex on build-box".

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/machines.webp" type="image/webp"><img src="media/machines.poster.jpg" alt="Configurações, Machines: uma máquina SSH com seus agentes, um terminal aberto nela e o Run in terminal digitando o comando de login do Codex" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Começar por um repositório</h3>

Escolha um repositório no GitHub, GitLab ou Bitbucket, ou cole um endereço de clone. O Noyce clona, cria o worktree do chat e pergunta o quanto confiar no projeto antes de o agente começar. Também funciona em uma máquina SSH: o clone é feito nessa máquina, e o seu login daqui é usado só para esse clone e nunca fica salvo lá.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/repository.webp" type="image/webp"><img src="media/repository.poster.jpg" alt="Escolhendo um repositório do GitHub para um chat novo, as etapas do clone e a pergunta de confiança do projeto antes de o agente começar" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Workers</h3>

Entregue partes de um trabalho a outros agentes. Cada worker roda no seu próprio worktree, e o Noyce inicia os próximos conforme os anteriores terminam.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/workers.webp" type="image/webp"><img src="media/workers.poster.jpg" alt="O painel de workers e o botão New plan para entregar partes de um trabalho a outros agentes" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Revisar diffs</h3>

Abra um arquivo alterado, comente uma linha e envie a revisão ao agente. Os comentários continuam ancorados às suas linhas.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/review.webp" type="image/webp"><img src="media/review.poster.jpg" alt="Adicionar um comentário de revisão a uma linha de um diff e enviá-lo ao agente" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Pull requests</h3>

Veja o estado de um pull request, suas verificações e seus threads de revisão, e envie ao agente as verificações que falharam sem sair do Noyce. Funciona com GitHub, GitLab e Bitbucket.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/pr.webp" type="image/webp"><img src="media/pr.poster.jpg" alt="Um pull request com sua conversa, seus arquivos alterados e uma verificação com falha" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Controle pelo celular</h3>

Abra o mesmo espaço de trabalho em um celular ou em qualquer navegador, por um relay criptografado de ponta a ponta, enquanto o seu computador estiver online. Chats, aprovações e terminais funcionam lá.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/phone.webp" type="image/webp"><img src="media/phone.poster.jpg" alt="O espaço de trabalho do Noyce em um celular: abrir um chat e clicar em Switch to Codex no aviso de limite" width="100%"></picture>

</td>
</tr>
</table>

<details>
<summary><b>Mais recursos</b></summary>

<table>
<tr>
<td width="40%" valign="top">

<h3>Espaço de trabalho, editor e terminais</h3>

Organize os painéis em uma grade, vá a qualquer arquivo com Quick Open, edite no Monaco e execute comandos em um terminal do espaço de trabalho ao lado do chat.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/workspace.webp" type="image/webp"><img src="media/workspace.poster.jpg" alt="Abrir um arquivo com Quick Open no editor, com um terminal do espaço de trabalho abaixo" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Painel do Git</h3>

Prepare mudanças, escreva uma mensagem de commit e faça o commit sem sair do Noyce. Branches, stashes e commits recentes ficam no mesmo painel.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/git.webp" type="image/webp"><img src="media/git.poster.jpg" alt="Preparar um arquivo alterado no painel do Git e fazer commit com uma mensagem" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Grafo de agentes</h3>

Veja turnos, chamadas de ferramentas e subagentes como um grafo, e encontre o pedido que está esperando por você.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/graph.webp" type="image/webp"><img src="media/graph.poster.jpg" alt="O grafo de agentes ocupando a janela, com uma solicitação de permissão que precisa de resposta" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Uso e limites</h3>

Tokens, estimativas a preço de API e janelas de limite de cada agente. Uma estimativa aparece como estimativa (~$1.20), e uma leitura que falta nunca aparece como zero.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/insights.webp" type="image/webp"><img src="media/insights.poster.jpg" alt="A tela Insights trocando de período, com um mapa de calor de atividade, o gasto por agente e os limites" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Automações</h3>

Execute um prompt em um horário ou quando algo acontece no GitHub, e revise o que cada execução mudou.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/automations.webp" type="image/webp"><img src="media/automations.poster.jpg" alt="Tarefas agendadas com suas últimas execuções e depois a lista de execuções que precisam de atenção" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Bots</h3>

Adicione um bot que recebe pedidos do Slack, do Discord, do GitHub ou do Linear. As pessoas que você listar rodam na hora; os demais pedidos esperam a sua aprovação.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/bots.webp" type="image/webp"><img src="media/bots.poster.jpg" alt="A aba Bots em Automações e o formulário Add a bot" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Plugins</h3>

Adicione plugins com temas de cor, prompts, presets de agentes de terminal e painéis. Antes de ativar, o Noyce mostra o que cada um adiciona e a que pode ter acesso.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/plugins.webp" type="image/webp"><img src="media/plugins.poster.jpg" alt="As configurações de Plugins com dois plugins instalados e o diálogo Add a plugin" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Servidores MCP</h3>

Mantenha uma única lista de servidores MCP e o Noyce a adiciona a cada chat, não importa qual agente o execute. Cada chat mostra quais servidores o agente recebeu e por que algum ficou de fora.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/mcp.webp" type="image/webp"><img src="media/mcp.poster.jpg" alt="A visão geral de um chat com os servidores MCP que o agente recebeu e um que ficou de fora, com o motivo" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Confiança do projeto</h3>

Escolha Ask, Trust edits, Trust fully ou Skip all permissions para cada projeto. Os dois últimos mostram um aviso antes de salvar.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/trust.webp" type="image/webp"><img src="media/trust.poster.jpg" alt="Escolher Trust edits e depois Trust fully com o seu aviso" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Relatar um problema</h3>

Envie um relatório de bug ou feedback pela barra de status. Os logs só vão se você marcar, e antes você pode ver uma prévia com dados ocultados.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/report.webp" type="image/webp"><img src="media/report.poster.jpg" alt="Digitar uma mensagem no formulário de relato e marcar Include Noyce logs" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Verificações do primeiro uso</h3>

No primeiro uso, o Noyce verifica cada CLI de agente e mostra o comando que resolve uma etapa pendente.

<a href="https://noyce.dev/docs">Saiba mais</a>

</td>
<td width="60%">

<picture><source srcset="media/onboarding.webp" type="image/webp"><img src="media/onboarding.poster.jpg" alt="A configuração inicial verificando quais CLIs de agentes estão instaladas" width="100%"></picture>

</td>
</tr>
</table>

### Também incluído

- **Tarefas.** Issues do GitHub, Linear e Jira em uma única página. Filtre o que está atribuído a você e depois inicie um chat ou um worktree para um issue, neste computador ou em uma máquina SSH, ou envie para um chat que já está trabalhando.
- **Worktrees.** Cada agente pode rodar no seu próprio worktree, com a branch visível no cabeçalho do chat.
- **Comparar.** Envie um pedido a dois agentes, cada um no seu próprio worktree, e fique com a resposta que preferir.
- **Chat lateral.** Selecione um trecho de uma resposta e faça uma pergunta em um chat lateral sem atrapalhar o principal.
- **Selecionar e enviar ao agente.** Selecione texto em qualquer arquivo aberto, ou arraste sobre parte de uma imagem ou página de PDF, e envie com o nome do arquivo e as linhas.
- **Feed de atividade.** Um único feed do que os agentes fizeram em todos os worktrees, com o que precisa de você no topo.
- **Painel de navegador e Annotate.** No app de desktop, fixe notas em uma página e envie ao agente com uma captura de tela e o código do elemento.
- **Hosts remotos.** Entre em um host sem interface com `noyce account login` e registre-o com `noyce host`, ou adicione máquinas SSH em Settings > Machines.
- **A CLI `noyce`.** Automatize worktrees, sessões, workers, agendamentos e o navegador.
- **Cartões de pergunta e modo plano.** Responda a uma pergunta do Claude Code ou do Codex em um cartão, no desktop ou no celular. Um botão Plan mode aparece para os agentes que têm esse modo.
- **Todos os comandos de barra.** Digite `/` para listar os comandos do próprio agente. Comandos que precisam da tela do próprio agente abrem no terminal dele, com um botão Open in terminal.
- **Esforço de raciocínio e compactação.** Escolha o esforço de raciocínio do Claude Code em cada chat e compacte um contexto longo com um botão.
- **Passagem de chats longos.** Quando um chat longo passa para outro agente, vai como um resumo: o que está em aberto, o que foi decidido, os arquivos alterados, os testes que falham e a conversa mais recente. Leia e edite antes, diga o que fazer em seguida ou peça ao agente que sai para acrescentar um resumo.
- **Estado do chat.** O Overview mostra os pedidos em aberto, tarefas, testes, decisões e arquivos alterados que o Noyce encontrou em um chat. Marque como feitos, corrija ou marque uma mensagem você mesmo.
- **Agentes no painel de navegador.** Os agentes podem clicar, digitar e rolar no painel de navegador do próprio chat enquanto você acompanha, com um botão Stop. Eles podem preencher um campo de senha, mas o Noyce mostra só o tamanho e nunca devolve o valor, e não podem digitar em campos de cartão, banco ou código de uso único.
- **Running.** Veja as tarefas em segundo plano, os processos e as portas que o agente de cada chat deixou rodando, além dos contêineres Docker e dos pods Kubernetes neste computador e nas suas máquinas SSH. Stop também encerra os terminais em segundo plano que o Codex iniciou.
- **Ferramentas de integração.** Faça login no GitHub, GitLab, Bitbucket, Jira e Linear. Os agentes usam ferramentas tipadas para eles, e cada escrita pede sua confirmação antes, a menos que você permita em Agent tools. No Linear, os agentes podem listar, ler, criar e comentar issues, e mudar o estado delas.
- **Agentes organizam painéis.** Os agentes podem ver, abrir, dividir e redimensionar os painéis do espaço de trabalho do próprio chat.
- **Copiar e colar no terminal.** Ctrl+C copia a seleção e, sem seleção, interrompe; Ctrl+V ou Shift+Insert colam, e o clique direito copia ou cola.
- **Versões dos modelos Claude.** O menu de modelos mostra os modelos Claude pela versão com que seus chats rodaram, como Opus 5.5.
- **Suas cores.** Um tema escuro totalmente preto, o padrão, e um claro e quente. Settings > Appearance tem predefinição, fundo, texto e cor de destaque para cada um, e o tamanho da fonte.
- **Mensagens em espera.** O que você envia enquanto o agente trabalha espera no fim do chat. Ali você pode enviar já, editar ou remover.
- **Notificações.** Elas dizem o nome do chat e começam com o que o agente disse, criptografadas para o seu celular. Escolha do que quer ser avisado e defina horas de silêncio.
- **Conexão contínua no Android.** Opcional: mantém a ligação enquanto os agentes trabalham, com uma pequena notificação que diz quem está trabalhando e quem precisa de você.
- **Hábitos dos agentes.** Peça a todos os agentes que confiram seus limites antes de um trabalho longo e anexem provas antes de um pull request, em geral ou por projeto.
- **Limites exatos para cada provedor.** Um botão para cada um, Claude, Codex e Antigravity, no cartão de cada agente em Settings > Agents.
- **Seletor de shell.** Abra um terminal do espaço de trabalho no PowerShell, no Prompt de Comando, no Git Bash, em uma distro do WSL ou em qualquer shell de `/etc/shells`.
- **Bot do Discord.** Receba pedidos do Discord com comandos `/noyce` e botões Approve e Deny. Quando dois computadores compartilham o token de um bot, só um responde. Mencionar o cargo do bot também funciona, e as mensagens que ele não respondeu ficam registradas com o motivo.
- **Padrão para todos os bots.** Defina um agente, um modelo e um esforço de raciocínio para todos os bots deixados em Default.
- **Logins por ambiente.** Este computador e cada distro do WSL mantêm seu próprio login do Claude (a menos que você ative a sincronização de logins para essa distro) e seu próprio token de longa duração. Bots e agendamentos verificam se o agente está logado antes de começar e, se não estiver, dizem como resolver.
- **Sincronização de logins.** Desativada até você ativá-la em Settings > Machines. Mantém iguais os logins do Claude Code, Codex e OpenCode que você escolher nas suas máquinas SSH, nas suas distros do WSL e nos outros computadores com Noyce que você aprovar digitando o código de 20 dígitos deles. Entre computadores, eles passam pela sua conta com criptografia de ponta a ponta. Um login do Codex ou do Claude Code renovado em uma máquina SSH ou no WSL só volta se for da mesma conta; renovações do OpenCode lá nunca são trazidas de volta. Uma renovação neste computador sempre vai para lá.
- **Aprovações de ferramentas MCP para o Codex.** Nos chats do Codex em modo protocolo, o pedido do Codex para rodar uma ferramenta MCP aparece como um cartão de aprovação no desktop e no celular.
- **Chats offline no celular.** O celular guarda uma cópia criptografada dos seus 30 chats mais recentes, que você pode ler com o desktop desligado.
- **Player de mídia.** Veja o que está tocando e controle pela barra de status. Conecte o Spotify para ver a fila, os dispositivos e a biblioteca.

</details>

## Funciona com

O Noyce executa as CLIs oficiais que você instalou. O que funciona em cada uma depende da versão da CLI, do seu login e do plano do seu provedor.

<p align="center"><b>Claude Code</b> &middot; <b>Codex</b> &middot; <b>Antigravity</b> &middot; <b>OpenCode</b> &middot; qualquer agente de linha de comando no seu PATH</p>

| Agente | Sessões, uso, limites | Iniciar e retomar | Aprovações remotas | Destino de transferência |
| :--- | :--- | :--- | :--- | :--- |
| **Claude Code** | Sim | Sim | Sim | Sim |
| **Codex** | Sim | Sim | Modo de protocolo opcional | Sim |
| **Antigravity** | Sim | Sim | Modo de protocolo opcional | Sim |
| **OpenCode** | Adaptador de logs | Inicializador | Não coberto | Não coberto |
| **Qualquer outra CLI** | Não | Agente de terminal no seu próprio worktree | Não | Não |

As aprovações dependem do que o provedor expõe. Observar um agente não prova controle hospedado, histórico completo, troca de modelo nem cobertura de limites, então teste a sua própria versão da CLI.

## Plataformas

| Plataforma | Distribuição | Verificado em |
| :--- | :--- | :--- |
| **Windows x64** | `Noyce-Setup.exe`, zip, npm, Scoop | CI, incluindo instalação, reinstalação e desinstalação |
| **Windows arm64** | `Noyce-Setup-arm64.exe`, zip portátil, zip da CLI, npm, Scoop | CI em uma máquina Windows on ARM, incluindo instalação, reinstalação e desinstalação |
| **macOS** (Apple silicon, Intel) | `Noyce-<version>-arm64.dmg`, `Noyce-<version>-x64.dmg`, zip, CLI, npm | Build no CI e teste de fumaça do pacote |
| **Linux x64** | `noyce-desktop_<version>_amd64.deb`, zip, CLI, npm | Build no CI e teste de fumaça do pacote |
| **Linux arm64** | CLI, npm | Build nativo no CI |
| **Android 8+** | APK | Faz par com o app de desktop |

## Privacidade e confiança

- **Somente loopback.** Os servidores locais escutam em `127.0.0.1` e exigem um token bearer além de verificar `Host` e `Origin`.
- **Sem telemetria.** Sem análises e sem envio automático. `noyce doctor --network` lista cada endpoint de saída: a verificação de atualizações, a atualização opcional dos limites do provedor e o relay criptografado opcional.
- **Histórico com dados ocultados.** Os resumos de atividade têm dados sensíveis ocultados antes de serem salvos. Isso reduz a exposição, mas não garante confidencialidade. Os logs dos próprios agentes são somente leitura.
- **Não eleva permissões por conta própria.** O Noyce só passa `--dangerously-skip-permissions` (Claude Code, Antigravity) ou `--dangerously-bypass-approvals-and-sandbox` (Codex) para um projeto que você colocar em Skip all permissions, e nunca em retomadas automáticas, tarefas agendadas ou execuções de bots.
- **Números honestos.** Cada contagem de tokens, custo e limite é guardada com a forma como foi medida. As estimativas dizem isso em palavras claras, e o que um agente não informa aparece como não informado.
- **Remoto criptografado.** O acesso por celular e navegador passa por um relay criptografado de ponta a ponta. Ele ainda não passou por uma revisão de segurança independente.

## Comparação com outras ferramentas

Uma comparação de capacidades com ferramentas de código aberto parecidas. As capacidades mudam com frequência, então confira cada projeto antes de confiar em uma linha.

| Recurso | Noyce | ccusage | CodexBar | Happy | Vibe Kanban |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Uso e custo a partir dos logs do agente | Sim | Sim | Sim | Não | Parcial |
| Janelas de limite ao vivo | Sim | Parcial | Sim | Não | Não |
| Iniciar e retomar agentes | Sim | Não | Não | Parcial | Sim |
| Transferência para outro agente quando um limite acaba | Sim | Não | Não | Não | Não |
| Controle por celular ou navegador, criptografado de ponta a ponta | Sim | Não | Não | Sim | Parcial |
| Windows e Linux | Sim | Sim | Foco em macOS | Varia | Sim |

O Noyce é mais novo que as ferramentas de propósito único, e os caminhos de Remote e de transferência tiveram menos uso real. Mais detalhes em [docs/comparison.md](../../docs/comparison.md).

## Perguntas frequentes

<details>
<summary><b>Preciso de uma conta?</b></summary>

Não. O Noyce inicia sem uma. Você mesmo precisa fazer login nas CLIs dos agentes. Uma conta do Noyce só é necessária para o Remote por celular e navegador.

</details>

<details>
<summary><b>Quais agentes funcionam?</b></summary>

Claude Code, Codex e Antigravity têm suporte completo. O OpenCode tem um adaptador de logs e um inicializador. Qualquer outra CLI no seu PATH roda como agente de terminal no seu próprio worktree, sem chat estruturado, uso, limites, retomada nem transferência.

</details>

<details>
<summary><b>Ele envia meu código para algum lugar?</b></summary>

O próprio Noyce não tem telemetria e guarda seu estado em `~/.noyce`. As CLIs dos seus agentes conversam com os próprios provedores, como sempre. Execute `noyce doctor --network` para ver todas as conexões que o Noyce pode fazer.

</details>

<details>
<summary><b>Qual a diferença de rodar agentes em um terminal?</b></summary>

Cada agente tem seu próprio worktree, branch e terminal, e você ganha revisão de diffs, pull requests, uso e limites, transferência e controle pelo celular em um só app. Os agentes continuam sendo as CLIs oficiais.

</details>

<details>
<summary><b>O Windows ou o macOS exibe um aviso na instalação.</b></summary>

Os instaladores do Windows não têm assinatura Authenticode e o app do macOS não é notarizado. Cada versão publica somas SHA-256 para você verificar os arquivos.

</details>

<details>
<summary><b>Onde ficam os meus dados?</b></summary>

Em `~/.noyce`, ou na pasta indicada em `NOYCE_HOME`. Os logs dos agentes em `~/.claude`, `~/.codex` e `~/.gemini` só são lidos.

</details>

<details>
<summary><b>Como relato um problema?</b></summary>

Use o botão de bandeira na barra de status, ou abra uma [issue](https://github.com/NoyceDev/noyce/issues/new/choose). Não cole logs de agentes sem tratamento que tenham prompts privados, código ou chaves.

</details>

## Comunidade

- Faça uma pergunta ou compartilhe uma ideia em [Discussions](https://github.com/NoyceDev/noyce/discussions).
- Relate um bug ou peça um recurso em [Issues](https://github.com/NoyceDev/noyce/issues/new/choose), ou peça um novo agente com o formulário de solicitação de adaptador.
- Procure uma primeira tarefa em [good first issues](https://github.com/NoyceDev/noyce/contribute).

## Contribuindo

Contribuições são bem-vindas. Leia [docs/CONTRIBUTING.md](../CONTRIBUTING.md) (exige assinatura DCO), [SECURITY.md](../../SECURITY.md) e [CODE_OF_CONDUCT.md](../../CODE_OF_CONDUCT.md). A lógica de negócio está em Rust dentro de `crates/`, e o app é TypeScript dentro de `web/` e `apps/desktop/`.

<details>
<summary>Comandos de desenvolvimento</summary>

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
cd web && npm ci && npm test
```

</details>

## Arquitetura

<details>
<summary>Estrutura de crates</summary>

Direção das dependências: `core` <- `adapters`, `store`, `platform`, `pty` <- `ingest` <- `daemon` <- `cli`.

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

## Licença

O Noyce é licenciado sob a [Apache License 2.0](../../LICENSE). O nome e o logotipo são regidos por [TRADEMARKS.md](../../TRADEMARKS.md).
