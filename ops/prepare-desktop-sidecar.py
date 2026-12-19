"""Build the embedded frontend server and place it where Tauri expects the sidecar."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess

root = Path(__file__).resolve().parent.parent
parser = argparse.ArgumentParser()
parser.add_argument('--target')
parser.add_argument('--skip-frontend', action='store_true')
args = parser.parse_args()

if args.target:
    target = args.target
else:
    output = subprocess.check_output(['rustc', '-vV'], text=True)
    target = next(line.split()[1] for line in output.splitlines() if line.startswith('host: '))

if not args.skip_frontend:
    subprocess.run(['npm', '--prefix', str(root / 'frontend'), 'run', 'build'], check=True)

dist = root / 'frontend' / 'dist'
if not (dist / 'index.html').is_file():
    raise SystemExit('frontend/dist/index.html is missing; build the frontend first')

env = os.environ.copy()
if 'apple-darwin' in target:
    env.setdefault('MACOSX_DEPLOYMENT_TARGET', '11.0')

subprocess.run([
    'cargo', 'build', '--release', '--locked',
    '--manifest-path', str(root / 'backend' / 'Cargo.toml'),
    '--features', 'standalone', '--target', target,
], check=True, env=env)

windows = 'windows' in target
binary = root / 'backend' / 'target' / target / 'release' / ('photo-viewer.exe' if windows else 'photo-viewer')
if not binary.is_file():
    raise SystemExit(f'missing server binary: {binary}')

destination = root / 'desktop' / 'src-tauri' / 'binaries' / f'aeroframe-server-{target}{".exe" if windows else ""}'
destination.parent.mkdir(parents=True, exist_ok=True)
shutil.copy2(binary, destination)
print(destination)
