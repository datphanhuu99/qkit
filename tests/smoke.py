#!/usr/bin/python3
"""Exercise the real GTK UI and ksni D-Bus menu in an isolated display/session.
Run: xvfb-run -a dbus-run-session /usr/bin/python3 tests/smoke.py target/debug/qkit
"""
import ctypes
import re
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
os.environ['GDK_BACKEND'] = 'x11'
os.environ['GIO_USE_VFS'] = 'local'
import gi
gi.require_version('Gdk', '3.0')
gi.require_version('Gtk', '3.0')
from gi.repository import Gio, GLib, Gdk, Gtk, GdkPixbuf
import pyatspi

APP = 'io.github.qkit.QKit'
context = GLib.MainContext.default()
registered = []
notifications = []
wm_log = open('output/window-manager.log', 'w')
wm = subprocess.Popen(['mutter', '--x11', '--sm-disable'], stdout=wm_log, stderr=wm_log, env=dict(os.environ, XDG_CURRENT_DESKTOP='Xvfb'))
time.sleep(1)
connection = Gio.bus_get_sync(Gio.BusType.SESSION, None)
xml = '''<node><interface name="org.kde.StatusNotifierWatcher">
<method name="RegisterStatusNotifierItem"><arg type="s" direction="in"/></method>
<method name="RegisterStatusNotifierHost"><arg type="s" direction="in"/></method>
<property name="IsStatusNotifierHostRegistered" type="b" access="read"/>
<property name="RegisteredStatusNotifierItems" type="as" access="read"/>
<property name="ProtocolVersion" type="i" access="read"/>
<signal name="StatusNotifierItemRegistered"><arg type="s"/></signal>
</interface></node>'''
def method(conn, sender, path, interface, name, params, invocation):
    if name == 'RegisterStatusNotifierItem':
        registered.append((sender, params.unpack()[0]))
    invocation.return_value(None)
def prop(conn, sender, path, interface, name):
    return {'IsStatusNotifierHostRegistered': GLib.Variant('b', True),
            'RegisteredStatusNotifierItems': GLib.Variant('as', []),
            'ProtocolVersion': GLib.Variant('i', 0)}[name]
connection.register_object('/StatusNotifierWatcher', Gio.DBusNodeInfo.new_for_xml(xml).interfaces[0], method, prop, None)
watcher_owner = None
# Avoid activating the user's real portal services inside this isolated session.
Gio.bus_own_name_on_connection(connection, 'org.freedesktop.portal.Desktop', Gio.BusNameOwnerFlags.NONE, None, None)
notification_xml = '''<node><interface name="org.freedesktop.Notifications">
<method name="GetCapabilities"><arg type="as" direction="out"/></method>
<method name="GetServerInformation"><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/></method>
<method name="Notify"><arg type="s" direction="in"/><arg type="u" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="as" direction="in"/><arg type="a{sv}" direction="in"/><arg type="i" direction="in"/><arg type="u" direction="out"/></method>
<method name="CloseNotification"><arg type="u" direction="in"/></method>
</interface></node>'''
def notify(conn, sender, path, interface, name, params, invocation):
    if name == 'GetCapabilities': result = GLib.Variant('(as)', (['body', 'actions'],))
    elif name == 'GetServerInformation': result = GLib.Variant('(ssss)', ('Smoke', 'QKit', '1', '1.2'))
    elif name == 'Notify':
        notifications.append(params.unpack())
        result = GLib.Variant('(u)', (len(notifications),))
    else: result = None
    invocation.return_value(result)
connection.register_object('/org/freedesktop/Notifications', Gio.DBusNodeInfo.new_for_xml(notification_xml).interfaces[0], notify, None, None)
Gio.bus_own_name_on_connection(connection, 'org.freedesktop.Notifications', Gio.BusNameOwnerFlags.NONE, None, None)

def pump():
    while context.pending(): context.iteration(False)
def wait(predicate, timeout=12):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        pump()
        value = predicate()
        if value: return value
        if process.poll() is not None: raise AssertionError(f'App exited {process.returncode}')
        time.sleep(.08)
    raise AssertionError(f'Timed out: {predicate}')
def descendants(node):
    yield node
    try:
        for child in node:
            if child: yield from descendants(child)
    except (Exception,): pass
def nodes():
    result = []
    for app in pyatspi.Registry.getDesktop(0):
        try:
            if app and app.get_process_id() == process.pid:
                app.clear_cache()
                result.extend(descendants(app))
        except GLib.Error: pass
    return result
def find(name, role=None):
    for n in nodes():
        try:
            if n.name in (name, f"{name} {name}") and (role is None or n.getRoleName() == role): return n
        except GLib.Error: pass
    return None
def copy_image():
    clipboard = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
    clipboard.set_text('waiting for image', -1)
    find('Copy').queryAction().doAction(0)
    image = wait(clipboard.wait_for_image)
    assert not find('Copied to clipboard')
    return image

def send_input(title="Time for a break", crop=False, keys=(9,)):
    tree = subprocess.check_output(['xwininfo', '-root', '-tree'], text=True)
    match = re.search(rf'(0x[0-9a-f]+) "{title}": \("qkit"', tree)
    assert match, tree
    xlib = ctypes.CDLL('libX11.so.6')
    xlib.XOpenDisplay.restype = ctypes.c_void_p
    display = xlib.XOpenDisplay(None)
    xlib.XSetInputFocus.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_ulong]
    xlib.XSetInputFocus(display, int(match[1], 16), 2, 0)
    xtst = ctypes.CDLL('libXtst.so.6')
    if crop:
        pointer, number = ctypes.c_void_p, ctypes.c_int
        xtst.XTestFakeMotionEvent.argtypes = [pointer, number, number, number, ctypes.c_ulong]
        xtst.XTestFakeButtonEvent.argtypes = [pointer, number, number, ctypes.c_ulong]
        xtst.XTestFakeMotionEvent(display, 0, 380, 300, 0)
        xtst.XTestFakeButtonEvent(display, 1, 1, 50)
        xtst.XTestFakeMotionEvent(display, 0, 630, 510, 50)
        xtst.XTestFakeButtonEvent(display, 1, 0, 50)
    else:
        xtst.XTestFakeKeyEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
        for code in keys:
            xtst.XTestFakeKeyEvent(display, code, 1, 0)
        for code in reversed(keys):
            xtst.XTestFakeKeyEvent(display, code, 0, 0)
    xlib.XFlush.argtypes = [ctypes.c_void_p]
    xlib.XFlush(display)
    xlib.XCloseDisplay.argtypes = [ctypes.c_void_p]
    xlib.XCloseDisplay(display)

def screenshot(name):
    time.sleep(.25)  # Let the compositor paint the latest accessibility state.
    root = Gdk.get_default_root_window()
    image = Gdk.pixbuf_get_from_window(root, 0, 0, root.get_width(), root.get_height())
    image.savev(str(Path('output') / name), 'png', [], [])

def bus_call(destination, path, interface, method, parameters):
    completed = []
    connection.call(destination, path, interface, method, parameters, None,
        Gio.DBusCallFlags.NONE, 5000, None, lambda source, result, *_: completed.append(result), None)
    wait(lambda: completed)
    return connection.call_finish(completed[0])

def tray_layout():
    sender, _ = registered[0]
    return bus_call(sender, '/MenuBar', 'com.canonical.dbusmenu', 'GetLayout',
        GLib.Variant('(iias)', (0, -1, []))).unpack()[1]
def menu_items():
    def walk(n):
        yield n
        for child in n[2]: yield from walk(child)
    return list(walk(tray_layout()))
def tray_click(text):
    item = next(n for n in menu_items() if n[1].get('label') == text)
    bus_call(registered[0][0], '/MenuBar', 'com.canonical.dbusmenu', 'Event',
        GLib.Variant('(isvu)', (item[0], 'clicked', GLib.Variant('s', ''), 0)))

def visible_windows():
    result = []
    for node in nodes():
        try:
            if node.getRoleName() in ('frame', 'dialog', 'window') and node.getState().contains(pyatspi.STATE_SHOWING): result.append(node)
        except GLib.Error: pass
    return result

def menu_has(text):
    return any(n[1].get('label') == text for n in menu_items())
def status_has(text):
    return text in tray_layout()[2][0][1]['label']
def settings_choice(submenu_label, choice):
    parent = next(n for n in menu_items() if n[1].get('label') == submenu_label)
    item = next(n for n in parent[2] if n[1].get('label') == choice)
    bus_call(registered[0][0], '/MenuBar', 'com.canonical.dbusmenu', 'Event',
        GLib.Variant('(isvu)', (item[0], 'clicked', GLib.Variant('s', ''), 0)))

portal_xml = """<node><interface name="org.freedesktop.portal.Screenshot">
<method name="Screenshot"><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/>
<arg type="o" direction="out"/></method></interface></node>"""
captures = []
def capture(conn, sender, path, interface, name, params, invocation):
    options = params.unpack()[1]
    assert options['interactive']
    handle = f"{path}/request/{sender[1:].replace('.', '_')}/{options['handle_token']}"
    captures.append(handle)
    fixture = (Path('output') / 'fixture.png').resolve().as_uri()
    responses = [
        (0, {'uri': GLib.Variant('s', fixture)}),
        (1, {}),  # Explicit cancellation
        (2, {}),  # Dismissed GNOME picker
        (0, {'uri': GLib.Variant('s', '')}),
    ]
    conn.emit_signal(sender, handle, 'org.freedesktop.portal.Request', 'Response',
                     GLib.Variant('(ua{sv})', responses[len(captures) - 1]))
    invocation.return_value(GLib.Variant('(o)', (handle,)))
connection.register_object('/org/freedesktop/portal/desktop',
    Gio.DBusNodeInfo.new_for_xml(portal_xml).interfaces[0], capture, None, None)

with tempfile.TemporaryDirectory(prefix='qkit-smoke-') as config:
    folder = Path(config) / 'qkit'; folder.mkdir()
    (folder / 'settings.json').write_text(json.dumps(dict(focus_minutes=1, short_break_minutes=1,
        long_break_minutes=1, sessions=2, auto_advance=False, break_overlay=True, launch_on_login=False)))
    env = dict(os.environ, XDG_CONFIG_HOME=config, GDK_BACKEND='x11', GTK_A11Y='atspi', GTK_USE_PORTAL='0', GIO_USE_VFS='local', GSETTINGS_BACKEND='memory', XDG_CURRENT_DESKTOP='Xvfb')
    extension = Path('data/qkit-capture@io.github.qkit')
    schemas = Path(config) / 'data/gnome-shell/extensions' / extension.name / 'schemas'
    schemas.mkdir(parents=True)
    subprocess.run(['glib-compile-schemas', '--strict', '--targetdir', schemas, extension / 'schemas'], check=True)
    env['XDG_DATA_HOME'] = str(Path(config) / 'data')
    with open('output/smoke.log', 'w') as log:
        process = subprocess.Popen([str(Path(sys.argv[1]).resolve())], env=env, stdout=log, stderr=log)
        try:
            wait(lambda: visible_windows(), timeout=45)
            watcher_owner = Gio.bus_own_name_on_connection(connection, 'org.kde.StatusNotifierWatcher', Gio.BusNameOwnerFlags.NONE, None, None)
            wait(lambda: registered)
            wait(lambda: not visible_windows())
            assert not menu_has('Open QKit')
            print('PASS: fallback without host, hidden window after tray connection', flush=True)
            wait(lambda: status_has('Running'))
            assert not menu_has('Start') and not menu_has('Start next session automatically')
            tray_click('Pause'); wait(lambda: status_has('Paused'))
            # The app uses the memory GSettings backend in this private session.
            tray_click('Screenshot shortcut…')
            wait(lambda: find('No shortcut'))
            time.sleep(.4)
            send_input('Screenshot shortcut', keys=(37, 64, 30))  # Ctrl+Alt+U
            wait(lambda: find('Ctrl+Alt+U'))
            # Shift changes the US number-row symbol to $, but the binding
            # must retain the base key and a separate Shift modifier.
            send_input('Screenshot shortcut', keys=(37, 50, 13))
            wait(lambda: find('Shift+Ctrl+4') or find('Ctrl+Shift+4'))
            find('Save shortcut').queryAction().doAction(0)
            wait(lambda: not visible_windows())
            tray_click('Screenshot shortcut…')
            wait(lambda: find('Shift+Ctrl+4') or find('Ctrl+Shift+4'))
            assert not find('Use the QKit Menu Capture extension', 'check box')
            find('Clear').queryAction().doAction(0)
            wait(lambda: find('No shortcut'))
            find('Save shortcut').queryAction().doAction(0)
            wait(lambda: not visible_windows())
            print('PASS: capture shortcut recording, saving and clearing', flush=True)
            # Alternating bars make blur measurable in the clipboard image.
            stripes = bytes([0, 0, 0] * 4 + [255, 255, 255] * 4) * (160 * 1024)
            fixture = GdkPixbuf.Pixbuf.new_from_bytes(GLib.Bytes.new(stripes),
                GdkPixbuf.Colorspace.RGB, False, 8, 1280, 1024, 1280 * 3)
            fixture.savev('output/fixture.png', 'png', [], [])
            tray_click('Take screenshot…')
            wait(lambda: find('Copy'))
            for name in ('Crop', 'Pen', 'Arrow', 'Box', 'Cover', 'Blur', 'Undo', 'Redo', 'Save PNG…'):
                assert find(name), name
            find('Pen').queryAction().doAction(0)
            wait(lambda: find('Drag to draw freehand'))
            find('Crop').queryAction().doAction(0)
            wait(lambda: find('Drag to select the area to copy or save'))
            time.sleep(.4)
            send_input('Screenshot', crop=True)
            time.sleep(.4)
            find('Blur').queryAction().doAction(0)
            wait(lambda: find('Drag to blur an area. Use Cover for secrets.'))
            send_input('Screenshot', crop=True)
            time.sleep(.4)
            screenshot('editor.png')
            image = copy_image()
            assert image and 0 < image.get_width() < Gdk.get_default_root_window().get_width()
            assert 60 < image.get_pixels()[0] < 195
            find('Undo').queryAction().doAction(0)
            wait(lambda: find('Redo').getState().contains(pyatspi.STATE_SENSITIVE))
            restored = copy_image()
            assert restored.get_pixels()[0] in (0, 255)
            for keys in [(37, 50, 52), (37, 29)]:  # Ctrl+Shift+Z and Ctrl+Y
                send_input('Screenshot', keys=keys)
                wait(lambda: not find('Redo').getState().contains(pyatspi.STATE_SENSITIVE))
                redone = copy_image()
                assert redone.get_pixels() == image.get_pixels()
                if len(keys) == 3:
                    find('Undo').queryAction().doAction(0)
                    wait(lambda: find('Redo').getState().contains(pyatspi.STATE_SENSITIVE))
            send_input('Screenshot')
            wait(lambda: not visible_windows())
            for count in (2, 3, 4):
                subprocess.run([sys.argv[1], '--screenshot'], env=env, check=True, timeout=5)
                wait(lambda: len(captures) == count)
                time.sleep(.4)  # Allow time for a stray error dialog to appear.
                assert status_has('Paused') and not visible_windows()
            print('PASS: screenshot portal, clipboard, shortcut and cancellation', flush=True)
            tray_click('Resume'); wait(lambda: status_has('Running'))
            assert not visible_windows()
            # Direct SNI activation must also leave the main window hidden.
            bus_call(registered[0][0], '/StatusNotifierItem', 'org.kde.StatusNotifierItem', 'Activate', GLib.Variant('(ii)', (0, 0)))
            assert not visible_windows()
            print('PASS: automatic focus startup, pause/resume and icon activation without a window', flush=True)
            completed = 0 if '--quick' in sys.argv else 1
            if completed:
                wait(lambda: find('Break Time'), timeout=68)
                wait(lambda: notifications)
                assert notifications[0][3] == 'Focus complete'
            else:
                tray_click('Take a break now')
                wait(lambda: find('Break Time'))
            screenshot('break.png')
            find('☾  Snooze 5m').queryAction().doAction(0)
            wait(lambda: status_has('Focus') and status_has('05:'))
            wait(lambda: not visible_windows())
            tray_click('Take a break now')
            wait(lambda: find('Break Time'))
            find('ϟ  Back to focus').queryAction().doAction(0)
            wait(lambda: status_has('Focus'))
            wait(lambda: not visible_windows())
            tray_click('Take a break now')
            wait(lambda: find('Break Time'))
            assert find('Back to tray') is None and find('Back to timer') is None
            time.sleep(.4)  # Let the compositor finish mapping the break window before Escape.
            send_input()
            wait(lambda: not visible_windows())
            wait(lambda: status_has('Focus'))
            assert not visible_windows()
            print('PASS: Escape returns to focus and hides the break reminder', flush=True)
            settings_choice('Focus minutes: 1', '30')
            wait(lambda: menu_has('Focus minutes: 30'))
            tray_click('Launch at login')
            wait(lambda: (Path(config) / f'autostart/{APP}.desktop').exists())
            wait(lambda: json.loads((folder / 'settings.json').read_text())['launch_on_login'])
            settings = json.loads((folder / 'settings.json').read_text())
            assert settings['focus_minutes'] == 30 and settings['launch_on_login'] and settings['auto_advance']
            # Read once so the timer cannot tick from 01:00 to 00:59 between checks.
            current = tray_layout()[2][0][1]['label']
            assert '00:' in current or '01:00' in current, current
            tray_click('Full-screen break reminders')
            wait(lambda: not json.loads((folder / 'settings.json').read_text())['break_overlay'])
            assert not visible_windows()
            tray_click('Reset cycle…'); wait(lambda: menu_has('Confirm reset cycle'))
            assert not visible_windows()
            tray_click('Cancel reset'); wait(lambda: menu_has('Reset cycle…'))
            assert menu_has(f'{completed} focus sessions completed')
            tray_click('Reset cycle…'); wait(lambda: menu_has('Confirm reset cycle'))
            tray_click('Confirm reset cycle'); wait(lambda: status_has('30:00') and status_has('Running'))
            assert menu_has('0 focus sessions completed') and not visible_windows()
            print('PASS: menu settings persistence, login entry, inline reset/cancel, no new windows', flush=True)
            other = subprocess.run([str(Path(sys.argv[1]).resolve())], env=env, timeout=5)
            assert other.returncode == 0 and process.poll() is None and not visible_windows()
            # A paused timer has no scheduled ticks. Tray and fallback actions
            # must still take effect, and resetting must restart the countdown.
            tray_click('Pause')
            wait(lambda: status_has('Paused'))
            registration_count = len(registered)
            Gio.bus_unown_name(watcher_owner)
            wait(lambda: visible_windows())
            wait(lambda: find('Resume'))
            find('Reset cycle…').queryAction().doAction(0)
            wait(lambda: find('Reset cycle')).queryAction().doAction(0)
            wait(lambda: find('Pause'))
            wait(lambda: find('29:59'), timeout=4)
            watcher_owner = Gio.bus_own_name_on_connection(connection, 'org.kde.StatusNotifierWatcher', Gio.BusNameOwnerFlags.NONE, None, None)
            wait(lambda: len(registered) > registration_count)
            wait(lambda: not visible_windows())
            wait(lambda: status_has('Running') and status_has('29:'))
            tray_click('Quit'); process.wait(timeout=8)
            assert process.returncode == 0
            print('PASS: single instance, tray host recovery, and tray quit', flush=True)
        finally:
            if process.poll() is None: process.terminate(); process.wait(timeout=5)
    text = Path('output/smoke.log').read_text()
    assert 'panicked' not in text and 'CRITICAL' not in text, text
wm.terminate(); wm.wait(timeout=5)
print('All desktop smoke checks passed.', flush=True)
