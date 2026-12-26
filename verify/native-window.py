"""Launch an unpacked Windows or Linux desktop build with isolated settings."""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request

with tempfile.TemporaryDirectory() as work:
    root = Path(work)
    shutil.unpack_archive(sys.argv[1], work)
    windows = sys.platform == 'win32'
    exe = root / ('AeroFrame.exe' if windows else 'AeroFrame')
    assert list(root.iterdir()) == [exe], 'portable archive must contain only the executable'
    log = root / ('AeroFrame/logs/app.log' if windows else 'aeroframe/app.log')
    env = dict(os.environ, LOCALAPPDATA=work, XDG_DATA_HOME=work, XDG_STATE_HOME=work, AEROFRAME_DATA_DIR=str(root / 'data'))
    proc = subprocess.Popen([exe], env=env)
    try:
        for _ in range(300):
            trace = log.read_text(errors='replace') if log.exists() else ''
            if 'desktop: main window created' in trace or proc.poll() is not None:
                break
            time.sleep(.2)
        assert 'desktop: main window created' in trace, trace
        address = re.search(r'sidecar ready at (127\.0\.0\.1:\d+)', trace)[1]
        for mode in ['finished', 'culling']:
            with urllib.request.urlopen(f'http://{address}/{mode}/api/config', timeout=5) as response:
                assert json.load(response)['workspace'] == mode
    finally:
        proc.terminate()
        proc.wait(timeout=10)
        for _ in range(100):
            try:
                urllib.request.urlopen(f'http://{address}/api/config', timeout=1).close()
            except (OSError, NameError):
                break
            time.sleep(.1)
        else:
            raise RuntimeError('sidecar still running')
