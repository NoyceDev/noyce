#!/usr/bin/env python3
"""Package built release artifacts and notices; never relabel an old binary."""
import argparse
import gzip
import hashlib
import os
import shutil
import subprocess
import tarfile
import re
import zipfile
import plistlib
import tempfile
import time
from pathlib import Path

root = Path(__file__).resolve().parent.parent
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--windows-exe', type=Path)
parser.add_argument('--windows-setup', type=Path)
parser.add_argument('--windows-arm64-cli', type=Path)
parser.add_argument('--linux-x86-64', type=Path)
parser.add_argument('--linux-aarch64', type=Path)
parser.add_argument('--linux-x86-64-musl', type=Path)
parser.add_argument('--darwin-x86-64', type=Path)
parser.add_argument('--darwin-aarch64', type=Path)
args = parser.parse_args()
version = re.search(r'\[workspace\.package\][\s\S]*?\nversion\s*=\s*"([^"]+)"', (root / 'Cargo.toml').read_text()).group(1)
out = root / 'web/public/downloads'
notices = out / 'THIRD_PARTY_NOTICES.html'
if not notices.is_file() or notices.stat().st_size < 1000:
    raise SystemExit('Generate complete third-party notices before packaging')
shutil.copyfile(root / 'LICENSE', out / 'LICENSE')
# Archives carry the release commit's time, fixed owners and a fixed order, so a rebuild is byte-identical.
try:
    epoch = int(os.environ.get('SOURCE_DATE_EPOCH') or subprocess.run(['git', '-C', str(root), 'log', '-1', '--format=%ct'], capture_output=True, text=True, check=True).stdout)
except (subprocess.CalledProcessError, OSError, ValueError):
    epoch = 315532800  # 1980-01-01, the earliest time a zip can hold
epoch = max(epoch, 315532800)


def write_zip(archive, files):
    with zipfile.ZipFile(archive, 'w', zipfile.ZIP_DEFLATED) as bundle:
        for source, name in sorted(files, key=lambda item: item[1].lower()):
            info = zipfile.ZipInfo(name, date_time=time.gmtime(epoch)[:6])
            info.compress_type = zipfile.ZIP_DEFLATED
            bundle.writestr(info, Path(source).read_bytes())


assets = []
if bool(args.windows_exe) != bool(args.windows_setup):
    raise SystemExit('Supply both the Windows binary and matching compiled installer')
if args.windows_exe:
    for path in (args.windows_exe, args.windows_setup):
        if path.read_bytes()[:2] != b'MZ':
            raise SystemExit(f'Not a Windows executable: {path}')
    for source, name in [(args.windows_exe, 'noyce.exe'), (args.windows_setup, 'Noyce-Setup.exe')]:
        if source.resolve() != (out / name).resolve():
            shutil.copyfile(source, out / name)
        assets.append(out / name)
    archive = out / f'Noyce-v{version}-windows-x64.zip'
    write_zip(archive, [(out / name, name) for name in ('noyce.exe', 'Noyce-Setup.exe', 'LICENSE', 'THIRD_PARTY_NOTICES.html')]
              + [(root / 'scripts' / name, name) for name in ('noyce.ico', 'noyce-tray.ico', 'tray.ps1', 'run-tray.vbs', 'open-console.vbs', 'open-dashboard.vbs', 'open-folder.ps1')])
    assets.append(archive)
if args.windows_arm64_cli:
    # The Windows on ARM command-line zip: the binary and its notices, no setup.
    if args.windows_arm64_cli.read_bytes()[:2] != b'MZ':
        raise SystemExit(f'Not a Windows executable: {args.windows_arm64_cli}')
    archive = out / f'Noyce-v{version}-windows-arm64-cli.zip'
    write_zip(archive, [(args.windows_arm64_cli, 'noyce.exe'), (root / 'LICENSE', 'LICENSE'), (notices, 'THIRD_PARTY_NOTICES.html')])
    assets.append(archive)
for os_name, arch, source in [
    ('linux', 'x86_64', args.linux_x86_64), ('linux', 'aarch64', args.linux_aarch64), ('linux', 'x86_64-musl', args.linux_x86_64_musl),
    ('darwin', 'x86_64', args.darwin_x86_64), ('darwin', 'aarch64', args.darwin_aarch64),
]:
    if source is None:
        continue
    header = source.read_bytes()[:20]
    if os_name == 'linux':
        valid = header[:4] == b'\x7fELF' and int.from_bytes(header[18:20], 'little') == (183 if arch == 'aarch64' else 62)
    else:
        valid = header[:4] == b'\xcf\xfa\xed\xfe' and int.from_bytes(header[4:8], 'little') == (0x1000007 if arch == 'x86_64' else 0x100000c)
    if not valid:
        raise SystemExit(f'Not a matching {os_name} {arch} executable: {source}')
    archive = out / f'noyce-v{version}-{os_name}-{arch}.tar.gz'
    with tempfile.TemporaryDirectory(prefix='noyce-package-') as temp:
        stage = Path(temp)
        shutil.copyfile(source, stage / 'noyce')
        (stage / 'noyce').chmod(0o755)
        shutil.copyfile(root / 'LICENSE', stage / 'LICENSE')
        shutil.copyfile(notices, stage / 'THIRD_PARTY_NOTICES.html')
        shutil.copytree(root / 'web/public/fonts', stage / 'fonts')
        shutil.copyfile(root / 'web/public/icons/noyce-256.png', stage / 'noyce.png')
        launcher = stage / 'Open noyce.command'
        launcher.write_text('#!/bin/sh\ncd "$(dirname "$0")" || exit 1\nexec ./noyce console\n')
        launcher.chmod(0o755)
        if os_name == 'darwin':
            contents = stage / 'noyce.app/Contents'
            (contents / 'MacOS').mkdir(parents=True)
            (contents / 'Resources').mkdir()
            shutil.copyfile(stage / 'noyce', contents / 'MacOS/noyce')
            (contents / 'MacOS/noyce').chmod(0o755)
            entry = contents / 'MacOS/noyce'
            entry.write_text('#!/bin/sh\nexec "$(dirname "$0")/noyce" console\n')
            entry.chmod(0o755)
            shutil.copyfile(root / 'web/public/icons/noyce.icns', contents / 'Resources/noyce.icns')
            (contents / 'Info.plist').write_bytes(plistlib.dumps({
                'CFBundleName':'noyce', 'CFBundleDisplayName':'noyce', 'CFBundleIdentifier':'app.gnomcode.console',
                'CFBundleExecutable':'noyce', 'CFBundlePackageType':'APPL', 'CFBundleIconFile':'noyce.icns',
                'CFBundleShortVersionString':version, 'CFBundleVersion':version, 'LSMinimumSystemVersion':'12.0',
            }))
        def archive_mode(info):
            if info.isfile():
                info.mode = 0o755 if info.name.endswith(('/MacOS/noyce', '/noyce', '.command')) or info.name == 'noyce' else 0o644
            elif info.isdir():
                info.mode = 0o755
            info.mtime, info.uid, info.gid, info.uname, info.gname = epoch, 0, 0, '', ''
            return info
        with open(archive, 'wb') as raw, gzip.GzipFile(fileobj=raw, mode='wb', filename='', mtime=epoch) as compressed, tarfile.open(fileobj=compressed, mode='w', format=tarfile.GNU_FORMAT) as bundle:
            for entry in sorted(stage.iterdir()):
                bundle.add(entry, arcname=entry.name, filter=archive_mode)
    assets.append(archive)
if not assets:
    raise SystemExit('No built binaries supplied')
# Preserve checksums from other targets built in the same release.
assets = list({path.name: path for path in [*assets, *out.glob(f'noyce-v{version}-*.tar.gz'), *out.glob(f'Noyce-v{version}-*.zip')]}.values())
manifest = ''.join(f'{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n' for path in sorted(assets))
(out / f'SHA256SUMS-v{version}.txt').write_bytes(manifest.encode('utf-8'))
(out / 'SHA256SUMS').write_bytes(manifest.encode('utf-8'))
for path in assets:
    print(f'{path.name}: {path.stat().st_size} bytes')
