"""Regenerate standalone and desktop app icons from the shared brand on macOS."""
from pathlib import Path
import shutil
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

    desktop = root / 'desktop' / 'src-tauri' / 'icons'
    if desktop.is_dir():
        for size, name in ((32, '32x32.png'), (128, '128x128.png'), (256, '128x128@2x.png'), (512, 'icon.png')):
            run('sips', '-z', str(size), str(size), str(master), '--out', str(desktop / name))
        shutil.copy2(output / 'AeroFrame.icns', desktop / 'icon.icns')
        shutil.copy2(output / 'AeroFrame.ico', desktop / 'icon.ico')
        tray = desktop / 'tray-template.png'
        run('sips', '-s', 'format', 'png', str(desktop / 'tray-template.svg'), '--out', str(work / 'tray.png'))
        run('sips', '-z', '64', '64', str(work / 'tray.png'), '--out', str(tray))
print('Generated standalone and desktop icons from aeroframe-mark.svg')
