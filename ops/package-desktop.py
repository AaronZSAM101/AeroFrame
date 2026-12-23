"""Package native desktop builds with their sidecar and corresponding sources."""
import shutil
import argparse
import hashlib
from pathlib import Path
import plistlib
import subprocess
import tempfile
import sys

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
    with tempfile.TemporaryDirectory() as work:
        stage = Path(work) / 'AeroFrame'
        stage.mkdir()
        for name in ('aeroframe-desktop', 'aeroframe-server'):
            shutil.copy2(release / (name + suffix), stage)
        subprocess.run([sys.executable, str(root / 'ops/bundle-sources.py'), str(stage / 'Sources')], check=True)
        archive = Path(shutil.make_archive(str(output / f'AeroFrame-Desktop-{args.label}'),
                                           'zip' if windows else 'gztar', work, stage.name))
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    archive.with_name(archive.name + '.sha256').write_text(f'{digest}  {archive.name}\n')
    print(archive)
    sys.exit(0)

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

subprocess.run([sys.executable, str(root / 'ops/bundle-sources.py'), str(contents / 'Resources/Sources')], check=True)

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
    # A DMG with the app and an Applications shortcut supports drag-to-install.
    (work_dir / 'Applications').symlink_to('/Applications')
    subprocess.run(
        [
            'hdiutil', 'create',
            '-volname', 'AeroFrame Desktop',
            '-srcfolder', str(work_dir),
            '-ov',
            '-format', 'UDZO',
            '-fs', 'HFS+',
            '-imagekey', 'zlib-level=9',
            str(dmg),
        ],
        check=True,
    )
checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
archive.with_suffix('.sha256').write_text(f'{checksum}  {archive.name}\n', encoding='utf-8')
checksum = hashlib.sha256(dmg.read_bytes()).hexdigest()
dmg.with_name(f'{dmg.name}.sha256').write_text(f'{checksum}  {dmg.name}\n', encoding='utf-8')
print(archive)
print(dmg)
