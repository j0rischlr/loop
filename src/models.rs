use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    #[serde(default, deserialize_with = "string_list")]
    pub genres: Vec<String>,
    #[serde(default)]
    pub play_count: u64,
    #[serde(default)]
    pub created: String,
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub starred: String,
    #[serde(default, deserialize_with = "string_list")]
    pub record_labels: Vec<String>,
    #[serde(default, deserialize_with = "string_list")]
    pub release_types: Vec<String>,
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
    /// Présent seulement si le serveur l'envoie (extension Navidrome).
    #[serde(default)]
    pub song_count: Option<u32>,
    #[serde(default)]
    pub play_count: Option<u64>,
    #[serde(default)]
    pub starred: String,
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
    pub artist_id: String,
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
    #[serde(default)]
    pub year: i32,
    #[serde(default)]
    pub genre: String,
    #[serde(default, deserialize_with = "string_list")]
    pub genres: Vec<String>,
    #[serde(default)]
    pub bit_rate: u32,
    #[serde(default)]
    pub play_count: u64,
    #[serde(default)]
    pub starred: String,
    #[serde(default)]
    pub disc_number: u32,
    /// Artistes distincts (OpenSubsonic `artists`, ou une liste de noms).
    #[serde(default, deserialize_with = "string_list")]
    pub artists: Vec<String>,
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
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub public: Option<bool>,
    #[serde(default)]
    pub created: String,
    #[serde(default)]
    pub changed: String,
    #[serde(default)]
    pub play_count: u64,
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Genre {
    #[serde(alias = "name")]
    pub value: String,
    #[serde(default)]
    pub song_count: u32,
    #[serde(default)]
    pub album_count: u32,
}

impl Genre {
    pub fn image_key(&self) -> String {
        format!("genre-{}", self.value.to_lowercase())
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StarredResult {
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

    pub fn is_single(&self) -> bool {
        if !self.release_types.is_empty() {
            return self
                .release_types
                .iter()
                .any(|t| t.eq_ignore_ascii_case("single"));
        }
        self.song_count <= 1
    }

    pub fn all_genres(&self) -> Vec<&str> {
        let mut out = Vec::new();
        if !self.genre.trim().is_empty() {
            out.push(self.genre.trim());
        }
        for g in &self.genres {
            let g = g.trim();
            if !g.is_empty() && !out.iter().any(|e| e.eq_ignore_ascii_case(g)) {
                out.push(g);
            }
        }
        out
    }
}

fn string_list<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(names_from(value))
}

fn names_from(value: Value) -> Vec<String> {
    match value {
        Value::Array(items) => items
            .into_iter()
            .filter_map(|item| match item {
                Value::String(text) => Some(text),
                Value::Object(map) => map
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                _ => None,
            })
            .filter(|text| !text.is_empty())
            .collect(),
        Value::String(text) if !text.is_empty() => vec![text],
        _ => Vec::new(),
    }
}

impl Track {
    pub fn artists_label(&self) -> String {
        if self.artists.is_empty() {
            self.artist.clone()
        } else {
            self.artists.join(", ")
        }
    }

    pub fn cover_id(&self) -> &str {
        if !self.cover_art.is_empty() {
            &self.cover_art
        } else if !self.album_id.is_empty() {
            &self.album_id
        } else {
            ""
        }
    }

    pub fn all_genres(&self) -> Vec<&str> {
        let mut out = Vec::new();
        if !self.genre.trim().is_empty() {
            out.push(self.genre.trim());
        }
        for g in &self.genres {
            let g = g.trim();
            if !g.is_empty() && !out.iter().any(|e| e.eq_ignore_ascii_case(g)) {
                out.push(g);
            }
        }
        out
    }

    pub fn matches_artist(&self, artist_id: &str, artist_name: &str) -> bool {
        (!artist_id.is_empty() && self.artist_id == artist_id)
            || (!artist_name.is_empty() && self.artist.eq_ignore_ascii_case(artist_name))
            || (!artist_name.is_empty()
                && self
                    .artists
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(artist_name)))
    }
}

pub fn collect_artist_genres(albums: &[Album], tracks: &[Track]) -> Vec<String> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    let mut push = |raw: &str| {
        let g = raw.trim();
        if g.is_empty() {
            return;
        }
        if let Some((_, count)) = counts
            .iter_mut()
            .find(|(existing, _)| existing.eq_ignore_ascii_case(g))
        {
            *count += 1;
        } else {
            counts.push((g.to_string(), 1));
        }
    };
    for album in albums {
        for g in album.all_genres() {
            push(g);
        }
    }
    for track in tracks {
        for g in track.all_genres() {
            push(g);
        }
    }
    counts.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    counts.into_iter().map(|(g, _)| g).collect()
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
