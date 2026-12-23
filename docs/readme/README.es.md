<!-- Traducido de README.md en el commit d392770b. La fuente de referencia es el README en inglés. -->

<h1 align="center"><img src="media/logo.svg" alt="Noyce logo" width="56" align="absmiddle"> Noyce</h1>

<h2 align="center">Ejecuta Claude Code, Codex, Antigravity, OpenCode y cualquier agente de línea de comandos en paralelo.</h2>

<p align="center"><b><a href="https://github.com/NoyceDev/noyce/releases/latest">Descargar</a></b> &middot; <a href="https://noyce.dev">Sitio web</a> &middot; <a href="https://noyce.dev/docs">Documentación</a> &middot; <a href="https://noyce.dev/changelog">Registro de cambios</a> &middot; <a href="https://discord.gg/PbGx9hz766">Discord</a></p>

<p align="center">
  <a href="https://github.com/NoyceDev/noyce/releases/latest"><img src="https://img.shields.io/github/v/release/NoyceDev/noyce?color=B85A2A" alt="Latest release"></a>
  <a href="https://github.com/NoyceDev/noyce/releases"><img src="https://img.shields.io/github/downloads/NoyceDev/noyce/total?color=B85A2A" alt="Downloads"></a>
  <a href="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml"><img src="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="https://discord.gg/PbGx9hz766"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Join the Noyce Discord"></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-444" alt="Platforms: Windows, macOS, Linux, Android">
</p>

<p align="center"><sub><a href="https://github.com/NoyceDev/noyce/blob/main/README.md">English</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.zh-CN.md">简体中文</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ja.md">日本語</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.es.md">Español</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.pt-BR.md">Português (Brasil)</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ko.md">한국어</a></sub></p>

<p align="center"><a href="https://github.com/NoyceDev/noyce/releases/latest"><picture><source srcset="media/parallel.webp" type="image/webp"><img src="media/parallel.poster.jpg" alt="Chats de Claude Code, Codex y Antigravity uno al lado del otro en una ventana; Claude Code se acerca a su límite y pasa la tarea a Codex con un clic" width="960"></picture></a></p>

## Qué es Noyce

Noyce, the open-source Agentic Development Environment (entorno de desarrollo con agentes de código abierto), es una aplicación de escritorio que ejecuta los agentes de programación con IA que ya usas: Claude Code, Codex, Antigravity, OpenCode y cualquier otro agente de línea de comandos. Cada agente tiene su propio worktree de Git, su rama y su terminal. Revisas los diffs, abres la pull request y sigues desde el teléfono. Funciona en tu propio equipo, y los agentes también pueden ejecutarse en tus propias máquinas por SSH. No necesita cuenta para empezar y no tiene telemetría. El agente y su proveedor hacen la programación con tu propio inicio de sesión del proveedor; Noyce solo lo guarda o lo sustituye si guardas un token de Claude de larga duración o activas la sincronización de inicios de sesión.

**Estado:** Noyce es nuevo y cambia rápido. Si algo falla, [abre un issue](https://github.com/NoyceDev/noyce/issues/new/choose) o cuéntanos en [Discord](https://discord.gg/PbGx9hz766).

## Por qué Noyce

- **Un worktree por agente.** Los agentes trabajan en paralelo sin editar la misma copia de trabajo.
- **Tus máquinas.** Ejecuta agentes en este equipo, en WSL o en una máquina SSH, con una terminal completa en cada una.
- **Un solo lugar para revisar.** Diffs con comentarios por línea, el panel de Git y la revisión de pull requests están junto al chat.
- **Límites y traspaso.** Uso y límites de cada agente, y un resumen de lo pendiente, lo decidido y lo modificado que permite a otro agente continuar la tarea cuando uno se queda sin cuota.
- **Jake, el asistente al que le escribes.** Dile lo que necesitas. Él pone a trabajar a tus agentes, y nada sale hasta que dices que sí.
- **Pruebas en un dispositivo real.** El agente maneja un teléfono Android o un simulador de iOS en el panel Device junto al chat, y tú ves cada toque.
- **Control desde el teléfono.** Sigue los chats, responde a las aprobaciones y usa terminales desde el teléfono o un navegador, con una conexión cifrada de extremo a extremo.
- **Local y sin telemetría.** Los servidores solo escuchan en `127.0.0.1`, y `noyce doctor --network` lista todas las conexiones que Noyce puede hacer.

## Descarga

Última verificación: 2026-12-24 (v2.5.0)

| Plataforma | Obtener Noyce |
| :--- | :--- |
| **macOS, Linux** (sin avisos) | `curl -fsSL https://noyce.dev/downloads/install.sh \| bash`, luego `noyce console` abre Noyce en tu navegador |
| **Cualquier plataforma** (sin avisos) | `npm install -g @noycedev/cli`, luego `noyce console` |
| **Homebrew** (macOS, Linux) | `brew install noycedev/noyce/noyce`, luego `noyce console` |
| **Scoop** (app de escritorio de Windows) | `scoop bucket add noyce https://github.com/NoyceDev/scoop-noyce`, luego `scoop install noyce` |
| **Windows** | [Noyce-Setup.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup.exe) (x64), [Noyce-Setup-arm64.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup-arm64.exe) (Windows on ARM, compilado de forma nativa para ARM64); instalación por usuario, sin pedir permisos de administrador, se actualiza sola |
| **App de escritorio para macOS** | `Noyce-<version>-arm64.dmg` (Apple silicon), `Noyce-<version>-x64.dmg` (Intel), desde la [última versión](https://noyce.dev/downloads) |
| **App de escritorio para Linux** | `noyce-desktop_<version>_amd64.deb`, `Noyce-linux-x64-<version>.zip`, desde la [última versión](https://noyce.dev/downloads) |
| **Android** | `noyce-android-<version>.apk` (Android 8 o posterior; permite las instalaciones desde tu navegador cuando te lo pida) |
| **Archivos de la CLI** | Los archivos de la CLI y `SHA256SUMS` en la página de versiones |

Cada archivo aparece con su suma SHA-256 en [noyce.dev/downloads](https://noyce.dev/downloads).

<details>
<summary>Instalación silenciosa, sumas de comprobación y WSL</summary>

```powershell
# Windows (PowerShell)
irm https://noyce.dev/downloads/install.ps1 | iex

# Instalación silenciosa (Noyce-Setup-arm64.exe en Windows on ARM admite las mismas opciones)
Noyce-Setup.exe /VERYSILENT /TASKS="desktopicon,addtopath"
```

Los instaladores de Windows no tienen firma Authenticode, así que SmartScreen puede mostrar un aviso. Las apps de macOS no están notarizadas, así que Gatekeeper puede pedirte confirmación. Windows (x64 y ARM64) es la única plataforma cuya app de escritorio instala las actualizaciones por sí sola. La app de escritorio para Windows on ARM (Noyce-Setup-arm64.exe) está compilada de forma nativa para ARM64, así que funciona sin emulación x64. En Windows, Noyce lee las distribuciones WSL en ejecución y lanza los agentes dentro de ellas. Tus datos permanecen en `~/.noyce` al actualizar o reinstalar. [noyce.dev/docs/install-unsigned](https://noyce.dev/docs/install-unsigned)

</details>

## Inicio rápido

1. Instala e inicia sesión tú mismo en al menos una CLI de agente, por ejemplo `claude`, `codex`, `agy` o `opencode`.
2. Abre Noyce desde la app de escritorio, o ejecuta `noyce console` para abrirlo en el navegador. El daemon local solo escucha en `127.0.0.1`.
3. Elige una carpeta de proyecto o un repositorio y un agente, termina cualquier aviso de primer uso en la terminal del espacio de trabajo y empieza a chatear.
4. Ejecuta `noyce doctor` para revisar las CLI detectadas, las carpetas de registros y todas las conexiones salientes.

## Jake

Jake es el asistente de Noyce. Le escribes con palabras normales, en tu equipo, en el teléfono o desde Slack o Discord con tu propio bot.

- **Trabajo.** Dale un ticket de Linear, GitHub, GitLab o Jira, una revisión o una pregunta sobre el código. Di qué agente, modelo y equipo quieres, o déjalo en sus manos. Con un toque abres el chat que inició.
- **Varios agentes, varios equipos.** Basta un mensaje: «Que Codex revise el plan y luego Antigravity lo construya en el Mac mini». Los pasos van en orden, el código viaja sin push ni fusión, y un solo mensaje muestra quién hace qué y dónde.
- **Cosas de cada día.** Recordatorios, temporizadores, listas, y tu calendario y correo cuando los conectes.
- **Mientras no estás.** Solo empieza tickets por su cuenta cuando cumplen una regla que tú pusiste. Si se atasca, se detiene y te dice por qué.
- **Tu sí.** Pregunta antes de hacer push, fusionar, borrar, comentar o enviar. Puedes permitir tipos de acción concretos; el correo siempre pregunta.

Piensa con uno de los agentes que ya tienes, así que no hay otra suscripción, y su trabajo cuenta en los límites de ese agente. Uno de tus equipos tiene que estar encendido.

## Míralo en acción

Cada clip es la aplicación real funcionando con datos de demostración inventados.

<table>
<tr>
<td width="40%" valign="top">

<h3>Límites y relevo</h3>

Claude Code está cerca de su límite. Con una pulsación, el chat pasa a Codex: entero si es corto y, si no, como un resumen de lo pendiente, lo decidido, lo modificado y lo que falla.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/limits.webp" type="image/webp"><img src="media/limits.poster.jpg" alt="Pulsar Switch to Codex en un aviso de límite, tras lo cual el chat continúa con Codex" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Panel Device</h3>

Tu agente prueba en un teléfono real. Conecta un teléfono Android por USB o Wi-Fi, un emulador o un simulador de iOS en un Mac, y su pantalla se ve en directo junto al chat. Con la herramienta `noyce_device` el agente lee la estructura de la pantalla, toca, escribe y revisa los registros y los cierres inesperados. Solo instala y abre la app que vinculaste, y puedes detenerlo en cualquier momento.

<a href="https://noyce.dev/docs/devices-and-targets">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/devices.webp" type="image/webp"><img src="media/devices.poster.jpg" alt="Un agente tocando una app de demostración en un teléfono Android en el panel Device junto al chat" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Agentes en máquinas SSH</h3>

Añade una máquina a la que llegas por SSH y Noyce comprueba qué agentes están instalados y con sesión iniciada allí. Abre una terminal completa en ella, o ejecuta allí el comando de instalación o de inicio de sesión con un botón. Sus chats llevan su nombre, como "Codex on build-box".

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/machines.webp" type="image/webp"><img src="media/machines.poster.jpg" alt="Ajustes, Machines: una máquina SSH con sus agentes, una terminal abierta en ella y Run in terminal escribiendo el comando de inicio de sesión de Codex" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Empezar desde un repositorio</h3>

Elige un repositorio de GitHub, GitLab o Bitbucket, o pega una dirección para clonar. Noyce lo clona, crea el worktree del chat y te pregunta cuánto confiar en el proyecto antes de que arranque el agente. También funciona en una máquina SSH: el clon se hace en esa máquina, y tu inicio de sesión de aquí se usa solo para ese clon y nunca se guarda allí.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/repository.webp" type="image/webp"><img src="media/repository.poster.jpg" alt="Eligiendo un repositorio de GitHub para un chat nuevo, los pasos del clonado y la pregunta de confianza del proyecto antes de que arranque el agente" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Workers</h3>

Reparte partes de un trabajo entre otros agentes. Cada worker se ejecuta en su propio worktree, y Noyce lanza los siguientes a medida que terminan los anteriores.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/workers.webp" type="image/webp"><img src="media/workers.poster.jpg" alt="El panel de workers y el botón New plan para repartir partes de un trabajo entre otros agentes" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Revisar diffs</h3>

Abre un archivo modificado, comenta una línea y envía la revisión al agente. Los comentarios siguen anclados a sus líneas.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/review.webp" type="image/webp"><img src="media/review.poster.jpg" alt="Añadir un comentario de revisión a una línea de un diff y enviarlo al agente" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Pull requests</h3>

Consulta el estado de una pull request, sus comprobaciones y sus hilos de revisión, y envía al agente las comprobaciones fallidas sin salir de Noyce. Funciona con GitHub, GitLab y Bitbucket.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/pr.webp" type="image/webp"><img src="media/pr.poster.jpg" alt="Una pull request con su conversación, sus archivos modificados y una comprobación fallida" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Control desde el teléfono</h3>

Abre el mismo espacio de trabajo desde un teléfono o cualquier navegador mediante un relé cifrado de extremo a extremo, mientras tu equipo esté conectado. Los chats, las aprobaciones y las terminales funcionan ahí.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/phone.webp" type="image/webp"><img src="media/phone.poster.jpg" alt="El espacio de trabajo de Noyce en un teléfono: abrir un chat y pulsar Switch to Codex en el aviso de límite" width="100%"></picture>

</td>
</tr>
</table>

<details>
<summary><b>Más funciones</b></summary>

<table>
<tr>
<td width="40%" valign="top">

<h3>Espacio de trabajo, editor y terminales</h3>

Coloca los paneles en una cuadrícula, salta a cualquier archivo con Quick Open, edita en Monaco y ejecuta comandos en una terminal del espacio de trabajo junto al chat.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/workspace.webp" type="image/webp"><img src="media/workspace.poster.jpg" alt="Abrir un archivo con Quick Open en el editor, con una terminal del espacio de trabajo debajo" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Panel de Git</h3>

Prepara cambios, escribe un mensaje de commit y haz el commit sin salir de Noyce. Las ramas, los stashes y los commits recientes están en el mismo panel.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/git.webp" type="image/webp"><img src="media/git.poster.jpg" alt="Preparar un archivo modificado en el panel de Git y hacer commit con un mensaje" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Grafo de agentes</h3>

Ve los turnos, las llamadas a herramientas y los subagentes como un grafo, y localiza la petición que espera tu respuesta.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/graph.webp" type="image/webp"><img src="media/graph.poster.jpg" alt="El grafo de agentes ocupando la ventana, con una solicitud de permiso que necesita respuesta" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Uso y límites</h3>

Tokens, estimaciones a precio de API y ventanas de límite de cada agente. Una estimación se lee como tal (~$1.20), y una lectura que falta nunca se muestra como cero.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/insights.webp" type="image/webp"><img src="media/insights.poster.jpg" alt="La pantalla Insights cambiando de rango, con un mapa de calor de actividad, el gasto por agente y los límites" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Automatizaciones</h3>

Ejecuta un prompt según un horario o cuando pasa algo en GitHub, y revisa qué cambió cada ejecución.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/automations.webp" type="image/webp"><img src="media/automations.poster.jpg" alt="Tareas programadas con sus últimas ejecuciones y después la lista de ejecuciones que requieren atención" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Bots</h3>

Añade un bot que reciba peticiones de Slack, Discord, GitHub o Linear. Las personas que indiques se ejecutan al instante; el resto de peticiones espera tu aprobación.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/bots.webp" type="image/webp"><img src="media/bots.poster.jpg" alt="La pestaña Bots de Automatizaciones y el formulario Add a bot" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Plugins</h3>

Añade plugins con temas de color, prompts, presets de agentes de terminal y paneles. Antes de activarlo, Noyce muestra qué añade cada uno y a qué puede acceder.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/plugins.webp" type="image/webp"><img src="media/plugins.poster.jpg" alt="Los ajustes de Plugins con dos plugins instalados y el diálogo Add a plugin" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Servidores MCP</h3>

Mantén una sola lista de servidores MCP y Noyce la añade a cada chat, sea cual sea el agente que lo ejecute. Cada chat muestra qué servidores recibió su agente y por qué se dejó fuera alguno.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/mcp.webp" type="image/webp"><img src="media/mcp.poster.jpg" alt="La vista general de un chat con los servidores MCP que recibió su agente y uno que se dejó fuera, con el motivo" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Confianza del proyecto</h3>

Elige Ask, Trust edits, Trust fully o Skip all permissions para cada proyecto. Los dos últimos muestran una advertencia antes de guardar.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/trust.webp" type="image/webp"><img src="media/trust.poster.jpg" alt="Elegir Trust edits y después Trust fully con su advertencia" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Informar de un problema</h3>

Envía un informe de error o comentarios desde la barra de estado. Los registros solo se adjuntan si los marcas, y antes puedes ver una vista previa censurada.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/report.webp" type="image/webp"><img src="media/report.poster.jpg" alt="Escribir un mensaje en el formulario de informe y marcar Include Noyce logs" width="100%"></picture>

</td>
</tr>
<tr>
<td width="40%" valign="top">

<h3>Comprobaciones del primer uso</h3>

En el primer uso, Noyce comprueba cada CLI de agente y muestra el comando que arregla un paso pendiente.

<a href="https://noyce.dev/docs">Más información</a>

</td>
<td width="60%">

<picture><source srcset="media/onboarding.webp" type="image/webp"><img src="media/onboarding.poster.jpg" alt="La configuración inicial comprobando qué CLI de agentes están instaladas" width="100%"></picture>

</td>
</tr>
</table>

### También incluye

- **Tareas.** Issues de GitHub, Linear y Jira en una sola página. Filtra lo que tienes asignado y luego inicia un chat o un worktree para un issue, en este equipo o en una máquina SSH, o envíalo a un chat que ya esté trabajando.
- **Worktrees.** Cada agente puede ejecutarse en su propio worktree, con su rama visible en la cabecera del chat.
- **Comparar.** Envía una petición a dos agentes, cada uno en su propio worktree, y quédate con la respuesta que prefieras.
- **Chat lateral.** Selecciona texto de una respuesta y haz una pregunta en un chat lateral sin molestar al principal.
- **Seleccionar y enviar al agente.** Selecciona texto en cualquier archivo abierto, o arrastra sobre parte de una imagen o página de PDF, y envíalo con el nombre del archivo y las líneas.
- **Feed de actividad.** Un solo feed de lo que hicieron los agentes en todos los worktrees, con lo que te necesita arriba.
- **Panel de navegador y Annotate.** En la app de escritorio, fija notas en una página y envíalas al agente con una captura y el código del elemento.
- **Hosts remotos.** Inicia sesión en un host sin interfaz con `noyce account login` y regístralo con `noyce host`, o añade máquinas SSH en Settings > Machines.
- **La CLI `noyce`.** Automatiza worktrees, sesiones, workers, programaciones y el navegador.
- **Tarjetas de preguntas y modo plan.** Responde una pregunta de Claude Code o Codex en una tarjeta, en el escritorio o en tu teléfono. Aparece un interruptor Plan mode en los agentes que lo tienen.
- **Todos los comandos de barra.** Escribe `/` para ver los comandos propios del agente. Los que necesitan la pantalla del propio agente se abren en su terminal, con un botón Open in terminal.
- **Esfuerzo de razonamiento y compactar.** Elige el esfuerzo de razonamiento de Claude Code en cada chat y compacta un contexto largo con un botón.
- **Traspaso de chats largos.** Cuando un chat largo pasa a otro agente, va como un resumen: lo pendiente, lo decidido, los archivos modificados, las pruebas que fallan y la conversación más reciente. Léelo y edítalo antes, di qué hacer después o pide al agente saliente que añada un resumen.
- **Estado del chat.** Overview muestra las peticiones abiertas, tareas, pruebas, decisiones y archivos modificados que Noyce encontró en un chat. Márcalos como hechos, corrígelos o marca tú un mensaje.
- **Agentes en el panel de navegador.** Los agentes pueden hacer clic, escribir y desplazarse en el panel de navegador de su propio chat mientras miras, con un botón Stop. Pueden rellenar un campo de contraseña, pero Noyce solo muestra su longitud y nunca devuelve el valor, y no pueden escribir en campos de tarjeta, banco o códigos de un solo uso.
- **Running.** Mira las tareas en segundo plano, los procesos y los puertos que el agente de cada chat dejó en marcha, además de los contenedores de Docker y los pods de Kubernetes en este equipo y en tus máquinas SSH. Stop también cierra las terminales en segundo plano que inició Codex.
- **Herramientas de integración.** Inicia sesión en GitHub, GitLab, Bitbucket, Jira y Linear. Los agentes usan herramientas tipadas para ellos, y cada escritura te pide permiso antes, salvo que la permitas en Agent tools. En Linear, los agentes pueden listar, leer, crear y comentar issues, y cambiar su estado.
- **Los agentes ordenan paneles.** Los agentes pueden ver, abrir, dividir y cambiar de tamaño los paneles del espacio de trabajo de su propio chat.
- **Copiar y pegar en la terminal.** Ctrl+C copia la selección y, si no hay, interrumpe; Ctrl+V o Shift+Insert pegan, y el clic derecho copia o pega.
- **Versiones de los modelos de Claude.** El menú de modelos nombra los modelos de Claude por la versión con la que se ejecutaron tus chats, como Opus 5.5.
- **Tus colores.** Un tema oscuro negro puro, el predeterminado, y uno claro y cálido. Settings > Appearance tiene un preajuste, fondo, texto y color de acento para cada uno, y el tamaño de letra.
- **Mensajes en espera.** Lo que envías mientras el agente trabaja espera al final del chat. Allí puedes enviarlo ya, editarlo o quitarlo.
- **Notificaciones.** Nombran el chat y empiezan con lo que dijo el agente, cifradas para tu teléfono. Elige de qué te avisan y fija horas de silencio.
- **Conexión permanente en Android.** Opcional: mantiene el enlace mientras los agentes trabajan, con una pequeña notificación que dice quién trabaja y quién te necesita.
- **Hábitos de los agentes.** Pide a todos los agentes que revisen sus límites antes de un trabajo largo y que adjunten pruebas antes de una pull request, en general o por proyecto.
- **Límites exactos para cada proveedor.** Un interruptor para cada uno, Claude, Codex y Antigravity, en la tarjeta de cada agente en Settings > Agents.
- **Selector de shell.** Abre una terminal del espacio de trabajo en PowerShell, Símbolo del sistema, Git Bash, una distro de WSL o cualquier shell de `/etc/shells`.
- **Bot de Discord.** Recibe peticiones de Discord con comandos `/noyce` y botones Approve y Deny. Cuando dos equipos comparten el token de un bot, solo uno responde. Mencionar el rol del bot también funciona, y los mensajes que no respondió se registran con el motivo.
- **Valor predeterminado para todos los bots.** Fija un agente, un modelo y un esfuerzo de razonamiento para todos los bots que siguen en Default.
- **Inicios de sesión por entorno.** Este equipo y cada distro de WSL guardan su propio inicio de sesión de Claude (salvo que actives la sincronización de inicios de sesión para esa distro) y su propio token de larga duración. Los bots y las programaciones comprueban que el agente haya iniciado sesión antes de empezar y, si no, dicen cómo arreglarlo.
- **Sincronización de inicios de sesión.** Desactivada hasta que la actives en Settings > Machines. Mantiene iguales los inicios de sesión de Claude Code, Codex y OpenCode que elijas en tus máquinas SSH, tus distros de WSL y los otros equipos con Noyce que apruebes escribiendo su código de 20 dígitos. Entre equipos viajan cifrados de extremo a extremo a través de tu cuenta. Un inicio de sesión de Codex o Claude Code renovado en una máquina SSH o en WSL solo vuelve si es de la misma cuenta; las renovaciones de OpenCode allí nunca se traen de vuelta. Una renovación en este equipo siempre llega allí.
- **Aprobaciones de herramientas MCP para Codex.** En los chats de Codex en modo protocolo, la petición de Codex de ejecutar una herramienta MCP aparece como una tarjeta de aprobación en el escritorio y en el teléfono.
- **Chats sin conexión en el teléfono.** El teléfono guarda una copia cifrada de tus 30 chats más recientes, que puedes leer con el escritorio apagado.
- **Reproductor multimedia.** Mira lo que se está reproduciendo y contrólalo desde la barra de estado. Conecta Spotify para ver su cola, dispositivos y biblioteca.

</details>

## Compatible con

Noyce ejecuta las CLI oficiales que tengas instaladas. Lo que funciona con cada una depende de la versión de la CLI, de tu inicio de sesión y del plan de tu proveedor.

<p align="center"><b>Claude Code</b> &middot; <b>Codex</b> &middot; <b>Antigravity</b> &middot; <b>OpenCode</b> &middot; cualquier agente de línea de comandos en tu PATH</p>

| Agente | Sesiones, uso, límites | Lanzar y reanudar | Aprobaciones remotas | Destino de traspaso |
| :--- | :--- | :--- | :--- | :--- |
| **Claude Code** | Sí | Sí | Sí | Sí |
| **Codex** | Sí | Sí | Modo de protocolo opcional | Sí |
| **Antigravity** | Sí | Sí | Modo de protocolo opcional | Sí |
| **OpenCode** | Adaptador de registros | Lanzador | No cubierto | No cubierto |
| **Cualquier otra CLI** | No | Agente de terminal en su propio worktree | No | No |

Las aprobaciones dependen de lo que exponga el proveedor. Observar un agente no demuestra control alojado, historial completo, cambio de modelo ni cobertura de límites, así que prueba tu propia versión de la CLI.

## Plataformas

| Plataforma | Distribución | Verificado en |
| :--- | :--- | :--- |
| **Windows x64** | `Noyce-Setup.exe`, zip, npm, Scoop | CI, incluidas la instalación, la reinstalación y la desinstalación |
| **Windows arm64** | `Noyce-Setup-arm64.exe`, zip portátil, zip de la CLI, npm, Scoop | CI en un equipo Windows on ARM, incluidas la instalación, la reinstalación y la desinstalación |
| **macOS** (Apple silicon, Intel) | `Noyce-<version>-arm64.dmg`, `Noyce-<version>-x64.dmg`, zip, CLI, npm | Compilación en CI y prueba de humo del paquete |
| **Linux x64** | `noyce-desktop_<version>_amd64.deb`, zip, CLI, npm | Compilación en CI y prueba de humo del paquete |
| **Linux arm64** | CLI, npm | Compilación nativa en CI |
| **Android 8+** | APK | Se empareja con la app de escritorio |

## Privacidad y confianza

- **Solo loopback.** Los servidores locales escuchan en `127.0.0.1` y exigen un token bearer además de comprobar `Host` y `Origin`.
- **Sin telemetría.** Sin analíticas y sin envíos automáticos. `noyce doctor --network` lista cada endpoint saliente: la comprobación de actualizaciones, la renovación opcional de límites del proveedor y el relé cifrado opcional.
- **Historial censurado.** Los resúmenes de actividad se censuran antes de guardarse. La censura reduce la exposición, pero no garantiza confidencialidad. Los registros propios de los agentes son de solo lectura.
- **No eleva permisos por su cuenta.** Noyce solo pasa `--dangerously-skip-permissions` (Claude Code, Antigravity) o `--dangerously-bypass-approvals-and-sandbox` (Codex) en un proyecto que pongas en Skip all permissions, y nunca en reanudaciones automáticas, tareas programadas ni ejecuciones de bots.
- **Cifras honestas.** Cada cifra de tokens, coste y límite se guarda con la forma en que se midió. Las estimaciones lo dicen con palabras claras, y lo que un agente no informa aparece como no informado.
- **Remoto cifrado.** El acceso desde el teléfono y el navegador pasa por un relé cifrado de extremo a extremo. Todavía no ha tenido una revisión de seguridad independiente.

## Comparación con otras herramientas

Una comparación de capacidades con herramientas de código abierto similares. Las capacidades cambian a menudo, así que revisa cada proyecto antes de fiarte de una fila.

| Función | Noyce | ccusage | CodexBar | Happy | Vibe Kanban |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Uso y coste a partir de los registros del agente | Sí | Sí | Sí | No | Parcial |
| Ventanas de límite en vivo | Sí | Parcial | Sí | No | No |
| Lanzar y reanudar agentes | Sí | No | No | Parcial | Sí |
| Traspaso a otro agente cuando se agota un límite | Sí | No | No | No | No |
| Control desde teléfono o navegador, cifrado de extremo a extremo | Sí | No | No | Sí | Parcial |
| Windows y Linux | Sí | Sí | Centrado en macOS | Varía | Sí |

Noyce es más reciente que las herramientas de un solo propósito, y sus rutas de Remote y de traspaso han tenido menos uso real. Más detalle en [docs/comparison.md](../../docs/comparison.md).

## Preguntas frecuentes

<details>
<summary><b>¿Necesito una cuenta?</b></summary>

No. Noyce arranca sin una. Tú mismo debes iniciar sesión en las CLI de los agentes. Solo hace falta una cuenta de Noyce para el Remote desde el teléfono y el navegador.

</details>

<details>
<summary><b>¿Qué agentes funcionan?</b></summary>

Claude Code, Codex y Antigravity tienen soporte completo. OpenCode tiene un adaptador de registros y un lanzador. Cualquier otra CLI en tu PATH se ejecuta como agente de terminal en su propio worktree, sin chat estructurado, uso, límites, reanudación ni traspaso.

</details>

<details>
<summary><b>¿Envía mi código a algún sitio?</b></summary>

Noyce no tiene telemetría y guarda su estado en `~/.noyce`. Tus CLI de agente hablan con sus propios proveedores como siempre. Ejecuta `noyce doctor --network` para ver todas las conexiones que Noyce puede hacer.

</details>

<details>
<summary><b>¿En qué se diferencia de ejecutar agentes en una terminal?</b></summary>

Cada agente tiene su propio worktree, rama y terminal, y obtienes revisión de diffs, pull requests, uso y límites, traspaso y control desde el teléfono en una sola app. Los agentes siguen siendo las CLI oficiales.

</details>

<details>
<summary><b>Windows o macOS me muestra una advertencia al instalar.</b></summary>

Los instaladores de Windows no tienen firma Authenticode y la app de macOS no está notarizada. Cada versión publica sumas SHA-256 para que puedas verificar los archivos.

</details>

<details>
<summary><b>¿Dónde se guardan mis datos?</b></summary>

En `~/.noyce`, o en la carpeta indicada en `NOYCE_HOME`. Los registros de los agentes en `~/.claude`, `~/.codex` y `~/.gemini` solo se leen.

</details>

<details>
<summary><b>¿Cómo informo de un problema?</b></summary>

Usa el botón de bandera de la barra de estado, o abre un [issue](https://github.com/NoyceDev/noyce/issues/new/choose). No pegues registros sin censurar de agentes que contengan prompts privados, código o claves.

</details>

## Comunidad

- Haz una pregunta o comparte una idea en [Discussions](https://github.com/NoyceDev/noyce/discussions).
- Informa de un error o pide una función en [Issues](https://github.com/NoyceDev/noyce/issues/new/choose), o pide un agente nuevo con el formulario de solicitud de adaptador.
- Busca una primera tarea en [good first issues](https://github.com/NoyceDev/noyce/contribute).

## Contribuir

Las contribuciones son bienvenidas. Lee [docs/CONTRIBUTING.md](../CONTRIBUTING.md) (se exige firma DCO), [SECURITY.md](../../SECURITY.md) y [CODE_OF_CONDUCT.md](../../CODE_OF_CONDUCT.md). La lógica de negocio está en Rust dentro de `crates/`, y la app es TypeScript dentro de `web/` y `apps/desktop/`.

<details>
<summary>Comandos de desarrollo</summary>

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
cd web && npm ci && npm test
```

</details>

## Arquitectura

<details>
<summary>Estructura de crates</summary>

Dirección de dependencias: `core` <- `adapters`, `store`, `platform`, `pty` <- `ingest` <- `daemon` <- `cli`.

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

## Licencia

Noyce se distribuye bajo la [Apache License 2.0](../../LICENSE). El nombre y el logotipo se rigen por [TRADEMARKS.md](../../TRADEMARKS.md).
