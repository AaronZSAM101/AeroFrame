"""Verify a packaged standalone app from an isolated directory, without GUI dialogs."""
import argparse
import hashlib
import json
from pathlib import Path
import os
import re
import signal
import struct
import zlib
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
import zipfile
import plistlib
import ctypes

parser = argparse.ArgumentParser()
parser.add_argument('--artifact', required=True)
parser.add_argument('--frontend')
args = parser.parse_args()
with tempfile.TemporaryDirectory(prefix='aeroframe-smoke-') as work:
    root = Path(work)
    with zipfile.ZipFile(args.artifact) as archive:
        archive.extractall(root)
        for member in archive.infolist():
            mode = (member.external_attr >> 16) & 0o777
            if mode:
                (root / member.filename).chmod(mode)
    exe = root / ('AeroFrame.exe' if os.name == 'nt' else 'AeroFrame')
    app_bundle = root / 'AeroFrame.app'
    if app_bundle.exists():
        contents = app_bundle / 'Contents'
        info = plistlib.loads((contents / 'Info.plist').read_bytes())
        assert info['CFBundlePackageType'] == 'APPL'
        assert (contents / 'MacOS' / info['CFBundleExecutable']).is_file()
        assert (contents / 'Resources' / info['CFBundleIconFile']).read_bytes().startswith(b'icns')
        subprocess.run(['codesign', '--verify', '--deep', '--strict', str(app_bundle)], check=True)
        exe = contents / 'Resources/aeroframe-server'
        expected_arch = 'arm64' if 'macos-arm64' in Path(args.artifact).name else 'x86_64'
        for binary in (exe, contents / 'MacOS' / info['CFBundleExecutable']):
            architectures = subprocess.check_output(['lipo', '-archs', str(binary)], text=True).split()
            assert architectures == [expected_arch], f'{binary.name}: expected {expected_arch}, got {architectures}'
    sources = contents / 'Resources/Sources' if app_bundle.exists() else root / 'Sources'
    assert (sources / 'rawler-0.8.0.crate').is_file()
    assert (sources / 'licenses/rawler-LGPL-2.1.txt').is_file()
    assert (sources / 'AeroFrame-source.tar.gz').is_file()
    if os.name == 'nt':
        extract_icons = ctypes.windll.shell32.ExtractIconExW
        extract_icons.argtypes = [ctypes.c_wchar_p, ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint]
        extract_icons.restype = ctypes.c_uint
        assert extract_icons(str(exe), -1, None, None, 0) > 0, 'EXE must contain an icon'
    exe.chmod(0o755)
    photos = root / 'photos'
    photos.mkdir()
    destination = root / '图库 with spaces'
    destination.mkdir()
    nested = destination / 'Folder' / '2026'
    nested.mkdir(parents=True)
    def chunk(name, content):
        return struct.pack('>I', len(content)) + name + content + struct.pack('>I', zlib.crc32(name + content))
    model = b'AeroFrame Test Camera\x00'
    date = b'2026:11:22 12:34:56\x00'
    offset = 8 + 2 + 2 * 12 + 4
    tiff = b'II' + struct.pack('<HIH', 42, 8, 2)
    tiff += struct.pack('<HHII', 0x110, 2, len(model), offset)
    tiff += struct.pack('<HHII', 0x132, 2, len(date), offset + len(model))
    tiff += struct.pack('<I', 0) + model + date
    png = b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', 1, 1, 8, 2, 0, 0, 0)) + chunk(b'eXIf', tiff) + chunk(b'IDAT', zlib.compress(b'\x00\xff\x00\x00')) + chunk(b'IEND', b'')
    (nested / 'sample.png').write_bytes(png)
    env = os.environ.copy()
    env.update(PHOTOS_DIR=str(photos), AEROFRAME_DATA_DIR=str(root / 'settings'), PORT='0', PATH=str(root / 'no-tools'))
    log = root / 'app.log'
    with log.open('w', encoding='utf-8') as output:
        app = subprocess.Popen([str(exe), '--no-browser'], cwd=root, env=env, stdout=output, stderr=subprocess.STDOUT)
    try:
        url = None
        for _ in range(150):
            text = log.read_text(encoding='utf-8', errors='replace')
            match = re.search(r'AeroFrame: (http://127\.0\.0\.1:\d+)', text)
            if match:
                url = match[1]
                break
            if app.poll() is not None:
                raise RuntimeError(text)
            time.sleep(0.1)
        if not url:
            raise RuntimeError(log.read_text(encoding='utf-8', errors='replace'))
        def get(path, headers=None):
            with urllib.request.urlopen(urllib.request.Request(url + path, headers=headers or {}), timeout=10) as response:
                return response.read()
        config = json.loads(get('/api/config'))
        assert config['standalone'] and config['desktopToken']
        assert not config['exiftoolAvailable'], 'basic EXIF test must run without ExifTool'
        html = get('/').decode()
        assets = re.findall(r'(?:src|href)="(/assets/[^"]+)"', html)
        assert assets and all(len(get(path)) > 0 for path in assets)
        if args.frontend:
            expected = Path(args.frontend).resolve()
            assert get('/') == (expected / 'index.html').read_bytes()
            assert all(get(path) == (expected / path.lstrip('/')).read_bytes() for path in assets)
        assert get('/view/missing.jpg') == get('/')
        payload = json.dumps({'path': str(destination)}).encode()
        request = urllib.request.Request(url + '/api/admin/set_photos_dir', data=payload, headers={'Content-Type': 'application/json'})
        try:
            urllib.request.urlopen(request)
            raise AssertionError('write accepted without token')
        except urllib.error.HTTPError as error:
            assert error.code == 403
        request.add_header('X-AeroFrame-Token', config['desktopToken'])
        with urllib.request.urlopen(request) as response:
            assert json.load(response)['ok']
        assert Path(json.loads((root / 'settings/library.json').read_text(encoding='utf-8'))) == destination
        photos = json.loads(get('/api/photos'))
        assert len(photos) == 1 and photos[0]['folder'] == 'Folder/2026'
        for _ in range(100):
            with urllib.request.urlopen(url + '/api/photos', timeout=10) as response:
                photos = json.load(response)
                pending = int(response.headers['x-metadata-pending'])
            if pending == 0:
                break
            time.sleep(0.1)
        assert pending == 0, 'EXIF extraction did not finish'
        assert photos[0]['exif']['model'] == 'AeroFrame Test Camera'
        assert photos[0]['date_sort_key'] == 20261122123456, photos[0]['exif']['date_taken']
        assert get('/photos/Folder/2026/sample.png') == png
        assert len(get('/thumb/Folder/2026/sample.png')) > 0
        (nested / 'unreadable.jpg').write_bytes(b'not an image')
        for _ in range(100):
            with urllib.request.urlopen(url + '/api/photos', timeout=10) as response:
                photos = json.load(response)
                pending = int(response.headers['x-metadata-pending'])
            if pending == 0:
                break
            time.sleep(0.1)
        assert len(photos) == 2 and pending == 0, 'unreadable EXIF must settle instead of retrying forever'
        try:
            get('/api/config', {'Host': 'attacker.invalid'})
            raise AssertionError('untrusted Host accepted')
        except urllib.error.HTTPError as error:
            assert error.code == 403
        print('PASS: embedded assets, SPA route, Unicode directory switch, cold-cache EXIF, persisted selection, token and Host protection')
    finally:
        if os.name == 'nt':
            app.terminate()
        else:
            app.send_signal(signal.SIGTERM)
        try:
            app.wait(timeout=15)
        except subprocess.TimeoutExpired:
            app.kill()
            app.wait()
