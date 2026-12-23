"""Package a macOS application bundle or native executable and its checksum."""
import argparse
import hashlib
from pathlib import Path
import plistlib
import shutil
import subprocess
import tempfile
import sys
import zipfile

parser = argparse.ArgumentParser()
parser.add_argument('--target', required=True)
parser.add_argument('--label', required=True)
args = parser.parse_args()
windows = 'windows' in args.target
macos = 'apple-darwin' in args.target
source = Path('backend/target') / args.target / 'release' / ('photo-viewer.exe' if windows else 'photo-viewer')
output = Path('dist')
output.mkdir(exist_ok=True)
archive = output / f'AeroFrame-{args.label}.zip'
with tempfile.TemporaryDirectory(prefix='aeroframe-package-') as work:
    root = Path(work)
    if macos:
        app = root / 'AeroFrame.app'
        contents = app / 'Contents'
        resources = contents / 'Resources'
        binaries = contents / 'MacOS'
        resources.mkdir(parents=True)
        binaries.mkdir()
        shutil.copy2(source, resources / 'aeroframe-server')
        shutil.copy2('ops/icons/AeroFrame.icns', resources / 'AeroFrame.icns')
        arch = 'arm64' if args.target.startswith('aarch64') else 'x86_64'
        subprocess.run(['lipo', str(source), '-verify_arch', arch], check=True)
        subprocess.run(['xcrun', 'swiftc', '-O', '-target', f'{arch}-apple-macos11.0',
                        'ops/macos-launcher.swift', '-o', str(binaries / 'AeroFrame')], check=True)
        subprocess.run(['lipo', str(binaries / 'AeroFrame'), '-verify_arch', arch], check=True)
        with (contents / 'Info.plist').open('wb') as file:
            plistlib.dump({
                'CFBundleExecutable': 'AeroFrame', 'CFBundleIdentifier': 'io.github.aaronzsam101.aeroframe',
                'CFBundleName': 'AeroFrame', 'CFBundleDisplayName': 'AeroFrame',
                'CFBundlePackageType': 'APPL', 'CFBundleIconFile': 'AeroFrame.icns',
                'CFBundleShortVersionString': '0.0.0', 'CFBundleVersion': '1',
                'LSMinimumSystemVersion': '11.0', 'NSHighResolutionCapable': True,
            }, file)
        subprocess.run([sys.executable, 'ops/bundle-sources.py', str(resources / 'Sources')], check=True)
        (contents / 'PkgInfo').write_bytes(b'APPL????')
        subprocess.run(['codesign', '--force', '--sign', '-', str(app)], check=True)
        # ditto preserves application executable permissions and macOS bundle metadata.
        subprocess.run(['ditto', '-c', '-k', '--sequesterRsrc', '--keepParent', str(app), str(archive)], check=True)
        destination = output / f'AeroFrame-{args.label}.app'
        if destination.exists():
            shutil.rmtree(destination)
        shutil.copytree(app, destination)
    else:
        sources = root / 'Sources'
        subprocess.run([sys.executable, 'ops/bundle-sources.py', str(sources)], check=True)
        with zipfile.ZipFile(archive, 'w', zipfile.ZIP_DEFLATED) as bundle:
            bundle.write(source, 'AeroFrame.exe' if windows else 'AeroFrame')
            for path in sources.rglob('*'):
                if path.is_file():
                    bundle.write(path, str(path.relative_to(root)))
checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
archive.with_suffix('.sha256').write_text(f'{checksum}  {archive.name}\n', encoding='utf-8')
print(archive)
