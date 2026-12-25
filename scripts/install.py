#!/usr/bin/env python3
"""Install this app for the current user; no root access required."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent
APP_ID = 'io.github.qkit.QKit'
home = Path.home()
bin_dir = home / '.local/bin'
data_dir = Path(os.environ.get('XDG_DATA_HOME', home / '.local/share'))
# cargo máy cũ (<1.85) không build được edition 2024: dùng container (scripts/dbuild.sh).
if subprocess.run(['cargo', 'build', '--release', '--locked', '-j', '2'], cwd=ROOT).returncode:
    subprocess.run([str(ROOT / 'scripts/dbuild.sh')], cwd=ROOT, check=True)
bin_dir.mkdir(parents=True, exist_ok=True)
# Atomic replacement permits reinstalling while an older binary is running.
with tempfile.NamedTemporaryFile(dir=bin_dir, delete=False, prefix='.qkit-') as f:
    temporary = Path(f.name)
    with (ROOT / 'target/release/qkit').open('rb') as source:
        shutil.copyfileobj(source, f)
    f.flush()
    os.fsync(f.fileno())
temporary.chmod(0o755)
executable = bin_dir / 'qkit'
os.replace(temporary, executable)
icon = data_dir / f'icons/hicolor/scalable/apps/{APP_ID}.svg'
icon.parent.mkdir(parents=True, exist_ok=True)
shutil.copyfile(ROOT / f'data/{APP_ID}.svg', icon)
launcher = data_dir / f'applications/{APP_ID}.desktop'
launcher.parent.mkdir(parents=True, exist_ok=True)
escaped = str(executable)
for old, new in (('\\', '\\\\\\\\'), ('"', '\\\\"'), ('`', '\\\\`'), ('$', '\\\\$'), ('%', '%%')):
    escaped = escaped.replace(old, new)
desktop_entry = (ROOT / f'data/{APP_ID}.desktop').read_text(encoding='utf-8')
launcher.write_text(
    desktop_entry.replace('Exec=/usr/bin/qkit', f'Exec="{escaped}"'),
    encoding='utf-8',
)
for command in [
    ['desktop-file-validate', str(launcher)],
    ['update-desktop-database', str(launcher.parent)],
    ['gtk-update-icon-cache', '-f', '-t', str(data_dir / 'icons/hicolor')],
]:
    if shutil.which(command[0]):
        subprocess.run(command, check=True)
print(f'Installed {executable}\nLauncher: {launcher}')
