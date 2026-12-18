"""Check packaging with synthetic executable headers in an isolated tree."""
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from pathlib import Path
root=Path(__file__).resolve().parent.parent
with tempfile.TemporaryDirectory(prefix='noyce-package-check-') as tmp:
    tree=Path(tmp)
    for name in ['scripts/package-artifacts.py','Cargo.toml','LICENSE','LICENSE','web/public/icons/noyce.icns','web/public/icons/noyce-256.png','web/public/fonts/Inter-LICENSE.txt']:
        target=tree/name; target.parent.mkdir(parents=True,exist_ok=True); target.write_bytes((root/name).read_bytes())
    out=tree/'web/public/downloads'; out.mkdir(parents=True)
    (out/'THIRD_PARTY_NOTICES.html').write_text('test notice '*150)
    binary=tree/'engine'; header=bytearray(64); header[:4]=b'\xcf\xfa\xed\xfe'; header[4:8]=(0x100000c).to_bytes(4,'little'); binary.write_bytes(header)
    def run(argument): return subprocess.run([sys.executable,str(tree/'scripts/package-artifacts.py'),argument,str(binary)],capture_output=True,text=True)
    assert run('--linux-x86-64').returncode != 0
    result=run('--darwin-aarch64'); assert result.returncode==0,result.stderr
    archive=next(out.glob('*darwin-aarch64.tar.gz'))
    with tarfile.open(archive) as bundle:
        names=bundle.getnames()
        assert 'noyce.app/Contents/Info.plist' in names
        assert 'noyce.app/Contents/Resources/noyce.icns' in names
        assert bundle.getmember('noyce.app/Contents/MacOS/noyce').mode & 0o111
        assert 'fonts/Inter-LICENSE.txt' in names
        assert bundle.extractfile('LICENSE').read() == (root/'LICENSE').read_bytes()
    header[:4]=b'\x7fELF'; header[18:20]=(62).to_bytes(2,'little'); binary.write_bytes(header)
    assert run('--linux-x86-64').returncode==0
    manifest=(out/'SHA256SUMS').read_text()
    assert 'darwin-aarch64.tar.gz' in manifest and 'linux-x86_64.tar.gz' in manifest
    # The two command-line archives npm-release-build.yml makes: they open, have the shipped shape and rebuild byte-identical.
    built=[]
    for attempt in range(2):
        binary.write_bytes(header); assert run('--linux-x86-64-musl').returncode==0
        windows=tree/'noyce-arm64.exe'; windows.write_bytes(b'MZ synthetic arm64 binary')
        result=subprocess.run([sys.executable,str(tree/'scripts/package-artifacts.py'),'--windows-arm64-cli',str(windows)],capture_output=True,text=True); assert result.returncode==0,result.stderr
        built.append([(path.name,path.read_bytes()) for path in sorted([*out.glob('*-linux-x86_64-musl.tar.gz'),*out.glob('*-windows-arm64-cli.zip')])])
    assert built[0]==built[1] and len(built[0])==2
    with tarfile.open(next(out.glob('*-linux-x86_64-musl.tar.gz'))) as bundle:
        assert {'noyce','Open noyce.command','fonts','LICENSE','THIRD_PARTY_NOTICES.html','noyce.png','fonts/Inter-LICENSE.txt'}==set(bundle.getnames())
        assert bundle.getmember('noyce').mode==0o755 and bundle.getmember('LICENSE').mode==0o644
    with zipfile.ZipFile(next(out.glob('*-windows-arm64-cli.zip'))) as bundle:
        assert bundle.testzip() is None and bundle.namelist()==['LICENSE','noyce.exe','THIRD_PARTY_NOTICES.html']
print('PASS: architecture validation, executable launcher modes, canonical icons, font notices, multi-target checksums and reproducible command-line archives')
