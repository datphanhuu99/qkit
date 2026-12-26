use qkit::Settings;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub const APP_ID: &str = "io.github.qkit.QKit";
const SETTINGS: &str = "qkit/settings.json";
const LANGUAGE: &str = "qkit/language";

fn config_root() -> Result<PathBuf, String> {
    dirs::config_dir().ok_or_else(|| "Cannot locate your configuration directory".to_string())
}

pub fn load() -> Result<Settings, String> {
    load_from(&config_root()?)
}

fn load_from(root: &Path) -> Result<Settings, String> {
    let current = root.join(SETTINGS);
    let path = match current.try_exists() {
        Ok(false) => root.join("pomodoro/settings.json"),
        Ok(true) => current,
        Err(e) => return Err(format!("Cannot access {}: {e}", current.display())),
    };
    match fs::read(&path) {
        Ok(bytes) => {
            let settings: Settings = serde_json::from_slice(&bytes).map_err(|e| {
                format!(
                    "Cannot read {}: {e}. Defaults are in use; the file is preserved.",
                    path.display()
                )
            })?;
            settings.validate().map_err(str::to_string)?;
            Ok(settings)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(format!("Cannot read {}: {e}", path.display())),
    }
}
/// Saved UI language (`en` by default); read once at startup.
pub fn load_language() -> qkit::i18n::Lang {
    config_root()
        .ok()
        .and_then(|root| fs::read_to_string(root.join(LANGUAGE)).ok())
        .map_or(qkit::i18n::Lang::En, |code| qkit::i18n::Lang::from_code(&code))
}

pub fn save_language(lang: qkit::i18n::Lang) -> Result<(), String> {
    let path = config_root()?.join(LANGUAGE);
    atomic_write(&path, lang.code().as_bytes()).map_err(|e| format!("Cannot save language: {e}"))
}

fn atomic_write(path: &Path, contents: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing parent directory"))?;
    fs::create_dir_all(parent)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(contents)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|e| e.error)?;
    Ok(())
}
pub fn save(settings: &Settings) -> Result<(), String> {
    settings.validate().map_err(str::to_string)?;
    let root = config_root()?;
    let config = root.join(SETTINGS);
    let startup = root.join(format!("autostart/{APP_ID}.desktop"));
    let old_startup = match fs::read(&startup) {
        Ok(value) => Some(value),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("Cannot read login entry: {e}")),
    };
    if settings.launch_on_login {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        atomic_write(&startup, desktop_entry(&exe, true).as_bytes())
            .map_err(|e| format!("Cannot enable launch at login: {e}"))?;
    } else if old_startup.is_some() {
        fs::remove_file(&startup).map_err(|e| format!("Cannot disable launch at login: {e}"))?;
    }
    let bytes = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
    if let Err(error) = atomic_write(&config, &bytes) {
        let rollback = match old_startup {
            Some(bytes) => atomic_write(&startup, &bytes),
            None => match fs::remove_file(&startup) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
        };
        return Err(format!(
            "Cannot save settings: {error}{}",
            rollback
                .err()
                .map(|e| format!("; could not restore login entry: {e}"))
                .unwrap_or_default()
        ));
    }
    Ok(())
}
pub fn desktop_entry(exe: &Path, background: bool) -> String {
    let escaped = exe
        .to_string_lossy()
        .replace('\\', "\\\\\\\\")
        .replace('"', "\\\\\"")
        .replace('`', "\\\\`")
        .replace('$', "\\\\$")
        .replace('%', "%%");
    format!(
        "[Desktop Entry]\nType=Application\nName=QKit\nComment=Pomodoro timer and screenshot tools\nExec=\"{escaped}\"{}\nIcon={APP_ID}\nTerminal=false\nCategories=Utility;GTK;\nStartupNotify=true\n",
        if background { " --background" } else { "" }
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn existing_qkit_settings_take_priority_over_pomodoro() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let old = Settings {
            focus_minutes: 17,
            ..Settings::default()
        };
        atomic_write(
            &root.join("pomodoro/settings.json"),
            &serde_json::to_vec(&old).unwrap(),
        )
        .unwrap();
        assert_eq!(load_from(root).unwrap(), old);
        atomic_write(
            &root.join(SETTINGS),
            &serde_json::to_vec(&Settings::default()).unwrap(),
        )
        .unwrap();
        assert_eq!(load_from(root).unwrap(), Settings::default());
    }

    #[test]
    fn replacement_is_atomic_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        atomic_write(&path, b"old").unwrap();
        let value = Settings::default();
        atomic_write(&path, &serde_json::to_vec(&value).unwrap()).unwrap();
        assert_eq!(
            serde_json::from_slice::<Settings>(&fs::read(path).unwrap()).unwrap(),
            value
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
    #[test]
    fn desktop_exec_quotes_spaces_and_literal_percent() {
        let entry = desktop_entry(Path::new("/home/test user/100%/qkit"), true);
        assert!(entry.contains("Exec=\"/home/test user/100%%/qkit\" --background"));
    }
}
