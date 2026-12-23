"""Fetch the explicitly listed CC0 RAW regression samples and verify their hashes."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess

parser = argparse.ArgumentParser()
parser.add_argument('--output', required=True, type=Path)
args = parser.parse_args()
manifest = json.loads(Path(__file__).with_name('raw-samples.json').read_text())
args.output.mkdir(parents=True, exist_ok=True)
for sample in manifest:
    path = args.output / sample['file']
    valid = lambda: path.is_file() and hashlib.sha256(path.read_bytes()).hexdigest() == sample['sha256']
    if not valid():
        temporary = path.with_suffix(path.suffix + '.download')
        try:
            subprocess.run(['curl', '-fLsS', '--retry', '3', '--max-time', '300', sample['url'].replace(' ', '%20'), '-o', str(temporary)], check=True)
            if hashlib.sha256(temporary.read_bytes()).hexdigest() != sample['sha256']:
                raise RuntimeError(f'checksum mismatch: {sample["file"]}')
            temporary.replace(path)
        finally:
            temporary.unlink(missing_ok=True)
    print(f'PASS {sample["file"]}', flush=True)
(args.output / 'manifest.json').write_text(json.dumps(manifest, indent=2) + '\n')
