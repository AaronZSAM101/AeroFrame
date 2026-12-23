"""Verify a packaged desktop app, optional DMG, and the sidecar's shutdown paths."""
import argparse
import json
import os
from pathlib import Path
import plistlib
import re
import signal
import subprocess
import sys
import tempfile
import tarfile
import time
import urllib.request
import zipfile

parser = argparse.ArgumentParser()
parser.add_argument('--artifact', required=True)
parser.add_argument('--dmg')
parser.add_argument('--label', required=True)
args = parser.parse_args()

with tempfile.TemporaryDirectory(prefix='aeroframe-desktop-smoke-') as work:
    root = Path(work)
    with zipfile.ZipFile(args.artifact) as archive:
        archive.extractall(root)
        for member in archive.infolist():
            mode = (member.external_attr >> 16) & 0o777
            if mode:
                (root / member.filename).chmod(mode)
    app = root / 'AeroFrame Desktop.app'
    contents = app / 'Contents'
    sources = contents / 'Resources/Sources'
    assert (sources / 'rawler-0.8.0.crate').is_file()
    assert (sources / 'licenses/rawler-LGPL-2.1.txt').is_file()
    with tarfile.open(sources / 'AeroFrame-source.tar.gz') as archive:
        assert 'AeroFrame/backend/src/full_size.rs' in archive.getnames()
        assert 'AeroFrame/frontend/src/components/WorkspaceSwitch.tsx' in archive.getnames()
    info = plistlib.loads((contents / 'Info.plist').read_bytes())
    assert info['CFBundleIdentifier'] == 'io.github.aaronzsam101.aeroframe.desktop'
    assert info['CFBundlePackageType'] == 'APPL'
    ats = info.get('NSAppTransportSecurity', {})
    assert ats.get('NSAllowsLocalNetworking') is True, 'WKWebView needs the local networking ATS exception'
    executable = contents / 'MacOS' / info['CFBundleExecutable']
    sidecar = contents / 'MacOS' / 'aeroframe-server'
    assert executable.is_file() and os.access(executable, os.X_OK)
    assert sidecar.is_file() and os.access(sidecar, os.X_OK)
    expected_arch = 'arm64' if 'arm64' in args.label else 'x86_64'
    for binary in (executable, sidecar):
        architectures = subprocess.check_output(['lipo', '-archs', str(binary)], text=True).split()
        assert architectures == [expected_arch], f'{binary.name}: expected {expected_arch}, got {architectures}'
    subprocess.run(['codesign', '--verify', '--deep', '--strict', str(app)], check=True)

    if args.dmg:
        dmg = Path(args.dmg)
        assert dmg.is_file(), f'DMG missing: {dmg}'
        with tempfile.TemporaryDirectory(prefix='aeroframe-dmg-smoke-') as dmg_work:
            mount = Path(dmg_work) / 'mount'
            mount.mkdir()
            attached = False
            try:
                subprocess.run(
                    ['hdiutil', 'attach', '-nobrowse', '-readonly', '-mountpoint', str(mount), str(dmg)],
                    check=True, stdout=subprocess.DEVNULL,
                )
                attached = True
                dmg_app = mount / app.name
                assert dmg_app.is_dir(), 'DMG is missing the app bundle'
                applications = mount / 'Applications'
                assert applications.is_symlink(), 'DMG is missing the Applications shortcut'
                assert os.readlink(applications) == '/Applications'
                dmg_info = plistlib.loads((dmg_app / 'Contents/Info.plist').read_bytes())
                assert dmg_info['CFBundleIdentifier'] == info['CFBundleIdentifier']
                assert dmg_info['CFBundleShortVersionString'] == info['CFBundleShortVersionString']
                subprocess.run(['codesign', '--verify', '--deep', '--strict', str(dmg_app)], check=True)
            finally:
                if attached:
                    subprocess.run(['hdiutil', 'detach', str(mount)], check=True)

    photos = root / 'photos'
    photos.mkdir()
    log = root / 'sidecar.log'

    def start():
        env = os.environ.copy()
        env.update(
            PHOTOS_DIR=str(photos),
            AEROFRAME_DATA_DIR=str(root / 'settings'),
            PORT='0',
            PATH=str(root / 'no-tools'),
        )
        with log.open('w', encoding='utf-8') as output:
            process = subprocess.Popen(
                [str(sidecar), '--no-browser', '--shutdown-on-stdin'],
                cwd=root, env=env, stdin=subprocess.PIPE, stdout=output, stderr=subprocess.STDOUT,
            )
        url = None
        for _ in range(150):
            text = log.read_text(encoding='utf-8', errors='replace')
            match = re.search(r'AeroFrame: (http://127\.0\.0\.1:\d+)', text)
            if match:
                url = match[1]
                break
            if process.poll() is not None:
                raise AssertionError(text)
            time.sleep(0.1)
        assert url, log.read_text(encoding='utf-8', errors='replace')
        return process, url

    def get(url, path):
        with urllib.request.urlopen(url + path, timeout=10) as response:
            return response.read()

    process, url = start()
    config = json.loads(get(url, '/api/config'))
    assert config['standalone'] and config['desktopToken']
    html = get(url, '/').decode()
    assert '<div id="root"></div>' in html
    process.stdin.write(b'shutdown\n')
    process.stdin.close()
    process.wait(timeout=10)
    assert process.returncode == 0, f'shutdown command exit code {process.returncode}'

    process, url = start()
    assert len(get(url, '/')) > 0
    process.stdin.close()
    process.wait(timeout=10)
    assert process.returncode == 0, f'stdin EOF exit code {process.returncode}'

    process, url = start()
    process.send_signal(signal.SIGTERM)
    process.wait(timeout=10)
    assert process.returncode == 0, f'SIGTERM exit code {process.returncode}'

    helper_code = '''
import subprocess, sys, time
sidecar, log_file, pid_file = sys.argv[1], sys.argv[2], sys.argv[3]
with open(log_file, 'w', encoding='utf-8') as output:
    child = subprocess.Popen(
        [sidecar, '--no-browser', '--shutdown-on-stdin'],
        stdin=subprocess.PIPE, stdout=output, stderr=subprocess.STDOUT,
    )
open(pid_file, 'w', encoding='utf-8').write(str(child.pid))
time.sleep(300)
'''
    parent_log = root / 'parent.log'
    parent_pid_file = root / 'parent-sidecar.pid'
    parent_env = os.environ.copy()
    parent_env.update(
        PHOTOS_DIR=str(root / 'parent-photos'),
        AEROFRAME_DATA_DIR=str(root / 'parent-settings'),
        PORT='0',
        PATH=str(root / 'no-tools'),
    )
    (root / 'parent-photos').mkdir()
    helper = subprocess.Popen(
        [sys.executable, '-c', helper_code, str(sidecar), str(parent_log), str(parent_pid_file)],
        env=parent_env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    sidecar_pid = None
    try:
        for _ in range(100):
            if parent_pid_file.is_file() and 'AeroFrame: http' in parent_log.read_text(encoding='utf-8', errors='replace'):
                sidecar_pid = int(parent_pid_file.read_text(encoding='utf-8'))
                break
            time.sleep(0.1)
        assert sidecar_pid, 'sidecar did not start under the helper parent'
        helper.kill()
        helper.wait(timeout=10)
        for _ in range(100):
            state = subprocess.run(
                ['ps', '-o', 'stat=', '-p', str(sidecar_pid)],
                capture_output=True, text=True,
            ).stdout.strip()
            if not state or state.startswith('Z'):
                break
            time.sleep(0.1)
        else:
            raise AssertionError('sidecar kept running after its parent exited')
        assert 'Received shutdown command on stdin' in parent_log.read_text(encoding='utf-8', errors='replace')
        assert 'Shutdown signal received, flushing meta cache' in parent_log.read_text(encoding='utf-8', errors='replace')
    finally:
        if helper.poll() is None:
            helper.kill()
            helper.wait()
        if sidecar_pid:
            try:
                os.kill(sidecar_pid, signal.SIGKILL)
            except ProcessLookupError:
                pass

    checked = 'desktop bundle, DMG, sidecar layout' if args.dmg else 'desktop bundle, sidecar layout'
    print(f'PASS: {checked}, codesign, ATS exception, embedded frontend and all shutdown paths')
