use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::models::Track;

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
    /// `dark` ou `light`. Toute autre valeur revient au thème sombre.
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Identifiant de couleur d'accentuation (`violet`, `blue`, `cyan`, `emerald`, `amber`, `coral`, `pink`, `indigo`).
    #[serde(default = "default_accent")]
    pub accent: String,
    /// Si vrai, la couleur d'accentuation suit la pochette du morceau en cours.
    #[serde(default)]
    pub dynamic_accent: bool,
    /// Identifiants des playlists mises en favoris (stockage local).
    #[serde(default)]
    pub starred_playlists: Vec<String>,
    /// Égaliseur audio activé.
    #[serde(default)]
    pub eq_enabled: bool,
    /// Identifiant du preset EQ actif (`flat`, `bass`, `vocal`, `rock`, `electro`, `acoustic`, `jazz`, `night`, `custom`).
    #[serde(default = "default_eq_preset")]
    pub eq_preset: String,
    /// Gains des 10 bandes EQ en dB (-12.0 à +12.0).
    #[serde(default)]
    pub eq_bands: [f32; 10],
    /// Chemin du dossier musical local (vide si non configuré).
    #[serde(default)]
    pub local_music_dir: String,
    /// Favoris locaux persistés.
    #[serde(default)]
    pub local_starred_songs: Vec<String>,
    #[serde(default)]
    pub local_starred_albums: Vec<String>,
    #[serde(default)]
    pub local_starred_artists: Vec<String>,
    /// URL et utilisateur Jellyfin.
    #[serde(default)]
    pub jellyfin_url: String,
    #[serde(default)]
    pub jellyfin_user: String,
    #[serde(default)]
    pub jellyfin_insecure_tls: bool,
}

fn default_volume() -> f32 {
    0.85
}

fn default_view() -> String {
    "grid".into()
}

fn default_theme() -> String {
    "dark".into()
}

fn default_accent() -> String {
    "violet".into()
}

fn default_eq_preset() -> String {
    "flat".into()
}

pub fn theme_is_light(value: &str) -> bool {
    value.eq_ignore_ascii_case("light")
}

pub fn theme_label(light: bool) -> String {
    if light {
        "light".into()
    } else {
        "dark".into()
    }
}

pub struct AccentPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub dark_rgb: (u8, u8, u8),
    pub light_rgb: (u8, u8, u8),
}

pub const ACCENT_PRESETS: [AccentPreset; 8] = [
    AccentPreset {
        id: "violet",
        label: "Violet",
        dark_rgb: (139, 124, 255),
        light_rgb: (108, 92, 231),
    },
    AccentPreset {
        id: "blue",
        label: "Bleu",
        dark_rgb: (96, 165, 250),
        light_rgb: (37, 99, 235),
    },
    AccentPreset {
        id: "cyan",
        label: "Cyan",
        dark_rgb: (56, 189, 248),
        light_rgb: (8, 145, 178),
    },
    AccentPreset {
        id: "emerald",
        label: "Émeraude",
        dark_rgb: (52, 211, 153),
        light_rgb: (5, 150, 105),
    },
    AccentPreset {
        id: "amber",
        label: "Ambre",
        dark_rgb: (251, 191, 36),
        light_rgb: (217, 119, 6),
    },
    AccentPreset {
        id: "coral",
        label: "Corail",
        dark_rgb: (251, 113, 133),
        light_rgb: (225, 29, 72),
    },
    AccentPreset {
        id: "pink",
        label: "Rose",
        dark_rgb: (244, 114, 182),
        light_rgb: (219, 39, 119),
    },
    AccentPreset {
        id: "indigo",
        label: "Indigo",
        dark_rgb: (129, 140, 248),
        light_rgb: (79, 70, 229),
    },
];

pub fn accent_rgb(id: &str, light: bool) -> (u8, u8, u8) {
    let preset = ACCENT_PRESETS
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(id))
        .unwrap_or(&ACCENT_PRESETS[0]);
    if light {
        preset.light_rgb
    } else {
        preset.dark_rgb
    }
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
            theme: default_theme(),
            accent: default_accent(),
            dynamic_accent: false,
            starred_playlists: Vec::new(),
            eq_enabled: false,
            eq_preset: default_eq_preset(),
            eq_bands: [0.0; 10],
            local_music_dir: String::new(),
            local_starred_songs: Vec::new(),
            local_starred_albums: Vec::new(),
            local_starred_artists: Vec::new(),
            jellyfin_url: String::new(),
            jellyfin_user: String::new(),
            jellyfin_insecure_tls: false,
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

pub fn recent_tracks_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("recent_tracks.json"))
}

pub fn load_recent_tracks() -> Vec<Track> {
    recent_tracks_path()
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<Vec<Track>>(&text).ok())
        .unwrap_or_default()
}

pub fn save_recent_tracks(tracks: &[Track]) -> Result<(), Error> {
    let Some(path) = recent_tracks_path() else {
        return Ok(());
    };
    save_recent_tracks_file(&path, tracks)
}

pub fn save_recent_tracks_file(path: &Path, tracks: &[Track]) -> Result<(), Error> {
    if let Some(parent) = path.parent() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)
            .map_err(|_| Error::message("Impossible de créer le dossier de configuration."))?;
        let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
    }
    let text = serde_json::to_string(tracks)
        .map_err(|_| Error::message("Impossible de sérialiser l'historique."))?;
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|_| Error::message("Impossible d'écrire l'historique."))?;
    file.write_all(text.as_bytes())
        .map_err(|_| Error::message("Impossible d'écrire l'historique."))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|_| Error::message("Impossible de protéger l'historique."))?;
    Ok(())
}

/// Insère `track` en tête sans doublon et borne la liste à `limit` éléments.
pub fn record_recent_track(history: &mut Vec<Track>, track: Track, limit: usize) {
    history.retain(|t| t.id != track.id);
    history.insert(0, track);
    history.truncate(limit);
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
            theme: "light".into(),
            accent: "emerald".into(),
            dynamic_accent: true,
            starred_playlists: vec!["pl-1".into()],
            eq_enabled: true,
            eq_preset: "rock".into(),
            eq_bands: [4.5, 3.5, 2.0, 0.5, -1.0, -0.5, 1.5, 3.5, 4.5, 4.0],
            local_music_dir: "/tmp/music".into(),
            local_starred_songs: vec!["local:t:1".into()],
            local_starred_albums: vec!["local:a:1".into()],
            local_starred_artists: vec!["local:ar:1".into()],
            jellyfin_url: "http://localhost:8096".into(),
            jellyfin_user: "jf".into(),
            jellyfin_insecure_tls: false,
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
        assert!(!theme_is_light(&legacy.theme));
        assert_eq!(legacy.accent, "violet");
        assert!(!legacy.dynamic_accent);
        assert_eq!(accent_rgb("unknown", false), (139, 124, 255));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recent_tracks_deduplicates_and_persists() {
        let dir = std::env::temp_dir().join(format!("loop-rec-{}-{}", std::process::id(), line!()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("recent_tracks.json");
        let make = |id: &str| Track {
            id: id.into(),
            title: format!("Titre {id}"),
            album: "Album".into(),
            artist: "Artiste".into(),
            artist_id: String::new(),
            album_id: String::new(),
            cover_art: String::new(),
            track: 1,
            duration: 120,
            suffix: "mp3".into(),
            content_type: String::new(),
            year: 2024,
            genre: String::new(),
            genres: Vec::new(),
            bit_rate: 320,
            play_count: 0,
            starred: String::new(),
            disc_number: 1,
            artists: Vec::new(),
        };
        let mut history = Vec::new();
        record_recent_track(&mut history, make("1"), 2);
        record_recent_track(&mut history, make("2"), 2);
        record_recent_track(&mut history, make("1"), 2);
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].id, "1");
        assert_eq!(history[1].id, "2");
        record_recent_track(&mut history, make("3"), 2);
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].id, "3");

        save_recent_tracks_file(&path, &history).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let text = fs::read_to_string(&path).unwrap();
        let loaded: Vec<Track> = serde_json::from_str(&text).unwrap();
        assert_eq!(loaded, history);
        let _ = fs::remove_dir_all(&dir);
    }
}
