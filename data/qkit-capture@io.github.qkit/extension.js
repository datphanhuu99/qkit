import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const binding = 'qkit-screenshot';
const media = 'org.gnome.settings-daemon.plugins.media-keys';
const list = 'custom-keybindings';
const path = '/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/qkit-screenshot/';

export default class QKitCapture extends Extension {
    enable() {
        this._settings = this.getSettings();
        this._media = new Gio.Settings({schema_id: media});
        this._shortcut = new Gio.Settings({schema_id: media + '.custom-keybinding', path});

        // Migrate shortcuts saved by the old opt-in dialog.
        const [previous] = this._settings.get_strv(binding);
        if (previous && !this._shortcut.get_string('binding')) {
            this._shortcut.set_string('name', 'QKit screenshot');
            this._shortcut.set_string('command', 'qkit --screenshot');
            this._shortcut.set_string('binding', previous);
        }

        this._settings.reset(binding);
        Main.wm.addKeybinding(binding, this._settings,
            Meta.KeyBindingFlags.IGNORE_AUTOREPEAT,
            Shell.ActionMode.NORMAL | Shell.ActionMode.OVERVIEW | Shell.ActionMode.POPUP,
            () => {
                const app = Gio.DesktopAppInfo.new('io.github.qkit.QKit.desktop');
                app?.launch_action('Screenshot', global.create_app_launch_context(0, -1));
            });

        this._listId = this._media.connect(`changed::${list}`, () => this._sync());
        this._bindingId = this._shortcut.connect('changed::binding', () => this._sync());
        this._sync();
    }

    _sync() {
        // QKit always saves a regular desktop shortcut. Keep its definition
        // intact, but let Shell alone handle the key while we are running.
        const paths = this._media.get_strv(list);
        if (paths.includes(path)) {
            // GNOME Settings releases its accelerator asynchronously. Registering
            // it in Shell immediately can leave the key unbound until edited.
            this._settings.reset(binding);
            if (!this._pending) {
                this._pending = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 300, () => {
                    this._pending = 0;
                    this._sync();
                    return GLib.SOURCE_REMOVE;
                });
            }
            this._media.set_strv(list, paths.filter(p => p !== path));
            return;
        }
        if (this._pending)
            return;
        const key = this._shortcut.get_string('binding');
        this._settings.set_strv(binding, key ? [key] : []);
    }

    disable() {
        this._media.disconnect(this._listId);
        this._shortcut.disconnect(this._bindingId);
        if (this._pending) {
            GLib.Source.remove(this._pending);
            this._pending = 0;
        }
        Main.wm.removeKeybinding(binding);
        this._settings.reset(binding);
        const paths = this._media.get_strv(list);
        if (this._shortcut.get_string('binding') && !paths.includes(path))
            this._media.set_strv(list, [...paths, path]);
        this._shortcut = null;
        this._media = null;
        this._settings = null;
    }
}
