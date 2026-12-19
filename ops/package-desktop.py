"""Package a macOS Tauri application bundle and its checksum."""
import argparse
import hashlib
from pathlib import Path
import plistlib
import subprocess
import tempfile

root = Path(__file__).resolve().parent.parent
parser = argparse.ArgumentParser()
parser.add_argument('--target', required=True)
parser.add_argument('--label', required=True)
args = parser.parse_args()

app = root / 'desktop' / 'src-tauri' / 'target' / args.target / 'release' / 'bundle' / 'macos' / 'AeroFrame Desktop.app'
contents = app / 'Contents'
if not app.is_dir():
    raise SystemExit(f'missing app bundle: {app}')
info = plistlib.loads((contents / 'Info.plist').read_bytes())
executable = contents / 'MacOS' / info['CFBundleExecutable']
sidecar = contents / 'MacOS' / 'aeroframe-server'
if not executable.is_file() or not sidecar.is_file():
    raise SystemExit('app bundle is missing its main executable or aeroframe-server sidecar')

arch = 'arm64' if args.target.startswith('aarch64') else 'x86_64'
for binary in (executable, sidecar):
    architectures = subprocess.check_output(['lipo', '-archs', str(binary)], text=True).split()
    if architectures != [arch]:
        raise SystemExit(f'{binary.name}: expected {arch}, got {architectures}')

# Ad-hoc signing lets macOS validate the bundle after a download without
# requiring an Apple Developer certificate or notarization.
subprocess.run(['codesign', '--force', '--deep', '--sign', '-', str(app)], check=True)
subprocess.run(['codesign', '--verify', '--deep', '--strict', '--verbose=2', str(app)], check=True)

output = root / 'dist'
output.mkdir(exist_ok=True)
archive = output / f'AeroFrame-Desktop-{args.label}.zip'
with tempfile.TemporaryDirectory(prefix='aeroframe-desktop-package-') as work:
    staged = Path(work) / app.name
    subprocess.run(['ditto', str(app), str(staged)], check=True)
    subprocess.run(
        ['ditto', '-c', '-k', '--sequesterRsrc', '--keepParent', str(staged), str(archive)],
        check=True,
    )
checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
archive.with_suffix('.sha256').write_text(f'{checksum}  {archive.name}\n', encoding='utf-8')
print(archive)
