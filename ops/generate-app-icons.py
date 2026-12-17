"""Regenerate macOS and Windows icons from the shared brand SVG on macOS."""
from pathlib import Path
import struct
import subprocess
import tempfile

root = Path(__file__).resolve().parent.parent
output = root / 'ops/icons'
output.mkdir(exist_ok=True)
source = root / 'frontend/src/assets/brand/aeroframe-mark.svg'

def run(*args):
    subprocess.run(args, check=True, stdout=subprocess.DEVNULL)

with tempfile.TemporaryDirectory(prefix='aeroframe-icons-') as work:
    work = Path(work)
    master = work / 'master.png'
    run('sips', '-s', 'format', 'png', str(source), '--out', str(master))
    iconset = work / 'AeroFrame.iconset'
    iconset.mkdir()
    for size in (16, 32, 128, 256, 512):
        for scale in (1, 2):
            name = f'icon_{size}x{size}' + ('@2x' if scale == 2 else '') + '.png'
            run('sips', '-z', str(size * scale), str(size * scale), str(master), '--out', str(iconset / name))
    run('iconutil', '-c', 'icns', str(iconset), '-o', str(output / 'AeroFrame.icns'))
    sizes = (16, 24, 32, 48, 64, 128, 256)
    payloads = []
    for size in sizes:
        image = work / f'{size}.png'
        run('sips', '-z', str(size), str(size), str(master), '--out', str(image))
        payloads.append(image.read_bytes())
    offset = 6 + 16 * len(sizes)
    data = struct.pack('<HHH', 0, 1, len(sizes))
    for size, png in zip(sizes, payloads):
        data += struct.pack('<BBBBHHII', size % 256, size % 256, 0, 0, 1, 32, len(png), offset)
        offset += len(png)
    (output / 'AeroFrame.ico').write_bytes(data + b''.join(payloads))
print('Generated AeroFrame.icns and AeroFrame.ico from aeroframe-mark.svg')
