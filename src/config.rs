use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    pub oauth_token: Option<String>,
    pub refresh_token: Option<String>,
    pub client_id: Option<String>,
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: crate::queue::Repeat,
    pub autostation: bool,
    /// Крестик главного окна прячет его в трей (иначе — выход).
    pub close_to_tray: bool,
    pub mini_pos: Option<(i32, i32)>,
    pub theme: Theme,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            oauth_token: None,
            refresh_token: None,
            client_id: None,
            volume: 0.7,
            shuffle: false,
            repeat: crate::queue::Repeat::Off,
            autostation: true,
            close_to_tray: true,
            mini_pos: None,
            theme: Theme::System,
        }
    }
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("oauth_token", &self.oauth_token.as_ref().map(|_| "***"))
            .field("refresh_token", &self.refresh_token.as_ref().map(|_| "***"))
            .field("client_id", &self.client_id)
            .field("volume", &self.volume)
            .field("shuffle", &self.shuffle)
            .field("repeat", &self.repeat)
            .field("autostation", &self.autostation)
            .finish()
    }
}

/// Прочитать-изменить-записать конфиг под общим замком: продление токена (рабочий поток) и настройки
/// (UI) пишут один файл, без замка одно изменение могло затереть другое (например, новый refresh-токен).
pub fn update_at(path: &Path, f: impl FnOnce(&mut Config)) {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut c = Config::load_from(path);
    f(&mut c);
    let _ = c.save_to(path);
}

pub fn update(f: impl FnOnce(&mut Config)) {
    update_at(&config_path(), f)
}

/// Сначала во временный файл, потом rename: упадём посередине — старый файл цел.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

fn appdata() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// `%APPDATA%\Sound` — конфиг, история, очередь скробблов. `SOUND_CONFIG_DIR` — своя папка (тесты, второй профиль).
pub fn config_dir() -> PathBuf {
    std::env::var_os("SOUND_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| appdata().join("Sound"))
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

impl Config {
    pub fn load_from(path: &Path) -> Config {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Конфиг из нового места; при первом запуске после переименования — переносит старый `sc-lite`.
    pub fn load_migrating() -> Config {
        Self::load_migrating_from(&config_path(), &appdata().join("sc-lite").join("config.json"))
    }

    pub fn load_migrating_from(new: &Path, old: &Path) -> Config {
        if new.exists() || !old.exists() {
            return Config::load_from(new);
        }
        let c = Config::load_from(old);
        let _ = c.save_to(new);
        c
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        write_atomic(path, serde_json::to_string_pretty(self)?.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_and_missing_file() {
        let dir = std::env::temp_dir().join("sc-lite-test-cfg");
        let p = dir.join("config.json");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(Config::load_from(&p).volume, 0.7);
        let c = Config {
            oauth_token: Some("2-123-abc".into()),
            volume: 0.3,
            ..Default::default()
        };
        c.save_to(&p).unwrap();
        assert_eq!(Config::load_from(&p).oauth_token.as_deref(), Some("2-123-abc"));
        assert_eq!(Config::load_from(&p).volume, 0.3);
    }

    #[test]
    fn broken_file_gives_default() {
        let dir = std::env::temp_dir().join("sc-lite-test-cfg-broken");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.json");
        std::fs::write(&p, "{not json").unwrap();
        assert_eq!(Config::load_from(&p).volume, 0.7);
    }

    #[test]
    fn debug_hides_token() {
        let c = Config {
            oauth_token: Some("2-123-secret".into()),
            ..Default::default()
        };
        assert!(!format!("{c:?}").contains("secret"));
    }

    #[test]
    fn old_config_without_refresh_token_keeps_token() {
        let dir = std::env::temp_dir().join("sc-lite-test-cfg-old");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.json");
        std::fs::write(&p, r#"{"oauth_token":"2-1-x","client_id":null,"volume":0.5}"#).unwrap();
        let c = Config::load_from(&p);
        assert_eq!(c.oauth_token.as_deref(), Some("2-1-x"));
        assert!(c.refresh_token.is_none());
    }

    #[test]
    fn debug_hides_refresh_token() {
        let c = Config {
            refresh_token: Some("rt-secret".into()),
            ..Default::default()
        };
        assert!(!format!("{c:?}").contains("secret"));
    }

    #[test]
    fn atomic_save_leaves_no_tmp() {
        let dir = std::env::temp_dir().join("sound-test-cfg-atomic");
        let _ = std::fs::remove_dir_all(&dir);
        let p = dir.join("config.json");
        Config {
            volume: 0.4,
            ..Default::default()
        }
        .save_to(&p)
        .unwrap();
        Config {
            volume: 0.5,
            ..Default::default()
        }
        .save_to(&p)
        .unwrap();
        assert!(!dir.join("config.json.tmp").exists());
        assert_eq!(Config::load_from(&p).volume, 0.5);
    }

    #[test]
    fn config_migrates_from_sc_lite_dir() {
        let dir = std::env::temp_dir().join("sound-test-migrate");
        let _ = std::fs::remove_dir_all(&dir);
        let old = dir.join("sc-lite").join("config.json");
        let new = dir.join("Sound").join("config.json");
        Config {
            oauth_token: Some("t".into()),
            ..Default::default()
        }
        .save_to(&old)
        .unwrap();
        assert_eq!(Config::load_migrating_from(&new, &old).oauth_token.as_deref(), Some("t"));
        assert!(new.exists());
        // новый уже есть — старый не трогаем и не читаем
        Config {
            oauth_token: Some("new".into()),
            ..Default::default()
        }
        .save_to(&new)
        .unwrap();
        assert_eq!(Config::load_migrating_from(&new, &old).oauth_token.as_deref(), Some("new"));
    }

    #[test]
    fn playback_modes_default_and_roundtrip() {
        let c = Config::default();
        assert!(!c.shuffle && c.autostation && c.repeat == crate::queue::Repeat::Off);
        let dir = std::env::temp_dir().join("sound-test-modes");
        let p = dir.join("config.json");
        Config {
            shuffle: true,
            repeat: crate::queue::Repeat::One,
            ..Default::default()
        }
        .save_to(&p)
        .unwrap();
        let back = Config::load_from(&p);
        assert!(back.shuffle && back.repeat == crate::queue::Repeat::One);
    }

    #[test]
    fn tray_and_mini_settings_roundtrip() {
        assert!(Config::default().close_to_tray);
        let dir = std::env::temp_dir().join("sound-test-mini");
        let p = dir.join("config.json");
        Config {
            close_to_tray: false,
            mini_pos: Some((-5, 300)),
            ..Default::default()
        }
        .save_to(&p)
        .unwrap();
        let back = Config::load_from(&p);
        assert!(!back.close_to_tray);
        assert_eq!(back.mini_pos, Some((-5, 300)));
    }

    #[test]
    fn config_defaults_for_new_fields() {
        let c = Config::default();
        assert_eq!(c.theme, Theme::System);
    }

    #[test]
    fn old_config_loads_with_new_fields() {
        let dir = std::env::temp_dir().join("sound-test-cfg-v1");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.json");
        std::fs::write(&p, r#"{"oauth_token":"t","volume":0.4,"shuffle":true}"#).unwrap();
        let c = Config::load_from(&p);
        assert_eq!(c.oauth_token.as_deref(), Some("t"));
        assert!(c.shuffle && c.theme == Theme::System);
    }

    #[test]
    fn concurrent_updates_are_not_lost() {
        let dir = std::env::temp_dir().join("sound-test-cfg-race");
        let _ = std::fs::remove_dir_all(&dir);
        let p = dir.join("config.json");
        Config {
            volume: 0.0,
            ..Default::default()
        }
        .save_to(&p)
        .unwrap();
        let threads: Vec<_> = (0..20)
            .map(|_| {
                let p = p.clone();
                std::thread::spawn(move || update_at(&p, |c| c.volume += 1.0))
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(Config::load_from(&p).volume, 20.0);
    }
}
