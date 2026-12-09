use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Album {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub artist_id: String,
    #[serde(default)]
    pub cover_art: String,
    #[serde(default)]
    pub song_count: u32,
    #[serde(default)]
    pub duration: u32,
    #[serde(default)]
    pub year: i32,
    #[serde(default)]
    pub genre: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Artist {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub album_count: u32,
    #[serde(default)]
    pub cover_art: String,
}

/// Réponse de `getArtistInfo2`. Seules les URL d'image sont utilisées.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArtistInfo {
    pub large_image_url: String,
    pub medium_image_url: String,
    pub small_image_url: String,
}

impl ArtistInfo {
    /// Grande, puis moyenne, puis petite : une seule image sert aux deux vues.
    pub fn image_url(&self) -> Option<&str> {
        [
            self.large_image_url.as_str(),
            self.medium_image_url.as_str(),
            self.small_image_url.as_str(),
        ]
        .into_iter()
        .find(|url| !url.is_empty())
    }
}

impl Artist {
    /// Clé de cache du portrait, distincte des pochettes d'albums.
    pub fn portrait_key(&self) -> String {
        format!("artist-{}", self.id)
    }
}

/// Deux initiales au plus, pour le repli sans image.
pub fn artist_initials(name: &str) -> String {
    let mut letters = String::new();
    for word in name.split_whitespace() {
        let Some(ch) = word.chars().next() else {
            continue;
        };
        for upper in ch.to_uppercase() {
            letters.push(upper);
        }
        if letters.chars().count() >= 2 {
            return letters.chars().take(2).collect();
        }
    }
    if letters.is_empty() {
        "#".into()
    } else {
        letters
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album_id: String,
    #[serde(default)]
    pub cover_art: String,
    #[serde(default)]
    pub track: u32,
    #[serde(default)]
    pub duration: u32,
    #[serde(default)]
    pub suffix: String,
    #[serde(default)]
    pub content_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub song_count: u32,
    #[serde(default)]
    pub duration: u32,
    #[serde(default)]
    pub cover_art: String,
    #[serde(default)]
    pub owner: String,
}

impl Playlist {
    /// Clé de cache : la pochette Subsonic, ou une mosaïque propre à la playlist.
    pub fn image_key(&self) -> String {
        if self.cover_art.is_empty() {
            format!("playlist-{}", self.id)
        } else {
            self.cover_art.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumDetail {
    pub album: Album,
    pub songs: Vec<Track>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistDetail {
    pub artist: Artist,
    pub albums: Vec<Album>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistDetail {
    pub playlist: Playlist,
    pub songs: Vec<Track>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    pub artists: Vec<Artist>,
    pub albums: Vec<Album>,
    pub songs: Vec<Track>,
}

impl Album {
    pub fn cover_id(&self) -> &str {
        if self.cover_art.is_empty() {
            &self.id
        } else {
            &self.cover_art
        }
    }
}

impl Track {
    pub fn cover_id(&self) -> &str {
        if !self.cover_art.is_empty() {
            &self.cover_art
        } else if !self.album_id.is_empty() {
            &self.album_id
        } else {
            ""
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_use_two_words_and_fall_back() {
        assert_eq!(artist_initials("Clara Lune"), "CL");
        assert_eq!(artist_initials("Orée"), "O");
        assert_eq!(artist_initials("  "), "#");
        assert_eq!(artist_initials("les rives du nord"), "LR");
    }

    #[test]
    fn artist_info_prefers_the_largest_url() {
        let info = ArtistInfo {
            large_image_url: String::new(),
            medium_image_url: "http://img/m.png".into(),
            small_image_url: "http://img/s.png".into(),
        };
        assert_eq!(info.image_url(), Some("http://img/m.png"));
        assert!(ArtistInfo::default().image_url().is_none());
    }
}
