#!/usr/bin/env python3
"""Cài / gỡ qkit-helper (root, systemd). Chạy một lần bằng sudo.

  sudo python3 scripts/install-helper.py install [--uid N] [--binary PATH]
  sudo python3 scripts/install-helper.py uninstall

Cài: /usr/libexec/qkit/qkit-helper, /etc/qkit/helper.conf (uid được phép gọi),
/etc/systemd/system/qkit-helper{,-resume}.service, bật ec_sys write_support (quạt/pin), và TẮT các service cũ
mà helper thay thế (msi-power-mode, msi-dc-restore). Không cần polkit: quyền do SO_PEERCRED + uid trong helper.conf.
Gỡ: dừng + tắt service, bỏ các file trên (systemd tự dọn /run/qkit khi service dừng); bật lại service cũ nếu còn.
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = Path('/usr/libexec/qkit/qkit-helper')
CONF = Path('/etc/qkit/helper.conf')
UNIT = Path('/etc/systemd/system/qkit-helper.service')
RESUME = Path('/etc/systemd/system/qkit-helper-resume.service')
MODPROBE = Path('/etc/modprobe.d/qkit-ec_sys.conf')
MODLOAD = Path('/etc/modules-load.d/qkit-ec_sys.conf')
# Service cũ do helper thay thế: tắt khi cài, bật lại khi gỡ.
OLD_SERVICES = ['msi-power-mode.service', 'msi-dc-restore.service']


def systemctl(*args, check=True):
    subprocess.run(['systemctl', *args], check=check)


def install(uid, binary):
    BIN.parent.mkdir(parents=True, exist_ok=True)
    tmp = BIN.with_suffix('.new')
    shutil.copyfile(binary, tmp)
    tmp.chmod(0o755)
    os.replace(tmp, BIN)  # thay nguyên tử, helper đang chạy vẫn cập nhật được
    CONF.parent.mkdir(parents=True, exist_ok=True)
    CONF.write_text(f'allowed_uid={uid}\n')
    CONF.chmod(0o644)
    shutil.copyfile(ROOT / 'data/helper/qkit-helper.service', UNIT)
    shutil.copyfile(ROOT / 'data/helper/qkit-helper-resume.service', RESUME)
    MODPROBE.write_text('options ec_sys write_support=1\n')
    MODLOAD.write_text('ec_sys\n')
    subprocess.run(['modprobe', 'ec_sys', 'write_support=1'], check=False)
    systemctl('daemon-reload')
    for old in OLD_SERVICES:
        systemctl('disable', old, check=False)
    systemctl('enable', 'qkit-helper.service', 'qkit-helper-resume.service')
    systemctl('restart', 'qkit-helper.service')
    print(f'Đã cài qkit-helper cho uid {uid}')


def uninstall():
    systemctl('disable', '--now', 'qkit-helper.service', check=False)
    systemctl('disable', 'qkit-helper-resume.service', check=False)
    for old in OLD_SERVICES:
        if Path('/etc/systemd/system', old).exists():
            systemctl('enable', old, check=False)
    for path in (UNIT, RESUME, CONF, BIN, MODPROBE, MODLOAD):
        path.unlink(missing_ok=True)
    for d in (BIN.parent, CONF.parent):
        try:
            d.rmdir()
        except OSError:
            pass
    systemctl('daemon-reload')
    print('Đã gỡ qkit-helper')


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('action', choices=['install', 'uninstall'])
    ap.add_argument('--uid', type=int, default=int(os.environ.get('SUDO_UID', 0)))
    ap.add_argument('--binary', default=str(ROOT / 'target/release/qkit-helper'))
    a = ap.parse_args()
    if os.geteuid() != 0:
        sys.exit('Cần root: chạy lại với sudo.')
    if a.action == 'uninstall':
        uninstall()
    else:
        if a.uid == 0:
            sys.exit('Không xác định được uid người dùng; dùng --uid N.')
        if not Path(a.binary).is_file():
            sys.exit(f'Chưa build helper: {a.binary}')
        install(a.uid, a.binary)


main()
