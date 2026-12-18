# Headless Linux & BYOVM Deployment

Noyce runs on Linux x86_64 and ARM64 servers (for example Oracle Always Free Ampere or AWS Graviton) with no inbound open ports, binding strictly to `127.0.0.1` and reaching paired phones or browsers over outbound end-to-end encrypted Remote WebSockets (`wss://relay.noyce.dev`).

## Quick start (systemd user service)

1. Install the `noyce` binary to `/usr/local/bin/noyce` (`chmod 0755`).
2. Run diagnostics to check `git`, `ssh`, free disk (`>= 2 GiB`), RAM, and headless secret storage (`0600` under `$NOYCE_HOME/secrets` when D-Bus Secret Service is absent):
   ```sh
   noyce doctor --headless
   ```
3. Optional: import an encrypted profile bundle exported from your laptop:
   ```sh
   # On laptop:
   noyce profile export --id work --out work.noyce-profile --passphrase-env NOYCE_PROFILE_PASSPHRASE
   # On VM:
   noyce profile import --file work.noyce-profile --passphrase-env NOYCE_PROFILE_PASSPHRASE
   ```
4. Sign in your agent CLIs (`claude auth login`, `codex`, `agy`) under the VM account (or profile-isolated home under `$NOYCE_HOME/profiles/<id>/agents/<agent>`).
5. Install the unit and enable outbound Remote:
   ```sh
   mkdir -p ~/.config/systemd/user
   cp deploy/noyce.service ~/.config/systemd/user/noyce.service
   systemctl --user daemon-reload
   systemctl --user enable --now noyce
   noyce account login
   noyce remote pair --confirm
   ```

## Headless Docker container

Build with the matching native binary alongside your build context (`linux/amd64` or `linux/arm64`):

```sh
docker build -f deploy/Dockerfile.headless --build-arg NOYCE_BIN=./noyce -t noyce-headless .
docker run -d --name noyce --restart unless-stopped \
  -v noyce-home:/home/noyce/.noyce \
  noyce-headless
```

No ports are exposed: Remote connects outbound over TLS, and local administration works via `docker exec -it noyce noyce doctor --headless`, `noyce account login` or `noyce remote pair`.
