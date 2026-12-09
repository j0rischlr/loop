use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Error;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Config {
    #[serde(default)]
    pub server_url: String,
    #[serde(default)]
    pub username: String,
    #[serde(default = "default_volume")]
    pub volume: f32,
    #[serde(default)]
    pub insecure_tls: bool,
    /// `grid` (pochettes) ou `list`. Toute autre valeur revient à la grille.
    #[serde(default = "default_view")]
    pub artist_view: String,
    /// Même convention que `artist_view`, pour la page Playlists.
    #[serde(default = "default_view")]
    pub playlist_view: String,
}

fn default_volume() -> f32 {
    0.85
}

fn default_view() -> String {
    "grid".into()
}

pub fn view_is_grid(value: &str) -> bool {
    !value.eq_ignore_ascii_case("list")
}

pub fn view_label(grid: bool) -> String {
    if grid {
        "grid".into()
    } else {
        "list".into()
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            server_url: String::new(),
            username: String::new(),
            volume: default_volume(),
            insecure_tls: false,
            artist_view: default_view(),
            playlist_view: default_view(),
        }
    }
}

pub fn config_dir() -> Option<PathBuf> {
    base_dir("XDG_CONFIG_HOME", ".config").map(|path| path.join("loop"))
}

pub fn cache_dir() -> Option<PathBuf> {
    base_dir("XDG_CACHE_HOME", ".cache").map(|path| path.join("loop"))
}

fn base_dir(xdg: &str, fallback: &str) -> Option<PathBuf> {
    if let Some(value) = std::env::var_os(xdg) {
        if !value.is_empty() {
            return Some(PathBuf::from(value));
        }
    }
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join(fallback))
}

pub fn config_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("config.toml"))
}

pub fn load_config() -> Config {
    config_path()
        .and_then(|path| load_config_file(&path).ok())
        .unwrap_or_default()
}

pub fn load_config_file(path: &Path) -> Result<Config, Error> {
    let text = fs::read_to_string(path).map_err(|_| Error::message("Configuration illisible."))?;
    toml::from_str(&text).map_err(|_| Error::message("Configuration illisible."))
}

pub fn save_config(config: &Config) -> Result<(), Error> {
    let Some(path) = config_path() else {
        return Err(Error::message(
            "Impossible de déterminer le dossier de configuration.",
        ));
    };
    save_config_file(&path, config)
}

/// Écrit la configuration en mode 0600. Le mot de passe n'a pas sa place ici.
pub fn save_config_file(path: &Path, config: &Config) -> Result<(), Error> {
    if let Some(parent) = path.parent() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)
            .map_err(|_| Error::message("Impossible de créer le dossier de configuration."))?;
        let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
    }
    let text = toml::to_string_pretty(config)
        .map_err(|_| Error::message("Impossible de sérialiser la configuration."))?;
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|_| Error::message("Impossible d'écrire la configuration."))?;
    file.write_all(text.as_bytes())
        .map_err(|_| Error::message("Impossible d'écrire la configuration."))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|_| Error::message("Impossible de protéger la configuration."))?;
    Ok(())
}

pub fn ensure_cache_dir() -> Result<PathBuf, Error> {
    let Some(dir) = cache_dir() else {
        return Err(Error::message(
            "Impossible de déterminer le dossier de cache.",
        ));
    };
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(|_| Error::message("Impossible de créer le cache."))?;
    let covers = dir.join("covers");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&covers)
        .map_err(|_| Error::message("Impossible de créer le cache des pochettes."))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn config_file_is_private_and_has_no_secret() {
        let dir = std::env::temp_dir().join(format!("loop-cfg-{}-{}", std::process::id(), line!()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("loop").join("config.toml");
        let config = Config {
            server_url: "http://localhost:4533".into(),
            username: "demo".into(),
            volume: 0.4,
            insecure_tls: true,
            artist_view: "list".into(),
            playlist_view: "list".into(),
        };
        save_config_file(&path, &config).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let parent_mode = fs::metadata(path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(parent_mode, 0o700);
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.to_lowercase().contains("password"));
        assert!(!text.contains("sesame"));
        assert!(text.contains("insecure_tls"));
        assert!(text.contains("artist_view"));
        assert!(text.contains("playlist_view"));
        let loaded = load_config_file(&path).unwrap();
        assert_eq!(loaded, config);
        assert!(!view_is_grid(&loaded.artist_view));
        assert!(!view_is_grid(&loaded.playlist_view));
        let legacy = toml::from_str::<Config>(
            "server_url = \"http://x\"\nusername = \"a\"\nvolume = 0.5\ninsecure_tls = false\n",
        )
        .unwrap();
        assert!(view_is_grid(&legacy.artist_view));
        assert!(view_is_grid(&legacy.playlist_view));
        let _ = fs::remove_dir_all(&dir);
    }
}
