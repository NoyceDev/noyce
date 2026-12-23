#!/usr/bin/env python3
"""Exercise the real Unix updater against local release assets and a corrupt manifest."""
import hashlib
import http.server
import json
import os
import platform
import subprocess
import tempfile
import threading
import re
from pathlib import Path

root = Path(__file__).resolve().parent.parent
assets = root / 'web/public/downloads'
os_name = 'darwin' if platform.system() == 'Darwin' else 'linux'
arch = 'aarch64' if platform.machine().lower() in ('arm64', 'aarch64') else 'x86_64'
version = re.search(r'\[workspace\.package\][\s\S]*?\nversion\s*=\s*"([^"]+)"', (root / 'Cargo.toml').read_text()).group(1)

# During a pre-release install.sh keeps serving the last stable release (web/platform-versions.json).
served = json.loads((root / 'web/platform-versions.json').read_text())['unix']
installer = (root / 'scripts/install.sh').read_text()
assert f'\nVERSION="{served}"\n' in installer, 'install.sh and web/platform-versions.json name different versions'
installer = installer.replace(f'\nVERSION="{served}"\n', f'\nVERSION="{version}"\n')

class Handler(http.server.SimpleHTTPRequestHandler):
    corrupt = False
    def __init__(self, *args, **kwargs):
        super().__init__(*args, directory=str(assets), **kwargs)
    def log_message(self, *args):
        pass
    def do_GET(self):
        if self.corrupt and self.path.startswith('/SHA256SUMS-'):
            payload = b'0' * 64 + f'  noyce-v{version}-{os_name}-{arch}.tar.gz\n'.encode()
            self.send_response(200)
            self.send_header('Content-Length', str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)
        else:
            super().do_GET()

server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
try:
    with tempfile.TemporaryDirectory(prefix='noyce-updater-check-') as temp:
        stage = Path(temp)
        install_dir = stage / 'bin'
        install_dir.mkdir()
        script = stage / 'install.sh'
        script.write_text(installer.replace(
            'https://noyce.dev/downloads', f'http://127.0.0.1:{server.server_port}'))
        env = dict(os.environ, NOYCE_INSTALL_DIR=str(install_dir), HOME=str(stage))
        (stage / '.noyce').mkdir()
        sentinel = stage / '.noyce/preserved-test'
        sentinel.write_text('existing-user-data')
        subprocess.run(['bash', str(script)], env=env, check=True, capture_output=True, timeout=30)
        binary = install_dir / 'noyce'
        assert subprocess.check_output([str(binary), '--version'], text=True).strip() == f'noyce {version}'
        assert (install_dir / 'noyce-licenses/THIRD_PARTY_NOTICES.html').is_file()
        before = hashlib.sha256(binary.read_bytes()).digest()
        Handler.corrupt = True
        rejected = subprocess.run(['bash', str(script)], env=env, capture_output=True, timeout=30)
        assert rejected.returncode != 0
        assert b'checksum verification failed' in rejected.stderr
        assert hashlib.sha256(binary.read_bytes()).digest() == before
        assert not list(install_dir.glob('.noyce-update.*'))
        assert sentinel.read_text() == 'existing-user-data'
        print('PASS: verified Unix installation; corrupt manifest rejected; existing install preserved')
finally:
    server.shutdown()
    server.server_close()
