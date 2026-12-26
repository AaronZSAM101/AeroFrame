"""Package native desktop builds for distribution."""
import tarfile
import zipfile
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

if 'apple-darwin' not in args.target:
    release = root / 'desktop/src-tauri/target' / args.target / 'release'
    output = root / 'dist'
    output.mkdir(exist_ok=True)
    windows = 'windows' in args.target
    suffix = '.exe' if windows else ''
    binary = release / ('aeroframe-desktop' + suffix)
    archive = output / (f'AeroFrame-Portable-{args.label}' + ('.zip' if windows else '.tar.gz'))
    if windows:
        with zipfile.ZipFile(archive, 'w', zipfile.ZIP_DEFLATED) as bundle:
            bundle.write(binary, 'AeroFrame.exe')
    else:
        with tarfile.open(archive, 'w:gz') as bundle:
            bundle.add(binary, arcname='AeroFrame')
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    archive.with_name(archive.name + '.sha256').write_text(f'{digest}  {archive.name}\n')
    print(archive)
    raise SystemExit(0)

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

import dmgbuild  # macOS build dependency, see ops/requirements-dmg.txt

# Ad-hoc signing lets macOS validate the bundle after a download without
# requiring an Apple Developer certificate or notarization.
subprocess.run(['codesign', '--force', '--deep', '--sign', '-', str(app)], check=True)
subprocess.run(['codesign', '--verify', '--deep', '--strict', '--verbose=2', str(app)], check=True)

output = root / 'dist'
output.mkdir(exist_ok=True)
archive = output / f'AeroFrame-Desktop-{args.label}.zip'
dmg = output / f'AeroFrame-Desktop-{args.label}.dmg'
with tempfile.TemporaryDirectory(prefix='aeroframe-desktop-package-') as work:
    work_dir = Path(work)
    staged = work_dir / app.name
    subprocess.run(['ditto', str(app), str(staged)], check=True)
    subprocess.run(
        ['ditto', '-c', '-k', '--sequesterRsrc', '--keepParent', str(staged), str(archive)],
        check=True,
    )
    dmgbuild.build_dmg(str(dmg), 'AeroFrame Desktop', settings={
        'format': 'UDZO',
        'files': [str(staged)],
        'symlinks': {'Applications': '/Applications'},
        'background': str(root / 'ops/installer.tiff'),
        'window_rect': ((160, 140), (660, 392)),
        'icon_locations': {app.name: (166, 205), 'Applications': (494, 205)},
        'icon_size': 96,
        'text_size': 13,
    })
checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
archive.with_suffix('.sha256').write_text(f'{checksum}  {archive.name}\n', encoding='utf-8')
checksum = hashlib.sha256(dmg.read_bytes()).hexdigest()
dmg.with_name(f'{dmg.name}.sha256').write_text(f'{checksum}  {dmg.name}\n', encoding='utf-8')
print(archive)
print(dmg)
