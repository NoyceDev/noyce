<!-- Traducido de README.md el 2027-01-01 (v2.7.0). La fuente de referencia es el README en inglés. -->

<h1 align="center"><img src="media/logo.svg" alt="Noyce logo" width="56" align="absmiddle"> Noyce</h1>

<p align="center"><a href="https://noyce.dev"><picture><source srcset="media/hero.webp" type="image/webp"><img src="media/hero.poster.jpg" alt="Un agente llega a su límite. El siguiente continúa. En Noyce, un aviso dice que a Claude Code le queda poco y ofrece Switch to Codex; con una pulsación, el mismo chat sigue con Codex" width="960"></picture></a></p>

<p align="center"><b><a href="https://github.com/NoyceDev/noyce/releases/latest">Descargar</a></b> &middot; <b><a href="https://noyce.dev/demo">Prueba la demo</a></b> &middot; <a href="https://noyce.dev">Sitio web</a> &middot; <a href="https://noyce.dev/docs">Documentación</a> &middot; <a href="https://noyce.dev/changelog">Registro de cambios</a> &middot; <a href="https://discord.gg/PbGx9hz766">Discord</a></p>

<p align="center">
  <a href="https://github.com/NoyceDev/noyce/releases/latest"><img src="https://img.shields.io/github/v/release/NoyceDev/noyce?color=8CB518" alt="Latest release"></a>
  <a href="https://github.com/NoyceDev/noyce/releases"><img src="https://img.shields.io/github/downloads/NoyceDev/noyce/total?color=8CB518" alt="Downloads"></a>
  <a href="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml"><img src="https://github.com/NoyceDev/noyce/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../../LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
  <a href="https://discord.gg/PbGx9hz766"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Join the Noyce Discord"></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-444" alt="Platforms: Windows, macOS, Linux, Android">
</p>

<p align="center"><sub><a href="https://github.com/NoyceDev/noyce/blob/main/README.md">English</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.zh-CN.md">简体中文</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ja.md">日本語</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.es.md">Español</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.pt-BR.md">Português (Brasil)</a> | <a href="https://github.com/NoyceDev/noyce/blob/main/docs/readme/README.ko.md">한국어</a></sub></p>

Noyce, the open-source Agentic Development Environment (entorno de desarrollo con agentes de código abierto), es una app de escritorio gratuita que ejecuta los agentes de programación que ya usas: Claude Code, Codex, Antigravity, OpenCode y cualquier otro agente de línea de comandos.

## Cuando un agente se queda sin cuota, otro sigue

Noyce vigila los límites de tus agentes. Cuando a Claude Code le queda poco, una pulsación pasa el chat a Codex, con lo que sigue pendiente, lo que se decidió y los archivos que cambiaron. Sin copiar nada y sin volver a explicarlo.

<p align="center"><img src="media/handoff.png" alt="El mismo chat, ahora con Codex: ha recibido la tarea, los dos archivos cambiados y lo que falta, y está escribiendo la prueba pendiente" width="960"></p>

## Tus agentes, uno al lado del otro

Dale a cada agente su propio worktree de Git, una copia del código en su propia rama, para que no editen los mismos archivos.

<p align="center"><img src="media/side-by-side.png" alt="Tres chats uno al lado del otro en Noyce: Claude Code con el flujo de pago, Codex con una prueba inestable y Antigravity con el pipeline de despliegue" width="960"></p>

## Revisa el diff junto al chat

Los diffs con comentarios, Git y las pull requests están junto al chat. Comenta una línea y envíasela al agente.

<p align="center"><picture><source srcset="media/diff.webp" type="image/webp"><img src="media/diff.poster.jpg" alt="Un archivo cambiado en Noyce: se añade un comentario a la línea 16 y se envía al agente" width="960"></picture></p>

## Te presentamos a Jake

Escríbele a Jake como le escribirías a un amigo, desde el ordenador o el teléfono. Él se queda con el trabajo, pone a tus agentes con ello y te avisa cuando está listo.

> Que Codex revise el plan y que luego Antigravity lo haga en el Mac mini.

- **Se queda con el ticket.** De Linear, GitHub, GitLab o Jira, o solo con tus palabras. Di qué agente, qué modelo y qué ordenador, o déjaselo a él.
- **Trabaja mientras no estás.** Pon una regla una vez y empezará por sí mismo los tickets que encajen. Cuando se atasca, para y te dice por qué.
- **Se ocupa de lo pequeño.** Recordatorios, temporizadores y listas, y tu calendario y tu correo cuando los conectas.
- **No cuesta nada más.** Piensa con un agente que ya tienes, y su trabajo cuenta para los límites de ese agente. Uno de tus ordenadores tiene que estar encendido.

[Más sobre Jake](https://noyce.dev/jake)

## Nada sale sin tu sí

Jake pregunta antes de hacer push, fusionar, borrar, comentar o enviar, y tú lees exactamente lo que va a salir. Puedes confiarle tipos de acción concretos, uno a uno. El correo siempre pregunta.

## Todos tus agentes, todos tus ordenadores

- **Donde tengas un ordenador.** Este, WSL o cualquier máquina a la que llegues por SSH.
- **Desde el teléfono.** Sigue el trabajo, responde y aprueba con una conexión cifrada de extremo a extremo.

[Todo lo que hace Noyce](../FEATURES.md) (en inglés), con un clip de cada parte.

## Descarga

Última verificación: 2026-12-31 (v2.7.0)

| Plataforma | Obtener Noyce |
| :--- | :--- |
| **macOS, Linux** (sin avisos) | `curl -fsSL https://noyce.dev/downloads/install.sh \| bash`, luego `noyce console` abre Noyce en tu navegador |
| **Cualquier plataforma** (sin avisos) | `npm install -g @noycedev/cli`, luego `noyce console` |
| **Homebrew** (macOS, Linux) | `brew install noycedev/noyce/noyce`, luego `noyce console` |
| **Scoop** (app de escritorio de Windows) | `scoop bucket add noyce https://github.com/NoyceDev/scoop-noyce`, luego `scoop install noyce` |
| **Windows** | [Noyce-Setup.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup.exe) (x64), [Noyce-Setup-arm64.exe](https://github.com/NoyceDev/noyce/releases/latest/download/Noyce-Setup-arm64.exe) (Windows on ARM, compilado de forma nativa para ARM64); instalación por usuario, sin pedir permisos de administrador, se actualiza sola |
| **App de escritorio para macOS** | `Noyce-<version>-arm64.dmg` (Apple silicon), `Noyce-<version>-x64.dmg` (Intel), desde la [página de descargas](https://noyce.dev/downloads) |
| **App de escritorio para Linux** | `noyce-desktop_<version>_amd64.deb`, `Noyce-linux-x64-<version>.zip`, desde la [página de descargas](https://noyce.dev/downloads) |
| **Android** | `noyce-android-<version>.apk` (Android 8 o posterior; permite las instalaciones desde tu navegador cuando te lo pida) |
| **Archivos de la CLI** | Los archivos de la CLI y `SHA256SUMS` en la página de versiones |

Cada archivo aparece con su suma SHA-256 en [noyce.dev/downloads](https://noyce.dev/downloads).

Los instaladores de escritorio no están firmados con certificados de Apple ni de Microsoft. Cada versión se compila en una CI pública a partir de código etiquetado y con sumas publicadas, y el script de instalación y npm nunca muestran un aviso. La primera vez que abres un instalador descargado, macOS o Windows te pide que confirmes una vez; [Abrir Noyce la primera vez](https://noyce.dev/docs/install-unsigned) explica cómo hacerlo y cómo comprobar antes el archivo.

<details>
<summary>Instalación silenciosa, sumas de comprobación y WSL</summary>

```powershell
# Windows (PowerShell)
irm https://noyce.dev/downloads/install.ps1 | iex

# Instalación silenciosa (Noyce-Setup-arm64.exe en Windows on ARM admite las mismas opciones)
Noyce-Setup.exe /VERYSILENT /TASKS="desktopicon,addtopath"
```

Los instaladores de Windows no tienen firma Authenticode, así que SmartScreen puede mostrar un aviso. Si aparece, elige More info y luego Run anyway. Las apps de macOS no están notarizadas, así que macOS puede decir que Noyce está dañado o que no se puede verificar: permítelo en Ajustes del Sistema > Privacidad y seguridad, o ejecuta `xattr -dr com.apple.quarantine /Applications/Noyce.app`. [Abrir Noyce la primera vez](https://noyce.dev/docs/install-unsigned) tiene todos los pasos. La app de escritorio se actualiza sola en Windows (x64 y ARM64), macOS y Linux. La app de escritorio para Windows on ARM (Noyce-Setup-arm64.exe) está compilada de forma nativa para ARM64, así que funciona sin emulación x64. En Windows, Noyce lee las distribuciones WSL en ejecución y lanza los agentes dentro de ellas. Tus datos permanecen en `~/.noyce` al actualizar o reinstalar.

</details>

## Inicio rápido

1. Instala e inicia sesión tú mismo en al menos una CLI de agente, por ejemplo `claude`, `codex`, `agy` o `opencode`.
2. Abre Noyce desde la app de escritorio, o ejecuta `noyce console` para abrirlo en el navegador. El daemon local solo escucha en `127.0.0.1`.
3. Elige una carpeta de proyecto o un repositorio y un agente, termina cualquier aviso de primer uso en la terminal del espacio de trabajo y empieza a chatear.
4. Ejecuta `noyce doctor` para revisar las CLI detectadas, las carpetas de registros y todas las conexiones salientes.

Noyce es nuevo y cambia rápido. Si algo falla, [abre un issue](https://github.com/NoyceDev/noyce/issues/new/choose) o cuéntanoslo en [Discord](https://discord.gg/PbGx9hz766).

## Compatible con

Noyce ejecuta las CLI oficiales que tengas instaladas. Lo que funciona con cada una depende de la versión de la CLI, de tu inicio de sesión y del plan de tu proveedor.

<p align="center"><b>Claude Code</b> &middot; <b>Codex</b> &middot; <b>Antigravity</b> &middot; <b>OpenCode</b> &middot; cualquier agente de línea de comandos en tu PATH</p>

| Agente | Sesiones, uso, límites | Lanzar y reanudar | Aprobaciones remotas | Destino de traspaso | Sugiere tu próximo mensaje |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Claude Code** | Sí | Sí | Sí | Sí | Sí, en el cuadro de mensaje |
| **Codex** | Sí | Sí | Modo de protocolo opcional | Sí | El agente no lo hace |
| **Antigravity** | Sí | Sí | Modo de protocolo opcional | Sí | El agente no lo hace |
| **OpenCode** | Adaptador de registros | Lanzador | No cubierto | No cubierto | No cubierto |
| **Cualquier otra CLI** | No | Agente de terminal en su propio worktree | No | No | No |

Las aprobaciones dependen de lo que exponga el proveedor. Observar un agente no demuestra control alojado, historial completo, cambio de modelo ni cobertura de límites, así que prueba tu propia versión de la CLI.

## Privado por diseño

- **Funciona en tu ordenador.** Sin cuenta para empezar. Los servidores locales solo escuchan en `127.0.0.1`, y tus datos se quedan en `~/.noyce`.
- **Sin telemetría.** Sin analíticas y sin envíos automáticos. `noyce doctor --network` lista todas las conexiones que Noyce puede hacer.
- **Tus inicios de sesión siguen siendo tuyos.** Los agentes son las CLI oficiales, con la sesión que iniciaste tú. Noyce solo guarda un inicio de sesión si guardas un token de Claude de larga duración o activas la sincronización de inicios de sesión.
- **Nunca eleva permisos por su cuenta.** Saltarse las preguntas de permiso de un agente es una decisión tuya para cada proyecto, nunca algo que active una tarea programada, un bot o Jake.
- **El acceso remoto está cifrado de extremo a extremo.** El relé no puede leerlo. No ha tenido una revisión de seguridad independiente.

Más en [compatibilidad por plataforma](../PLATFORMS.md) y [el modelo de amenazas de Remote](../remote-threat-model.md) (en inglés).

## Contribuir

Las preguntas y las ideas van a [Discussions](https://github.com/NoyceDev/noyce/discussions), los errores y las peticiones a [Issues](https://github.com/NoyceDev/noyce/issues/new/choose), y hay [primeras tareas](https://github.com/NoyceDev/noyce/contribute) para empezar. Lee [docs/CONTRIBUTING.md](../CONTRIBUTING.md) antes de abrir una pull request (se exige firma DCO), además de [SECURITY.md](../../SECURITY.md) y [CODE_OF_CONDUCT.md](../../CODE_OF_CONDUCT.md). El núcleo está en Rust dentro de `crates/`; la app es TypeScript dentro de `web/` y `apps/desktop/`. [AGENTS.md](../../AGENTS.md) tiene el mapa.

## Licencia

Noyce se distribuye bajo la [Apache License 2.0](../../LICENSE). El nombre y el logotipo se rigen por [TRADEMARKS.md](../../TRADEMARKS.md).
