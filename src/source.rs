//! Façade unifiée combinant Navidrome (Subsonic) et la bibliothèque locale.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::client::SubsonicClient;
use crate::error::Error;
use crate::jellyfin::JellyfinClient;
use crate::local::{LocalLibrary, LocalStars};
use crate::models::{
    Album, AlbumDetail, Artist, ArtistDetail, Genre, Playlist, PlaylistDetail, SearchResult,
    StarredResult, Track,
};

#[derive(Clone)]
pub struct MusicSource {
    navidrome: Option<SubsonicClient>,
    jellyfin: Option<JellyfinClient>,
    local: Option<Arc<LocalLibrary>>,
}

impl MusicSource {
    pub fn new(
        navidrome: Option<SubsonicClient>,
        jellyfin: Option<JellyfinClient>,
        local: Option<Arc<LocalLibrary>>,
    ) -> Self {
        Self {
            navidrome,
            jellyfin,
            local,
        }
    }

    pub fn has_navidrome(&self) -> bool {
        self.navidrome.is_some()
    }

    pub fn has_jellyfin(&self) -> bool {
        self.jellyfin.is_some()
    }

    pub fn has_local(&self) -> bool {
        self.local.is_some()
    }

    pub fn base_url(&self) -> &str {
        self.navidrome
            .as_ref()
            .map(SubsonicClient::base_url)
            .or_else(|| self.jellyfin.as_ref().map(JellyfinClient::base_url))
            .unwrap_or("")
    }

    pub fn username(&self) -> &str {
        self.navidrome
            .as_ref()
            .map(SubsonicClient::username)
            .or_else(|| self.jellyfin.as_ref().map(JellyfinClient::username))
            .unwrap_or("Local")
    }

    pub fn local_stars_snapshot(&self) -> Option<LocalStars> {
        self.local.as_ref().map(|l| l.stars_snapshot())
    }

    pub fn album_list(&self, offset: u32, size: u32) -> Result<Vec<Album>, Error> {
        let mut all = Vec::new();
        if let Some(nav) = &self.navidrome {
            if let Ok(list) = nav.album_list(offset, size) {
                all.extend(list);
            }
        }
        if let Some(jf) = &self.jellyfin {
            if let Ok(list) = jf.album_list(offset, size) {
                all.extend(list);
            }
        }
        if offset == 0 {
            if let Some(loc) = &self.local {
                all.extend(loc.album_list(0, size));
            }
        }
        if all.is_empty() && self.navidrome.is_none() && self.jellyfin.is_none() && self.local.is_none() {
            return Err(Error::message("Aucune source musicale active."));
        }
        all.sort_by_key(|a| a.name.to_lowercase());
        Ok(all)
    }

    pub fn random_albums(&self, size: u32) -> Result<Vec<Album>, Error> {
        let mut out = Vec::new();
        if let Some(nav) = &self.navidrome {
            if let Ok(list) = nav.random_albums(size) {
                out.extend(list);
            }
        }
        if out.is_empty() {
            if let Some(jf) = &self.jellyfin {
                if let Ok(list) = jf.random_albums(size) {
                    out.extend(list);
                }
            }
        }
        if out.is_empty() {
            if let Some(loc) = &self.local {
                out.extend(loc.random_albums(size));
            }
        }
        Ok(out)
    }

    pub fn newest_albums(&self, size: u32) -> Result<Vec<Album>, Error> {
        let mut out = Vec::new();
        if let Some(nav) = &self.navidrome {
            if let Ok(list) = nav.newest_albums(size) {
                out.extend(list);
            }
        }
        if let Some(jf) = &self.jellyfin {
            if let Ok(list) = jf.newest_albums(size) {
                out.extend(list);
            }
        }
        if let Some(loc) = &self.local {
            out.extend(loc.newest_albums(size));
        }
        out.sort_by(|a, b| b.created.cmp(&a.created));
        out.truncate(size as usize);
        Ok(out)
    }

    pub fn recent_albums(&self, size: u32) -> Result<Vec<Album>, Error> {
        let mut out = Vec::new();
        if let Some(nav) = &self.navidrome {
            if let Ok(list) = nav.recent_albums(size) {
                out.extend(list);
            }
        }
        if out.is_empty() {
            if let Some(jf) = &self.jellyfin {
                if let Ok(list) = jf.recent_albums(size) {
                    out.extend(list);
                }
            }
        }
        if out.is_empty() {
            if let Some(loc) = &self.local {
                out.extend(loc.recent_albums(size));
            }
        }
        Ok(out)
    }

    pub fn artists(&self) -> Result<Vec<Artist>, Error> {
        let mut all = Vec::new();
        if let Some(nav) = &self.navidrome {
            if let Ok(list) = nav.artists() {
                all.extend(list);
            }
        }
        if let Some(jf) = &self.jellyfin {
            if let Ok(list) = jf.artists() {
                all.extend(list);
            }
        }
        if let Some(loc) = &self.local {
            all.extend(loc.artists());
        }
        if all.is_empty() && self.navidrome.is_none() && self.jellyfin.is_none() && self.local.is_none() {
            return Err(Error::message("Aucune source musicale active."));
        }
        Ok(all)
    }

    pub fn artist(&self, id: &str) -> Result<ArtistDetail, Error> {
        if id.starts_with("local:") {
            self.local
                .as_ref()
                .ok_or_else(|| Error::message("Source locale indisponible."))?
                .artist(id)
        } else if id.starts_with("jf:") {
            self.jellyfin
                .as_ref()
                .ok_or_else(|| Error::message("Jellyfin indisponible."))?
                .artist(id)
        } else {
            self.navidrome
                .as_ref()
                .ok_or_else(|| Error::message("Navidrome indisponible."))?
                .artist(id)
        }
    }

    pub fn album(&self, id: &str) -> Result<AlbumDetail, Error> {
        if id.starts_with("local:") {
            self.local
                .as_ref()
                .ok_or_else(|| Error::message("Source locale indisponible."))?
                .album(id)
        } else if id.starts_with("jf:") {
            self.jellyfin
                .as_ref()
                .ok_or_else(|| Error::message("Jellyfin indisponible."))?
                .album(id)
        } else {
            self.navidrome
                .as_ref()
                .ok_or_else(|| Error::message("Navidrome indisponible."))?
                .album(id)
        }
    }

    pub fn search(&self, query: &str) -> Result<SearchResult, Error> {
        let mut res = SearchResult {
            artists: Vec::new(),
            albums: Vec::new(),
            songs: Vec::new(),
        };
        if let Some(nav) = &self.navidrome {
            if let Ok(r) = nav.search(query) {
                res.artists.extend(r.artists);
                res.albums.extend(r.albums);
                res.songs.extend(r.songs);
            }
        }
        if let Some(jf) = &self.jellyfin {
            if let Ok(r) = jf.search(query) {
                res.artists.extend(r.artists);
                res.albums.extend(r.albums);
                res.songs.extend(r.songs);
            }
        }
        if let Some(loc) = &self.local {
            let r = loc.search(query);
            res.artists.extend(r.artists);
            res.albums.extend(r.albums);
            res.songs.extend(r.songs);
        }
        Ok(res)
    }

    pub fn playlists(&self) -> Result<Vec<Playlist>, Error> {
        let mut out = Vec::new();
        if let Some(nav) = &self.navidrome {
            if let Ok(list) = nav.playlists() {
                out.extend(list);
            }
        }
        if let Some(jf) = &self.jellyfin {
            if let Ok(list) = jf.playlists() {
                out.extend(list);
            }
        }
        if let Some(loc) = &self.local {
            out.extend(loc.playlists());
        }
        Ok(out)
    }

    pub fn playlist(&self, id: &str) -> Result<PlaylistDetail, Error> {
        if id.starts_with("local:") {
            self.local
                .as_ref()
                .ok_or_else(|| Error::message("Source locale indisponible."))?
                .playlist(id)
        } else if id.starts_with("jf:") {
            self.jellyfin
                .as_ref()
                .ok_or_else(|| Error::message("Jellyfin indisponible."))?
                .playlist(id)
        } else {
            self.navidrome
                .as_ref()
                .ok_or_else(|| Error::message("Navidrome indisponible."))?
                .playlist(id)
        }
    }

    pub fn genres(&self) -> Result<Vec<Genre>, Error> {
        let mut map: BTreeMap<String, Genre> = BTreeMap::new();
        if let Some(nav) = &self.navidrome {
            if let Ok(list) = nav.genres() {
                for g in list {
                    map.insert(g.value.to_lowercase(), g);
                }
            }
        }
        if let Some(jf) = &self.jellyfin {
            if let Ok(list) = jf.genres() {
                for g in list {
                    map.entry(g.value.to_lowercase())
                        .and_modify(|existing| {
                            existing.song_count += g.song_count;
                            existing.album_count += g.album_count;
                        })
                        .or_insert(g);
                }
            }
        }
        if let Some(loc) = &self.local {
            for g in loc.genres() {
                map.entry(g.value.to_lowercase())
                    .and_modify(|existing| {
                        existing.song_count += g.song_count;
                        existing.album_count += g.album_count;
                    })
                    .or_insert(g);
            }
        }
        Ok(map.into_values().collect())
    }

    pub fn all_songs_by_genre(&self, genre: &str) -> Result<Vec<Track>, Error> {
        let mut out = Vec::new();
        if let Some(nav) = &self.navidrome {
            if let Ok(list) = nav.all_songs_by_genre(genre) {
                out.extend(list);
            }
        }
        if let Some(jf) = &self.jellyfin {
            if let Ok(list) = jf.all_songs_by_genre(genre) {
                out.extend(list);
            }
        }
        if let Some(loc) = &self.local {
            out.extend(loc.all_songs_by_genre(genre));
        }
        Ok(out)
    }

    pub fn genre_mosaic(&self, genre: &str) -> Result<Vec<u8>, Error> {
        if let Some(nav) = &self.navidrome {
            if let Ok(bytes) = nav.genre_mosaic(genre) {
                return Ok(bytes);
            }
        }
        if let Some(jf) = &self.jellyfin {
            if let Ok(bytes) = jf.genre_mosaic(genre) {
                return Ok(bytes);
            }
        }
        if let Some(loc) = &self.local {
            return loc.genre_mosaic(genre);
        }
        Err(Error::message("Pochette indisponible."))
    }

    pub fn starred(&self) -> Result<StarredResult, Error> {
        let mut out = StarredResult::default();
        if let Some(nav) = &self.navidrome {
            if let Ok(s) = nav.starred() {
                out.artists.extend(s.artists);
                out.albums.extend(s.albums);
                out.songs.extend(s.songs);
            }
        }
        if let Some(jf) = &self.jellyfin {
            if let Ok(s) = jf.starred() {
                out.artists.extend(s.artists);
                out.albums.extend(s.albums);
                out.songs.extend(s.songs);
            }
        }
        if let Some(loc) = &self.local {
            let s = loc.starred();
            out.artists.extend(s.artists);
            out.albums.extend(s.albums);
            out.songs.extend(s.songs);
        }
        Ok(out)
    }

    pub fn star_song(&self, id: &str, starred: bool) -> Result<(), Error> {
        if id.starts_with("local:") {
            if let Some(loc) = &self.local {
                loc.star_song(id, starred);
            }
            Ok(())
        } else if id.starts_with("jf:") {
            if let Some(jf) = &self.jellyfin {
                jf.star_item(id, starred)
            } else {
                Ok(())
            }
        } else if let Some(nav) = &self.navidrome {
            nav.star_song(id, starred)
        } else {
            Ok(())
        }
    }

    pub fn star_album(&self, id: &str, starred: bool) -> Result<(), Error> {
        if id.starts_with("local:") {
            if let Some(loc) = &self.local {
                loc.star_album(id, starred);
            }
            Ok(())
        } else if id.starts_with("jf:") {
            if let Some(jf) = &self.jellyfin {
                jf.star_item(id, starred)
            } else {
                Ok(())
            }
        } else if let Some(nav) = &self.navidrome {
            nav.star_album(id, starred)
        } else {
            Ok(())
        }
    }

    pub fn star_artist(&self, id: &str, starred: bool) -> Result<(), Error> {
        if id.starts_with("local:") {
            if let Some(loc) = &self.local {
                loc.star_artist(id, starred);
            }
            Ok(())
        } else if id.starts_with("jf:") {
            if let Some(jf) = &self.jellyfin {
                jf.star_item(id, starred)
            } else {
                Ok(())
            }
        } else if let Some(nav) = &self.navidrome {
            nav.star_artist(id, starred)
        } else {
            Ok(())
        }
    }

    pub fn cover(&self, id: &str, size: u32) -> Result<Vec<u8>, Error> {
        if id.starts_with("local:") {
            self.local
                .as_ref()
                .ok_or_else(|| Error::message("Pochette indisponible."))?
                .cover(id, size)
        } else if id.starts_with("jf:") {
            self.jellyfin
                .as_ref()
                .ok_or_else(|| Error::message("Pochette indisponible."))?
                .cover(id, size)
        } else {
            self.navidrome
                .as_ref()
                .ok_or_else(|| Error::message("Pochette indisponible."))?
                .cover(id, size)
        }
    }

    pub fn artist_portrait(&self, artist: &Artist) -> Result<Vec<u8>, Error> {
        if artist.id.starts_with("local:") {
            self.local
                .as_ref()
                .ok_or_else(|| Error::message("Portrait indisponible."))?
                .artist_portrait(artist)
        } else if artist.id.starts_with("jf:") {
            self.jellyfin
                .as_ref()
                .ok_or_else(|| Error::message("Portrait indisponible."))?
                .cover(&artist.id, 480)
        } else {
            self.navidrome
                .as_ref()
                .ok_or_else(|| Error::message("Portrait indisponible."))?
                .artist_portrait(artist)
        }
    }

    pub fn playlist_cover(&self, playlist: &Playlist) -> Result<Vec<u8>, Error> {
        if playlist.id.starts_with("local:") {
            self.local
                .as_ref()
                .ok_or_else(|| Error::message("Pochette indisponible."))?
                .playlist_cover(playlist)
        } else if playlist.id.starts_with("jf:") {
            let jf = self
                .jellyfin
                .as_ref()
                .ok_or_else(|| Error::message("Pochette indisponible."))?;
            if !playlist.cover_art.is_empty() {
                jf.cover(&playlist.cover_art, 480)
            } else {
                jf.playlist_mosaic(&playlist.id)
            }
        } else {
            self.navidrome
                .as_ref()
                .ok_or_else(|| Error::message("Pochette indisponible."))?
                .playlist_cover(playlist)
        }
    }

    pub fn playlist_mosaic(&self, id: &str) -> Result<Vec<u8>, Error> {
        if id.starts_with("local:") {
            self.local
                .as_ref()
                .ok_or_else(|| Error::message("Pochette indisponible."))?
                .playlist_mosaic(id)
        } else if id.starts_with("jf:") {
            self.jellyfin
                .as_ref()
                .ok_or_else(|| Error::message("Pochette indisponible."))?
                .playlist_mosaic(id)
        } else {
            self.navidrome
                .as_ref()
                .ok_or_else(|| Error::message("Pochette indisponible."))?
                .playlist_mosaic(id)
        }
    }

    pub fn stream_url(&self, id: &str) -> String {
        if id.starts_with("local:") {
            self.local
                .as_ref()
                .map(|l| l.stream_url(id))
                .unwrap_or_default()
        } else if id.starts_with("jf:") {
            self.jellyfin
                .as_ref()
                .map(|j| j.stream_url(id))
                .unwrap_or_default()
        } else {
            self.navidrome
                .as_ref()
                .map(|n| n.stream_url(id))
                .unwrap_or_default()
        }
    }

    pub fn scrobble(&self, id: &str, submission: bool) -> Result<(), Error> {
        if id.starts_with("local:") || id.starts_with("jf:") {
            return Ok(());
        }
        if let Some(nav) = &self.navidrome {
            nav.scrobble(id, submission)
        } else {
            Ok(())
        }
    }
}
