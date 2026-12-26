"""Bundle application and RAW decoder sources with a distributable binary."""
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tomllib

root = Path(__file__).resolve().parent.parent
output = Path(sys.argv[1]).resolve()
output.mkdir(parents=True, exist_ok=True)
for name in ['LICENSE', 'THIRD_PARTY_NOTICES.md']:
    shutil.copy2(root / name, output / name)
shutil.copytree(root / 'licenses', output / 'licenses', dirs_exist_ok=True)
lock = tomllib.loads((root / 'backend/Cargo.lock').read_text())
package = next(p for p in lock['package'] if p['name'] == 'rawler')
filename = f"rawler-{package['version']}.crate"
cargo_home = Path(os.environ.get('CARGO_HOME', str(Path.home() / '.cargo')))
if 'AEROFRAME_SOURCE_DIR' in os.environ:
    candidates = [Path(os.environ['AEROFRAME_SOURCE_DIR']) / filename]
else:
    candidates = list((cargo_home / 'registry/cache').glob(f'*/{filename}'))
source = next((p for p in candidates if hashlib.sha256(p.read_bytes()).hexdigest() == package['checksum']), None)
if source is None:
    raise SystemExit('matching rawler source crate missing; run cargo fetch --locked in backend first')
shutil.copy2(source, output / filename)
files = subprocess.check_output(['git', 'ls-files', '-z', '--cached'], cwd=root).split(b'\0')
with tarfile.open(output / 'AeroFrame-source.tar.gz', 'w:gz') as archive:
    for file in files:
        if file:
            path = root / os.fsdecode(file)
            if path.is_file():
                archive.add(path, arcname=f'AeroFrame/{os.fsdecode(file)}', recursive=False)
