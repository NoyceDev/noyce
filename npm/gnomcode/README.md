# gnomcode

The command-line app for [Gnomcode ADE](https://gnomcode.vercel.app), the open-source Agentic Development Environment for Claude Code, Codex and Antigravity.

## Install

```sh
npm install -g gnomcode
```

npm installs the build for your system from one of seven platform packages: Windows x64 and arm64, macOS x64 and arm64, Linux x64, arm64 and x64 musl. Node.js 18 or later is required.

## Use

1. Install and sign in to at least one official agent CLI (`claude`, `codex` or `agy`).
2. Run `gnomcode console`. It starts the local daemon on `127.0.0.1` and opens the app in your browser.
3. Run `gnomcode doctor` if an agent does not appear.

Gnomcode needs no account to start and has no telemetry. It is licensed under the Apache License 2.0.

- Website and downloads: https://gnomcode.vercel.app
- Documentation: https://gnomcode.vercel.app/docs
- Source: https://github.com/mwahaj36/gnomcode
