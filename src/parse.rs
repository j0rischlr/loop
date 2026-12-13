use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;

use crate::error::{french_api_error, Error};
use crate::models::{
    Album, AlbumDetail, Artist, ArtistDetail, ArtistInfo, Genre, Playlist, PlaylistDetail,
    SearchResult, StarredResult, Track,
};

pub fn envelope(body: &str) -> Result<Value, Error> {
    let value: Value = serde_json::from_str(body).map_err(|_| Error::parse())?;
    let inner = value
        .get("subsonic-response")
        .cloned()
        .ok_or_else(Error::parse)?;
    let status = inner.get("status").and_then(Value::as_str).unwrap_or("");
    if status != "ok" {
        let code = inner
            .pointer("/error/code")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let message = inner
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("");
        return Err(Error::message(french_api_error(code, message)));
    }
    Ok(inner)
}

fn one_or_many<T: DeserializeOwned>(value: Option<&Value>) -> Result<Vec<T>, Error> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| T::deserialize(item).map_err(|_| Error::parse()))
            .collect(),
        Some(other) => Ok(vec![T::deserialize(other).map_err(|_| Error::parse())?]),
    }
}

pub fn albums_from_list(body: &str) -> Result<Vec<Album>, Error> {
    albums_from_value(&envelope(body)?)
}

pub fn albums_from_value(inner: &Value) -> Result<Vec<Album>, Error> {
    one_or_many(inner.pointer("/albumList2/album"))
}

pub fn artists_from_indexes(body: &str) -> Result<Vec<Artist>, Error> {
    artists_from_value(&envelope(body)?)
}

pub fn artists_from_value(inner: &Value) -> Result<Vec<Artist>, Error> {
    let mut artists = Vec::new();
    let Some(indexes) = inner.pointer("/artists/index").and_then(Value::as_array) else {
        return Ok(artists);
    };
    for index in indexes {
        artists.extend(one_or_many(index.get("artist"))?);
    }
    Ok(artists)
}

pub fn album_detail(body: &str) -> Result<AlbumDetail, Error> {
    album_detail_value(&envelope(body)?)
}

pub fn album_detail_value(inner: &Value) -> Result<AlbumDetail, Error> {
    let album_value = inner.get("album").ok_or_else(Error::parse)?;
    let album = Album::deserialize(album_value).map_err(|_| Error::parse())?;
    let songs = one_or_many(album_value.get("song"))?;
    Ok(AlbumDetail { album, songs })
}

pub fn artist_detail(body: &str) -> Result<ArtistDetail, Error> {
    artist_detail_value(&envelope(body)?)
}

pub fn artist_detail_value(inner: &Value) -> Result<ArtistDetail, Error> {
    let artist_value = inner.get("artist").ok_or_else(Error::parse)?;
    let artist = Artist::deserialize(artist_value).map_err(|_| Error::parse())?;
    let albums = one_or_many(artist_value.get("album"))?;
    Ok(ArtistDetail { artist, albums })
}

pub fn search_result(body: &str) -> Result<SearchResult, Error> {
    search_value(&envelope(body)?)
}

pub fn search_value(inner: &Value) -> Result<SearchResult, Error> {
    let root = inner.get("searchResult3");
    Ok(SearchResult {
        artists: one_or_many(root.and_then(|v| v.get("artist")))?,
        albums: one_or_many(root.and_then(|v| v.get("album")))?,
        songs: one_or_many(root.and_then(|v| v.get("song")))?,
    })
}

pub fn playlists(body: &str) -> Result<Vec<Playlist>, Error> {
    playlists_value(&envelope(body)?)
}

pub fn playlists_value(inner: &Value) -> Result<Vec<Playlist>, Error> {
    one_or_many(inner.pointer("/playlists/playlist"))
}

pub fn genres_value(inner: &Value) -> Result<Vec<Genre>, Error> {
    let mut items: Vec<Genre> = one_or_many(inner.pointer("/genres/genre"))?;
    items.retain(|g| !g.value.trim().is_empty());
    Ok(items)
}

pub fn songs_by_genre_value(inner: &Value) -> Result<Vec<Track>, Error> {
    one_or_many(inner.pointer("/songsByGenre/song"))
}

pub fn starred_value(inner: &Value) -> Result<StarredResult, Error> {
    let root = inner.get("starred2");
    Ok(StarredResult {
        artists: one_or_many(root.and_then(|v| v.get("artist")))?,
        albums: one_or_many(root.and_then(|v| v.get("album")))?,
        songs: one_or_many(root.and_then(|v| v.get("song")))?,
    })
}

pub fn playlist_detail(body: &str) -> Result<PlaylistDetail, Error> {
    playlist_detail_value(&envelope(body)?)
}

pub fn playlist_detail_value(inner: &Value) -> Result<PlaylistDetail, Error> {
    let value = inner.get("playlist").ok_or_else(Error::parse)?;
    let playlist = Playlist::deserialize(value).map_err(|_| Error::parse())?;
    let songs = one_or_many(value.get("entry"))?;
    Ok(PlaylistDetail { playlist, songs })
}

pub fn ping(body: &str) -> Result<(), Error> {
    envelope(body).map(|_| ())
}

pub fn artist_info(body: &str) -> Result<ArtistInfo, Error> {
    artist_info_value(&envelope(body)?)
}

pub fn artist_info_value(inner: &Value) -> Result<ArtistInfo, Error> {
    let info = inner.get("artistInfo2").ok_or_else(Error::parse)?;
    let text = |key: &str| {
        info.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    Ok(ArtistInfo {
        large_image_url: text("largeImageUrl"),
        medium_image_url: text("mediumImageUrl"),
        small_image_url: text("smallImageUrl"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_album_list_fixture() {
        let body = include_str!("../tests/fixtures/album_list.json");
        let albums = albums_from_list(body).unwrap();
        assert_eq!(albums.len(), 2);
        assert_eq!(albums[0].name, "Nuit claire");
        assert_eq!(albums[0].artist, "Clara Lune");
        assert_eq!(albums[0].year, 2024);
        assert_eq!(albums[0].song_count, 5);
        assert_eq!(albums[1].id, "al-2");
    }

    #[test]
    fn parses_single_album_object_as_list() {
        let body = r#"{
            "subsonic-response": {
                "status": "ok",
                "version": "1.16.1",
                "albumList2": {
                    "album": { "id": "solo", "name": "Seul", "artist": "Mina Sol", "songCount": 1 }
                }
            }
        }"#;
        let albums = albums_from_list(body).unwrap();
        assert_eq!(albums.len(), 1);
        assert_eq!(albums[0].id, "solo");
    }

    #[test]
    fn parses_artists_with_mixed_shapes() {
        let body = include_str!("../tests/fixtures/artists.json");
        let artists = artists_from_indexes(body).unwrap();
        assert_eq!(artists.len(), 3);
        assert_eq!(artists[0].name, "Clara Lune");
        assert_eq!(artists[1].name, "Les Rives");
        assert_eq!(artists[2].album_count, 1);
    }

    #[test]
    fn parses_search_and_playlist_entry_object() {
        let search = search_result(include_str!("../tests/fixtures/search.json")).unwrap();
        assert!(search.artists.is_empty());
        assert_eq!(search.albums.len(), 1);
        assert_eq!(search.songs[0].title, "Premier rayon");
        assert_eq!(search.songs[0].suffix, "flac");

        let playlist = playlist_detail(include_str!("../tests/fixtures/playlist.json")).unwrap();
        assert_eq!(playlist.playlist.name, "Soirée calme");
        assert_eq!(playlist.songs.len(), 1);
        assert_eq!(playlist.songs[0].id, "tr-1");
    }

    #[test]
    fn failed_status_is_french() {
        let body = r#"{"subsonic-response":{"status":"failed","version":"1.16.1","error":{"code":40,"message":"Wrong username or password"}}}"#;
        let err = ping(body).unwrap_err();
        assert_eq!(err.to_string(), "Identifiant ou mot de passe incorrect.");
    }

    #[test]
    fn parses_artist_info_image_urls() {
        let body = r#"{
            "subsonic-response": {
                "status": "ok",
                "version": "1.16.1",
                "artistInfo2": {
                    "biography": "…",
                    "largeImageUrl": "http://img/large.png",
                    "smallImageUrl": "http://img/small.png"
                }
            }
        }"#;
        let info = artist_info(body).unwrap();
        assert_eq!(info.image_url(), Some("http://img/large.png"));
        assert!(info.medium_image_url.is_empty());
    }

    #[test]
    fn empty_list_and_null_are_empty() {
        let body = r#"{"subsonic-response":{"status":"ok","version":"1.16.1","albumList2":{"album":null}}}"#;
        assert!(albums_from_list(body).unwrap().is_empty());
    }
}
