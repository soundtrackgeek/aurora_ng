//! Read-only access to Music Library's catalog, the same SQLite database Aurora reads.

use rusqlite::{Connection, InterruptHandle, OpenFlags, functions::FunctionFlags};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone)]
pub struct Album {
    pub id: String,
    pub title: String,
    /// The original year, not the release year of a reissue.
    pub year: Option<i64>,
    pub publisher: Option<String>,
    pub genre: Option<String>,
    pub total_tracks: Option<i64>,
    /// How many of the album's tracks have a rating.
    pub rated_tracks: Option<i64>,
    pub total_seconds: Option<i64>,
    /// 0–100, like track ratings: the explicit album rating, or the mean of
    /// the tracks once every one is rated.
    pub rating: Option<i64>,
    /// Music Library's Album Score: an open-ended ranking number, not stars.
    pub score: Option<f64>,
    /// The album's place by Album Score among its year's fully rated albums
    /// in the same genre pool; see [`assign_ranks`].
    pub rank: Option<u32>,
    /// The album's place by Album Score among its artist's fully rated albums
    /// in the same genre pool, shown on the cover once at least one track is rated; see [`assign_ranks`].
    pub artist_rank: Option<u32>,
    /// How many of the album's tracks are marked Love.
    pub loved_tracks: Option<i64>,
    /// The album's image in the covers folder, from Music Library's `album_covers`.
    pub cover: Option<PathBuf>,
    /// Best album chart positions: Billboard, Official UK, VG Lista.
    pub charts: Vec<ChartPeak>,
    /// The album's most common sound descriptor, from Aurora; filled in by a
    /// `group:sound` search.
    pub sound: Option<u8>,
    /// How well the album fits the search's `vibe:`; filled in by a
    /// `sort:vibe` search.
    pub vibe: Option<i64>,
    /// Top-billed TMDB credit or book-adaptation label; filled in by
    /// `group:actor`, `group:director`, `group:writer`, `group:screenplay`,
    /// `group:creator`, or `group:book`.
    pub credit_group: Option<String>,
    /// Order added to the library: Aurora's `album_additions.added_at_ms`,
    /// falling back to the album's highest track id. Filled in by
    /// `sort:added..` and `sort:..added`.
    pub added: Option<i64>,
}

impl Album {
    /// Whether everything shown from the album's tags, and its cover, is the
    /// same. Ratings, scores, ranks and charts are left out.
    fn same_tags(&self, other: &Album) -> bool {
        self.id == other.id
            && self.title == other.title
            && self.year == other.year
            && self.publisher == other.publisher
            && self.genre == other.genre
            && self.cover == other.cover
    }

    /// Takes over what [`same_tags`](Self::same_tags) leaves out.
    pub fn copy_metrics(&mut self, fresh: &Album) {
        self.total_tracks = fresh.total_tracks;
        self.rated_tracks = fresh.rated_tracks;
        self.total_seconds = fresh.total_seconds;
        self.rating = fresh.rating;
        self.score = fresh.score;
        self.rank = fresh.rank;
        self.artist_rank = fresh.artist_rank;
        self.loved_tracks = fresh.loved_tracks;
        self.charts.clone_from(&fresh.charts);
    }

    /// Takes over what searches filled in, which the catalog does not have.
    pub fn copy_search_values(&mut self, old: &Album) {
        self.sound = old.sound;
        self.vibe = old.vibe;
        self.credit_group.clone_from(&old.credit_group);
        self.added = old.added;
    }
}

/// Whether two readings of the catalog have the same artists and albums with
/// the same tags, in the same order.
pub fn same_tags(old: &[Artist], new: &[Artist]) -> bool {
    old.len() == new.len()
        && old.iter().zip(new).all(|(old, new)| {
            old.name == new.name
                && old.flag == new.flag
                && old.country == new.country
                && old.albums.len() == new.albums.len()
                && old
                    .albums
                    .iter()
                    .zip(&new.albums)
                    .all(|(old, new)| old.same_tags(new))
        })
}

/// The charts Music Library matches the library against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chart {
    /// Billboard's annual list.
    Billboard,
    /// The best week on the Billboard Hot 100 (see `hot_100`).
    Hot100,
    OfficialUk,
    VgLista,
    TiISkuddet,
    Norsktoppen,
}

impl Chart {
    /// Track charts, in the order Aurora shows them.
    const SINGLES: [Chart; 5] = [
        Chart::Hot100,
        Chart::OfficialUk,
        Chart::VgLista,
        Chart::TiISkuddet,
        Chart::Norsktoppen,
    ];
    /// Album charts, in the order Aurora shows them.
    const ALBUMS: [Chart; 3] = [Chart::Billboard, Chart::OfficialUk, Chart::VgLista];

    /// "HOT", as Aurora labels a track's chart.
    pub fn short_label(self) -> &'static str {
        match self {
            Chart::Billboard => "BB",
            Chart::Hot100 => "HOT",
            Chart::OfficialUk => "UK",
            Chart::VgLista => "VG",
            Chart::TiISkuddet => "TI",
            Chart::Norsktoppen => "NT",
        }
    }

    /// The flag Aurora shows for an album chart.
    pub fn flag(self) -> &'static str {
        match self {
            Chart::Billboard | Chart::Hot100 => "flags/us.svg",
            Chart::OfficialUk => "flags/gb.svg",
            Chart::VgLista | Chart::TiISkuddet | Chart::Norsktoppen => "flags/no.svg",
        }
    }
}

/// An album's or track's best position on one chart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChartPeak {
    pub chart: Chart,
    pub rank: i64,
}

/// The ranks Music Library stored, one column per chart, without the charts
/// the album or track never reached.
fn chart_peaks(charts: &[Chart], ranks: &[Option<i64>]) -> Vec<ChartPeak> {
    charts
        .iter()
        .zip(ranks)
        .filter_map(|(&chart, &rank)| {
            rank.filter(|&rank| rank > 0)
                .map(|rank| ChartPeak { chart, rank })
        })
        .collect()
}

#[derive(Clone)]
pub struct Artist {
    pub name: String,
    /// Lowercase name, used for sorting and type-to-find.
    pub sort_key: String,
    /// The flag of the country MusicBrainz says the artist is from, like
    /// "flags/gb.svg".
    pub flag: Option<String>,
    /// The name of that country, like "United Kingdom".
    pub country: Option<String>,
    pub albums: Vec<Album>,
}

#[derive(Clone)]
pub struct Track {
    pub id: i64,
    pub album_id: String,
    pub title: String,
    pub artist: String,
    pub disc: Option<i64>,
    pub number: Option<i64>,
    pub duration_seconds: Option<i64>,
    /// 0–100: 20 per star, so 70 is three and a half stars.
    pub rating: Option<i64>,
    pub loved: bool,
    pub path: PathBuf,
    /// Best single chart positions: Billboard, Official UK, VG Lista, Ti i
    /// Skuddet, Norsktoppen.
    pub charts: Vec<ChartPeak>,
    /// Released as an official single, as MusicBrainz confirms it.
    pub single: bool,
    /// 1, 2 or 3 for the album's most-listened tracks on Last.fm, shown
    /// with a flame. Filled in after loading.
    pub popular: Option<u8>,
}

impl Track {
    /// "7" for single-disc albums, "2-07" when the album has several discs.
    pub fn position_label(&self, multi_disc: bool) -> String {
        match (self.disc, self.number) {
            (Some(disc), Some(number)) if multi_disc => format!("{disc}-{number:02}"),
            (_, Some(number)) => number.to_string(),
            _ => String::new(),
        }
    }
}

/// Finds a track of an album read again: by file, or by its place on the
/// album when the file was renamed or moved.
pub fn same_track<'a>(fresh: &'a [Track], old: &Track) -> Option<&'a Track> {
    fresh
        .iter()
        .find(|track| track.path == old.path)
        .or_else(|| {
            old.number?;
            fresh
                .iter()
                .find(|track| (track.disc, track.number) == (old.disc, old.number))
        })
}

/// `%APPDATA%\com.local.musiclibrary\music-library.sqlite3`, unless
/// `AURORA_NG_CATALOG` points somewhere else.
pub fn catalog_path() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("AURORA_NG_CATALOG") {
        return Ok(PathBuf::from(path));
    }
    let app_data =
        std::env::var_os("APPDATA").ok_or_else(|| "The APPDATA folder is not set.".to_owned())?;
    Ok(PathBuf::from(app_data)
        .join("com.local.musiclibrary")
        .join("music-library.sqlite3"))
}

/// Aurora's state database (`%APPDATA%\com.soundtrackgeek.aurora\aurora-state.sqlite3`),
/// unless `AURORA_NG_STATE` points somewhere else.
pub fn aurora_state_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("AURORA_NG_STATE") {
        return Some(PathBuf::from(path));
    }
    Some(
        PathBuf::from(std::env::var_os("APPDATA")?)
            .join("com.soundtrackgeek.aurora")
            .join("aurora-state.sqlite3"),
    )
}

pub struct Catalog {
    connection: Connection,
    /// Music Library 0.210.0 and newer list official singles.
    has_singles: bool,
    /// Music Library looks up where artists are from on MusicBrainz.
    has_origins: bool,
    /// Newer catalogs name the country as well as giving its code.
    has_origin_names: bool,
    /// Albums count their loved tracks.
    has_loved_tracks: bool,
    has_rated_tracks: bool,
    /// Music Library maps each album to its image in the covers folder.
    has_covers: bool,
    /// Music Library distinguishes same-name artists via `albums.artist_identity_key`.
    has_artist_identities: bool,
}

impl Catalog {
    pub fn open(path: &Path) -> Result<Self, String> {
        if !path.is_file() {
            return Err(format!("Music catalog was not found at {}", path.display()));
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = Connection::open_with_flags(path, flags)
            .map_err(|error| format!("Could not open the music catalog: {error}"))?;
        // Music Library writes to the catalog while we read it.
        connection
            .busy_timeout(Duration::from_secs(2))
            .map_err(|error| format!("Could not configure the catalog: {error}"))?;
        // Aurora's sound descriptors, for `sound:` and `group:sound`. Each
        // search opens the catalog again, so it sees a file Aurora made since.
        if let Some(cache) = crate::sound::cache_path() {
            crate::sound::attach(&connection, &cache);
        }
        connection
            .pragma_update(None, "query_only", true)
            .map_err(|error| format!("Could not make the catalog read-only: {error}"))?;
        register_functions(&connection)?;
        Self::with_connection(connection)
    }

    fn with_connection(connection: Connection) -> Result<Self, String> {
        let has_table = |name: &str| {
            connection
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
                    [name],
                    |row| row.get(0),
                )
                .map_err(|error| format!("Could not read the catalog: {error}"))
        };
        let has_singles = has_table("track_singles")?;
        let has_origins = has_table("musicbrainz_artist_origin_countries")?;
        let has_column = |table: &str, column: &str| {
            connection
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
                    [table, column],
                    |row| row.get(0),
                )
                .map_err(|error| format!("Could not read the catalog: {error}"))
        };
        let has_origin_names =
            has_origins && has_column("musicbrainz_artist_origin_countries", "country_name")?;
        let has_loved_tracks = has_column("albums", "loved_tracks")?;
        let has_rated_tracks = has_column("albums", "rated_tracks")?;
        let has_covers = has_table("album_covers")?;
        let has_artist_identities = has_column("albums", "artist_identity_key")?;
        Ok(Self {
            connection,
            has_singles,
            has_origins,
            has_origin_names,
            has_loved_tracks,
            has_rated_tracks,
            has_covers,
            has_artist_identities,
        })
    }

    /// Whether the catalog says which image is each album's cover.
    pub fn has_covers(&self) -> bool {
        self.has_covers
    }

    /// The newest import Music Library has finished. It counts one for every
    /// change it reads from the files: new albums, tags, renames and ratings.
    /// `None` when there is none.
    pub fn latest_import(&self) -> Option<i64> {
        self.connection
            .query_row(
                "SELECT id FROM import_runs WHERE status = 'completed' ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .ok()
    }

    /// Stops a query running on this connection from another thread.
    pub fn interrupt_handle(&self) -> InterruptHandle {
        self.connection.get_interrupt_handle()
    }

    /// The ids of the albums a search finds.
    pub fn search_album_ids(
        &self,
        search: &crate::search::Search,
    ) -> Result<HashSet<String>, String> {
        crate::search::album_ids(&self.connection, search)
    }

    /// The best-fitting albums for a `vibe:` description, for `sort:vibe`.
    pub fn vibe_scores(&self, text: &str) -> Result<crate::vibe::Scores, String> {
        crate::vibe::scores(&self.connection, text)
    }

    /// Every album's most common sound descriptor, for `group:sound`.
    pub fn sound_tops(&self) -> Result<std::collections::HashMap<String, u8>, String> {
        crate::sound::album_tops(&self.connection)
    }

    /// Top-billed TMDB credit or book-adaptation label per album, for
    /// `group:actor`, `group:director`, `group:writer`, `group:screenplay`,
    /// `group:creator`, and `group:book`.
    pub fn score_credit_group_labels(
        &self,
        field: crate::search::GroupField,
    ) -> Result<std::collections::HashMap<String, String>, String> {
        crate::search::score_credit_group_labels(&self.connection, field)
    }

    /// Order added to the library for each album, matching Aurora: recorded
    /// `album_additions.added_at_ms` from Aurora's state database when present,
    /// otherwise the album's highest track id in Music Library's catalog.
    pub fn album_added_order(&self) -> Result<std::collections::HashMap<String, i64>, String> {
        album_added_order_with_state(&self.connection, aurora_state_path().as_deref())
    }

    /// Every album artist with their albums, sorted by name, then by year.
    pub fn artists(&self) -> Result<Vec<Artist>, String> {
        let artist_key = crate::search::artist_identity_key_sql(
            "a.album_artist_display",
            self.has_artist_identities,
        );
        let country = if self.has_origins {
            let name = if self.has_origin_names {
                "COALESCE(NULLIF(TRIM(o.country_name), ''), o.country_code)"
            } else {
                "o.country_code"
            };
            format!(
                "(SELECT o.country_code FROM musicbrainz_artist_origin_countries o
                  WHERE o.local_artist_key = {artist_key}),
                 (SELECT {name} FROM musicbrainz_artist_origin_countries o
                  WHERE o.local_artist_key = {artist_key})"
            )
        } else {
            "NULL, NULL".to_owned()
        };
        let loved = if self.has_loved_tracks {
            "a.loved_tracks"
        } else {
            "NULL"
        };
        let rated = self.rated_tracks_sql();
        // Matched by album, as Aurora does: the image's name often differs
        // from the folder's (another year, "The" in front of the artist).
        let cover = if self.has_covers {
            "(SELECT c.cache_path FROM album_covers c
              WHERE c.album_id = a.id AND c.file_size_bytes > 0)"
        } else {
            "NULL"
        };
        let mut statement = self
            .connection
            .prepare(&format!(
                "SELECT a.id, a.album, a.album_artist_display, a.year,
                        {cover}, a.publisher, a.total_tracks, a.total_seconds,
                        a.effective_album_rating, a.album_score, a.canonical_genre,
                        a.billboard_rank, a.official_uk_rank, a.vg_lista_rank, {country},
                        {loved}, {rated}, {artist_key}
                 FROM albums a"
            ))
            .map_err(|error| format!("Could not read albums: {error}"))?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<i64>>(6)?,
                    row.get::<_, Option<i64>>(7)?,
                    row.get::<_, Option<i64>>(8)?,
                    row.get::<_, Option<f64>>(9)?,
                    row.get::<_, Option<String>>(10)?,
                    chart_peaks(&Chart::ALBUMS, &[row.get(11)?, row.get(12)?, row.get(13)?]),
                    row.get::<_, Option<String>>(14)?,
                    row.get::<_, Option<String>>(15)?,
                    row.get::<_, Option<i64>>(16)?,
                    row.get::<_, Option<i64>>(17)?,
                    row.get::<_, String>(18)?,
                ))
            })
            .map_err(|error| format!("Could not read albums: {error}"))?;

        let mut artists: HashMap<String, Artist> = HashMap::new();
        for row in rows {
            let (
                id,
                title,
                artist,
                year,
                cover,
                publisher,
                total_tracks,
                total_seconds,
                rating,
                score,
                genre,
                charts,
                country,
                country_name,
                loved_tracks,
                rated_tracks,
                artist_key,
            ) = row.map_err(|error| format!("Could not read an album: {error}"))?;
            let name = non_empty(artist).unwrap_or_else(|| "Unknown Artist".to_owned());
            let sort_key = name.to_lowercase();
            let artist = artists.entry(artist_key).or_insert_with(|| Artist {
                name,
                sort_key,
                flag: None,
                country: None,
                albums: Vec::new(),
            });
            if artist.flag.is_none() {
                artist.flag = country.as_deref().and_then(crate::flags::path);
            }
            if artist.country.is_none() {
                artist.country = non_empty(country_name);
            }
            artist.albums.push(Album {
                id,
                title: non_empty(title).unwrap_or_else(|| "Unknown Album".to_owned()),
                year,
                publisher: non_empty(publisher),
                genre: non_empty(genre),
                total_tracks,
                rated_tracks,
                total_seconds,
                rating,
                score,
                rank: None,
                artist_rank: None,
                loved_tracks,
                cover: non_empty(cover).map(|path| cover_path(&path)),
                sound: None,
                vibe: None,
                credit_group: None,
                added: None,
                charts,
            });
        }

        let mut keyed_artists: Vec<(String, Artist)> = artists.into_iter().collect();
        keyed_artists
            .sort_by(|(key_a, a), (key_b, b)| (&a.sort_key, key_a).cmp(&(&b.sort_key, key_b)));
        let mut artists: Vec<Artist> = keyed_artists
            .into_iter()
            .map(|(_, artist)| artist)
            .collect();
        assign_ranks(&mut artists);
        for artist in &mut artists {
            artist.albums.sort_by(|a, b| {
                // Albums without a year go last.
                (a.year.is_none(), a.year, a.title.to_lowercase()).cmp(&(
                    b.year.is_none(),
                    b.year,
                    b.title.to_lowercase(),
                ))
            });
        }
        Ok(artists)
    }

    /// The tracks of one album, in disc and track order.
    pub fn tracks(&self, album_id: &str) -> Result<Vec<Track>, String> {
        // Music Library keys singles by `lower(trim(...))` of the album artist
        // and title. Built here in SQLite too, the keys match byte for byte:
        // SQLite's `lower` folds ASCII only, unlike Rust's.
        let single = if self.has_singles {
            "EXISTS(SELECT 1 FROM track_singles s
                    WHERE s.artist_key = lower(trim(t.album_artist_display))
                      AND s.track_key = lower(trim(t.title))
                      AND s.confidence = 'confirmed')"
        } else {
            "0"
        };
        let mut statement = self
            .connection
            .prepare_cached(&format!(
                "SELECT t.id, t.title,
                        COALESCE(NULLIF(TRIM(t.display_artist), ''), t.album_artist_display),
                        t.disc_number, t.track_number, t.time_seconds, t.file_path, t.filename,
                        t.normalized_rating, t.love,
                        t.official_uk_rank, t.vg_lista_rank,
                        t.ti_i_skuddet_rank, t.norsktoppen_rank, {single}
                 FROM tracks t
                 WHERE t.album_id = ?1
                 ORDER BY COALESCE(t.disc_number, 1), t.track_number, t.filename"
            ))
            .map_err(|error| format!("Could not read tracks: {error}"))?;
        let hot_100 = crate::hot_100::index(&self.connection)
            .map_err(|error| format!("Could not read the Billboard Hot 100: {error}"))?;
        statement
            .query_map([album_id], |row| {
                let directory: String = row.get(6)?;
                let filename: String = row.get(7)?;
                let title: Option<String> = row.get(1)?;
                let artist: Option<String> = row.get(2)?;
                let hot_peak = hot_100.peak(
                    artist.as_deref().unwrap_or_default(),
                    title.as_deref().unwrap_or_default(),
                );
                Ok(Track {
                    id: row.get(0)?,
                    album_id: album_id.to_owned(),
                    title: non_empty(title).unwrap_or_else(|| filename.clone()),
                    artist: non_empty(artist).unwrap_or_else(|| "Unknown Artist".to_owned()),
                    disc: row.get(3)?,
                    number: row.get(4)?,
                    duration_seconds: row.get(5)?,
                    rating: row.get::<_, Option<i64>>(8)?.filter(|&rating| rating > 0),
                    loved: row.get::<_, Option<String>>(9)?.as_deref() == Some("L"),
                    path: Path::new(&directory).join(&filename),
                    charts: chart_peaks(
                        &Chart::SINGLES,
                        &[
                            hot_peak,
                            row.get(10)?,
                            row.get(11)?,
                            row.get(12)?,
                            row.get(13)?,
                        ],
                    ),
                    single: row.get(14)?,
                    popular: None,
                })
            })
            .map_err(|error| format!("Could not read tracks: {error}"))?
            .collect::<Result<_, _>>()
            .map_err(|error| format!("Could not read a track: {error}"))
    }
}

impl Catalog {
    /// An album's rating (0–100) and Album Score, which Music Library works
    /// out again when a track's rating changes.
    pub fn album_rating(&self, album_id: &str) -> Result<AlbumRating, String> {
        self.connection
            .query_row(
                &format!(
                    "SELECT a.effective_album_rating, a.album_score, a.total_tracks, {}
                     FROM albums a WHERE a.id = ?1",
                    self.rated_tracks_sql()
                ),
                [album_id],
                |row| {
                    Ok(AlbumRating {
                        rating: row.get(0)?,
                        score: row.get(1)?,
                        total_tracks: row.get(2)?,
                        rated_tracks: row.get(3)?,
                    })
                },
            )
            .map_err(|error| format!("Could not read the album's rating: {error}"))
    }

    /// Older catalogs have no `rated_tracks`; their albums are never counted
    /// as fully rated.
    fn rated_tracks_sql(&self) -> &'static str {
        if self.has_rated_tracks {
            "a.rated_tracks"
        } else {
            "NULL"
        }
    }
}

/// An album's rating values after a rating change.
pub struct AlbumRating {
    pub rating: Option<i64>,
    pub score: Option<f64>,
    pub total_tracks: Option<i64>,
    pub rated_tracks: Option<i64>,
}

impl Album {
    /// Whether every track has a rating, which makes its Rank final.
    pub fn is_fully_rated(&self) -> bool {
        matches!((self.total_tracks, self.rated_tracks), (Some(total), Some(rated)) if total > 0 && rated >= total)
    }

    /// Whether at least one track has a rating.
    pub fn has_rated_tracks(&self) -> bool {
        matches!(self.rated_tracks, Some(rated) if rated > 0)
    }
}

/// Projects an album's rating, Album Score, rated-track count, and loved-track
/// count directly from its loaded tracks using Music Library's Album Score
/// formula, so cover badges and scores update immediately while Music Library
/// syncs in the background.
pub fn project_album_metrics(album: &mut Album, tracks: &[Track]) -> bool {
    let Some(total_tracks) = album.total_tracks.filter(|&total| total > 0) else {
        return false;
    };
    if tracks.len() as i64 != total_tracks || tracks.iter().any(|track| track.album_id != album.id)
    {
        return false;
    }

    let mut rated_tracks = 0_i64;
    let mut rating_total = 0.0_f64;
    let mut loved_tracks = 0_i64;
    let mut five_star_seconds = 0.0_f64;
    let mut measured_seconds = 0.0_f64;
    for track in tracks {
        let seconds = track.duration_seconds.unwrap_or(0).max(0) as f64;
        measured_seconds += seconds;
        if let Some(rating) = track.rating.filter(|&rating| rating > 0) {
            rated_tracks += 1;
            rating_total += rating as f64;
            if rating == 100 {
                five_star_seconds += seconds;
            }
        }
        if track.loved {
            loved_tracks += 1;
        }
    }

    let duration_seconds = album
        .total_seconds
        .filter(|&seconds| seconds > 0)
        .map_or(measured_seconds, |seconds| seconds as f64);
    let five_star_ratio = if duration_seconds > 0.0 {
        five_star_seconds / duration_seconds
    } else {
        0.0
    };
    let loved_bonus =
        (loved_tracks as f64 / total_tracks as f64) * (1.0 + loved_tracks as f64).ln() * 30.0;
    let mean_rating = (rated_tracks > 0).then(|| rating_total / rated_tracks as f64);

    album.rated_tracks = Some(rated_tracks);
    album.loved_tracks = Some(loved_tracks);
    album.rating = mean_rating.map(|value| value.round() as i64);
    album.score = mean_rating.map(|value| {
        ((value * 0.5 + five_star_ratio * 100.0 + (five_star_seconds / 60.0) * 0.3) / 10.0)
            + loved_bonus
    });
    true
}

/// Which albums an album is ranked against: scores (the `genre:scores`
/// genres) only against scores, soundtracks only against soundtracks, and
/// everything else against everything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RankPool {
    Scores,
    Soundtrack,
    General,
}

pub fn rank_pool(genre: Option<&str>) -> RankPool {
    let genre = genre.unwrap_or_default().trim().to_lowercase();
    if crate::search::SCORE_GENRES.contains(&genre.as_str()) {
        RankPool::Scores
    } else if genre == "soundtrack" {
        RankPool::Soundtrack
    } else {
        RankPool::General
    }
}

/// Gives every album with an Album Score and a year its Rank: 1 for the
/// highest Album Score of its year and pool. Only the Album Score counts, not
/// the rating. Albums with the same score share a rank, and the next one
/// skips ahead (1, 2, 2, 4). Artist Rank uses the same pools per artist.
pub fn assign_ranks(artists: &mut [Artist]) {
    let mut pools: std::collections::HashMap<(i64, RankPool), Vec<f64>> =
        std::collections::HashMap::new();
    // Only fully rated albums are ranked against; an album still being rated
    // is placed among them without pushing them down.
    for album in artists
        .iter()
        .flat_map(|artist| &artist.albums)
        .filter(|album| album.is_fully_rated())
    {
        if let (Some(year), Some(score)) = (album.year, album.score) {
            pools
                .entry((year, rank_pool(album.genre.as_deref())))
                .or_default()
                .push(score);
        }
    }
    for scores in pools.values_mut() {
        scores.sort_by(|a, b| b.total_cmp(a));
    }
    for album in artists.iter_mut().flat_map(|artist| &mut artist.albums) {
        album.rank = match (album.year, album.score) {
            (Some(year), Some(score)) => pools
                .get(&(year, rank_pool(album.genre.as_deref())))
                .map(|scores| scores.partition_point(|&other| other > score + 1e-9) as u32 + 1),
            _ => None,
        };
    }

    // Artist Rank: each album's place by Album Score among its artist's fully
    // rated albums of the same pool, across all years. Only shown once at least
    // one track is rated; partly rated albums are placed among the artist's
    // finished albums without pushing them down.
    for artist in artists.iter_mut() {
        let mut finished: std::collections::HashMap<RankPool, Vec<f64>> =
            std::collections::HashMap::new();
        for album in artist.albums.iter().filter(|album| album.is_fully_rated()) {
            if let Some(score) = album.score {
                finished
                    .entry(rank_pool(album.genre.as_deref()))
                    .or_default()
                    .push(score);
            }
        }
        for album in &mut artist.albums {
            album.artist_rank = match album.score {
                Some(score) if album.has_rated_tracks() => {
                    let higher = finished
                        .get(&rank_pool(album.genre.as_deref()))
                        .map_or(0, |scores| {
                            scores.iter().filter(|&&other| other > score + 1e-9).count()
                        });
                    Some(higher as u32 + 1)
                }
                _ => None,
            };
        }
    }
}

/// `unicode_lower`, which Music Library defines in its catalog and uses in
/// artist keys; SQLite's own `lower` only knows ASCII.
pub fn register_functions(connection: &Connection) -> Result<(), String> {
    crate::hot_100::register(connection)?;
    connection
        .create_scalar_function(
            "unicode_lower",
            1,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            |context| {
                Ok(context
                    .get::<Option<String>>(0)?
                    .map(|text| text.to_lowercase()))
            },
        )
        .map_err(|error| format!("Could not prepare the catalog: {error}"))?;
    // Exact searches: case and accents do not count.
    connection
        .create_scalar_function(
            "search_fold_eq",
            2,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            |context| {
                let text = |index| match context.get_raw(index) {
                    rusqlite::types::ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok(),
                    _ => None,
                };
                Ok(match (text(0), text(1)) {
                    (Some(value), Some(folded)) => crate::search::fold_eq(value, folded),
                    _ => false,
                })
            },
        )
        .map_err(|error| format!("Could not prepare the catalog: {error}"))?;
    connection
        .create_scalar_function(
            "search_fold_prefix",
            2,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            |context| {
                let text = |index| match context.get_raw(index) {
                    rusqlite::types::ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok(),
                    _ => None,
                };
                Ok(match (text(0), text(1)) {
                    (Some(value), Some(folded_words)) => {
                        crate::search::fold_prefix(value, folded_words)
                    }
                    _ => false,
                })
            },
        )
        .map_err(|error| format!("Could not prepare the catalog: {error}"))
}

fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// Music Library stores `\\?\C:\...` paths. Without the prefix they name the
/// same file and give the same thumbnail cache names as before.
fn cover_path(path: &str) -> PathBuf {
    PathBuf::from(path.strip_prefix(r"\\?\").unwrap_or(path))
}

/// Computes each album's addition-order key: Aurora's `album_additions.added_at_ms`
/// when available, falling back to `MAX(tracks.id)` in Music Library's catalog.
fn album_added_order_with_state(
    connection: &Connection,
    state_path: Option<&Path>,
) -> Result<std::collections::HashMap<String, i64>, String> {
    let mut added = std::collections::HashMap::new();
    let mut statement = connection
        .prepare(
            "SELECT album_id, MAX(id) FROM tracks WHERE album_id IS NOT NULL GROUP BY album_id",
        )
        .map_err(|error| format!("Could not read album addition order: {error}"))?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?))
        })
        .map_err(|error| format!("Could not read album addition order: {error}"))?;
    for row in rows {
        let (album_id, track_id) =
            row.map_err(|error| format!("Could not read album addition order: {error}"))?;
        if let Some(track_id) = track_id {
            added.insert(album_id, track_id);
        }
    }
    if let Some(state_path) = state_path.filter(|path| path.is_file()) {
        read_aurora_album_additions(state_path, &mut added);
    }
    Ok(added)
}

fn read_aurora_album_additions(path: &Path, added: &mut std::collections::HashMap<String, i64>) {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let Ok(connection) = Connection::open_with_flags(path, flags) else {
        return;
    };
    let _ = connection.busy_timeout(Duration::from_secs(2));
    if connection.pragma_update(None, "query_only", true).is_err() {
        return;
    }
    let Ok(mut statement) = connection
        .prepare("SELECT album_id, added_at_ms FROM album_additions WHERE added_at_ms > 0")
    else {
        return;
    };
    let Ok(rows) = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    }) else {
        return;
    };
    for (album_id, added_at_ms) in rows.flatten() {
        added.insert(album_id, added_at_ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranked(year: Option<i64>, genre: &str, score: Option<f64>, rating: Option<i64>) -> Album {
        Album {
            id: format!("{genre}-{score:?}-{rating:?}"),
            title: String::new(),
            year,
            publisher: None,
            genre: Some(genre.to_owned()),
            total_tracks: Some(10),
            rated_tracks: Some(10),
            total_seconds: None,
            rating,
            score,
            rank: None,
            artist_rank: None,
            loved_tracks: None,
            cover: None,
            charts: Vec::new(),
            sound: None,
            vibe: None,
            credit_group: None,
            added: None,
        }
    }

    #[test]
    fn ranks_by_album_score_within_the_year_and_genre_pool() {
        let mut artists = vec![Artist {
            name: "A".to_owned(),
            sort_key: "a".to_owned(),
            flag: None,
            country: None,
            albums: vec![
                // A better rating never beats a better Album Score.
                ranked(Some(2026), "Rock", Some(8.0), Some(100)),
                ranked(Some(2026), "Rock", Some(9.5), Some(20)),
                ranked(Some(2026), "Synthpop", Some(9.5), Some(40)),
                ranked(Some(2025), "Rock", Some(1.0), None),
                ranked(Some(2026), "TV", Some(600.0), None),
                ranked(Some(2026), "Video Game", Some(5.0), None),
                ranked(Some(2026), "Soundtrack", Some(300.0), None),
                ranked(Some(2026), "Rock", None, None),
                ranked(None, "Rock", Some(50.0), None),
                // Partly rated: placed among the finished albums, never counted.
                Album {
                    rated_tracks: Some(3),
                    ..ranked(Some(2026), "Rock", Some(400.0), None)
                },
                Album {
                    rated_tracks: Some(3),
                    ..ranked(Some(2026), "Pop", Some(9.0), None)
                },
            ],
        }];
        assign_ranks(&mut artists);
        let ranks: Vec<_> = artists[0].albums.iter().map(|album| album.rank).collect();
        assert_eq!(
            ranks,
            [
                Some(3),
                Some(1),
                Some(1),
                Some(1),
                Some(1),
                Some(2),
                Some(1),
                None,
                None,
                Some(1),
                Some(3)
            ]
        );
        assert_eq!(rank_pool(Some(" drama ")), RankPool::Scores);
        assert_eq!(rank_pool(Some("Soundtrack")), RankPool::Soundtrack);
        assert_eq!(rank_pool(None), RankPool::General);
    }

    #[test]
    fn assigns_artist_ranks_across_years_within_a_pool_without_pushing_finished_down() {
        let mut artists = vec![
            Artist {
                name: "Hans Zimmer".to_owned(),
                sort_key: "hans zimmer".to_owned(),
                flag: None,
                country: None,
                albums: vec![
                    // Final #1 score (Drama, 2010)
                    ranked(Some(2010), "Drama", Some(90.0), Some(100)),
                    // Final #1 soundtrack (no year)
                    ranked(None, "Soundtrack", Some(70.0), Some(80)),
                    // Final #1 outside scores and soundtracks (Rock, 1995)
                    ranked(Some(1995), "Rock", Some(70.0), Some(80)),
                    // Final #2 score (Action, 2008)
                    ranked(Some(2008), "Action", Some(40.0), Some(60)),
                    // Partially rated (3/10) outscoring #1: provisional #1, never pushes #1 down.
                    Album {
                        rated_tracks: Some(3),
                        ..ranked(Some(2020), "Sci-Fi", Some(120.0), Some(100))
                    },
                    // Partially rated (1/10) between #1 and #2: provisional #2.
                    Album {
                        rated_tracks: Some(1),
                        ..ranked(Some(2021), "Sci-Fi", Some(80.0), Some(80))
                    },
                    // Zero tracks rated: no artist rank even if a score were present.
                    Album {
                        rated_tracks: Some(0),
                        ..ranked(Some(2022), "Drama", Some(50.0), None)
                    },
                    // No score at all: no artist rank.
                    Album {
                        rated_tracks: Some(0),
                        ..ranked(Some(2023), "Drama", None, None)
                    },
                ],
            },
            Artist {
                name: "New Artist".to_owned(),
                sort_key: "new artist".to_owned(),
                flag: None,
                country: None,
                albums: vec![
                    // No finished albums yet, but 1 track rated: provisional #1.
                    Album {
                        rated_tracks: Some(1),
                        ..ranked(Some(2024), "Pop", Some(25.0), Some(80))
                    },
                    Album {
                        rated_tracks: Some(0),
                        ..ranked(Some(2024), "Pop", None, None)
                    },
                ],
            },
        ];
        assign_ranks(&mut artists);
        let zimmer: Vec<_> = artists[0]
            .albums
            .iter()
            .map(|album| album.artist_rank)
            .collect();
        assert_eq!(
            zimmer,
            [
                Some(1),
                Some(1),
                Some(1),
                Some(2),
                Some(1),
                Some(2),
                None,
                None
            ]
        );
        let new_artist: Vec<_> = artists[1]
            .albums
            .iter()
            .map(|album| album.artist_rank)
            .collect();
        assert_eq!(new_artist, [Some(1), None]);
    }

    #[test]
    fn projects_album_metrics_from_tracks_for_live_artist_rank() {
        let mut album = Album {
            id: "a1".to_owned(),
            total_tracks: Some(2),
            rated_tracks: Some(0),
            total_seconds: Some(300),
            rating: None,
            score: None,
            ..ranked(Some(2024), "Rock", None, None)
        };
        let track = |id: i64, rating: Option<i64>, loved: bool| Track {
            id,
            album_id: "a1".to_owned(),
            title: format!("T{id}"),
            artist: "A".to_owned(),
            disc: Some(1),
            number: Some(id),
            duration_seconds: Some(150),
            rating,
            loved,
            path: PathBuf::from(format!("t{id}.mp3")),
            charts: Vec::new(),
            single: false,
            popular: None,
        };
        assert!(project_album_metrics(
            &mut album,
            &[track(1, Some(100), true), track(2, None, false)]
        ));
        assert_eq!(album.rated_tracks, Some(1));
        assert_eq!(album.loved_tracks, Some(1));
        assert_eq!(album.rating, Some(100));
        assert!(!album.is_fully_rated());
        assert!(album.score.is_some());

        // Clearing the only rating removes the score again.
        assert!(project_album_metrics(
            &mut album,
            &[track(1, None, false), track(2, None, false)]
        ));
        assert_eq!(album.rated_tracks, Some(0));
        assert_eq!(album.score, None);
    }

    const SCHEMA: &str = "
        CREATE TABLE albums (id TEXT PRIMARY KEY, album TEXT, album_artist_display TEXT,
            year INTEGER, publisher TEXT, total_tracks INTEGER, total_seconds INTEGER,
            effective_album_rating INTEGER, album_score REAL, canonical_genre TEXT,
            billboard_rank INTEGER, official_uk_rank INTEGER, vg_lista_rank INTEGER);
        CREATE TABLE tracks (id INTEGER PRIMARY KEY, album_id TEXT, title TEXT,
            display_artist TEXT, album_artist_display TEXT, disc_number INTEGER,
            track_number INTEGER, time_seconds INTEGER, file_path TEXT, filename TEXT,
            normalized_rating INTEGER, love TEXT, billboard_single_rank INTEGER,
            official_uk_rank INTEGER, vg_lista_rank INTEGER, ti_i_skuddet_rank INTEGER,
            norsktoppen_rank INTEGER);
        INSERT INTO albums (id, album, album_artist_display, billboard_rank, official_uk_rank,
            vg_lista_rank) VALUES ('thriller', 'Thriller', 'Michael Jackson', 1, 1, 3),
            ('bad', 'Bad', 'Michael Jackson', NULL, 0, NULL);
        INSERT INTO tracks (id, album_id, title, album_artist_display, track_number, file_path,
            filename, billboard_single_rank, official_uk_rank, vg_lista_rank, ti_i_skuddet_rank)
            VALUES (1, 'thriller', 'Billie Jean', 'Michael Jackson', 6, 'D:\', '06.mp3', 2, 1, 5, 3),
                   (2, 'thriller', 'Baby Be Mine', 'Michael Jackson', 2, 'D:\', '02.mp3', NULL, NULL, NULL, NULL),
                   (3, 'thriller', ' Human Nature', 'Michael Jackson', 7, 'D:\', '07.mp3', 118, NULL, NULL, NULL);
        CREATE TABLE published_chart_books (id INTEGER, chart TEXT);
        INSERT INTO published_chart_books VALUES (1, 'Billboard Hot 100');
        CREATE TABLE published_chart_entries (book_id INTEGER, artist TEXT, title TEXT,
            position INTEGER, peak_position TEXT);
        INSERT INTO published_chart_entries VALUES (1, 'Michael Jackson', 'Billie Jean', 4, '1'),
            (1, 'Michael Jackson', 'Human Nature', 7, '');";

    fn catalog(singles: bool) -> Catalog {
        let connection = Connection::open_in_memory().unwrap();
        register_functions(&connection).unwrap();
        connection.execute_batch(SCHEMA).unwrap();
        if singles {
            connection
                .execute_batch(
                    "CREATE TABLE track_singles (artist_key TEXT, track_key TEXT,
                        confidence TEXT, PRIMARY KEY (artist_key, track_key));
                     INSERT INTO track_singles VALUES
                        ('michael jackson', 'billie jean', 'confirmed'),
                        ('michael jackson', 'human nature', 'confirmed'),
                        ('michael jackson', 'baby be mine', 'possible');",
                )
                .unwrap();
        }
        Catalog::with_connection(connection).unwrap()
    }

    #[test]
    fn albums_carry_the_charts_they_reached() {
        let artists = catalog(true).artists().unwrap();
        let albums = &artists[0].albums;
        let thriller = albums.iter().find(|album| album.id == "thriller").unwrap();
        assert_eq!(
            thriller.charts,
            [
                ChartPeak {
                    chart: Chart::Billboard,
                    rank: 1
                },
                ChartPeak {
                    chart: Chart::OfficialUk,
                    rank: 1
                },
                ChartPeak {
                    chart: Chart::VgLista,
                    rank: 3
                },
            ]
        );
        // A zero rank means the album never charted there.
        let bad = albums.iter().find(|album| album.id == "bad").unwrap();
        assert!(bad.charts.is_empty());
    }

    #[test]
    fn the_latest_import_is_the_newest_completed_one() {
        let catalog = catalog(true);
        // Without the table there is nothing to follow.
        assert_eq!(catalog.latest_import(), None);
        catalog
            .connection
            .execute_batch(
                "CREATE TABLE import_runs (id INTEGER PRIMARY KEY, status TEXT);
                 INSERT INTO import_runs VALUES (1, 'completed'), (2, 'completed'),
                    (3, 'failed'), (4, 'running');",
            )
            .unwrap();
        assert_eq!(catalog.latest_import(), Some(2));
    }

    #[test]
    fn a_new_album_artist_differs_but_a_new_rating_does_not() {
        let catalog = catalog(true);
        let before = catalog.artists().unwrap();
        let change = |sql: &str| {
            catalog.connection.execute_batch(sql).unwrap();
            catalog.artists().unwrap()
        };

        let rated = change(
            "UPDATE albums SET effective_album_rating = 88, album_score = 19.2
             WHERE id = 'thriller'",
        );
        assert!(same_tags(&before, &rated));
        let mut album = before[0].albums[0].clone();
        let fresh = rated[0]
            .albums
            .iter()
            .find(|fresh| fresh.id == "thriller")
            .unwrap();
        album.copy_metrics(fresh);
        assert_eq!((album.rating, album.score), (Some(88), Some(19.2)));

        let retagged =
            change("UPDATE albums SET album_artist_display = 'Jackson' WHERE id = 'bad'");
        assert!(!same_tags(&before, &retagged));
        assert_eq!(retagged.len(), 2);
    }

    #[test]
    fn a_renamed_file_is_still_the_same_track() {
        let catalog = catalog(true);
        let old = catalog.tracks("thriller").unwrap();
        catalog
            .connection
            .execute_batch("UPDATE tracks SET id = id + 10, file_path = 'E:\\' WHERE id = 1")
            .unwrap();
        let fresh = catalog.tracks("thriller").unwrap();
        for old in &old {
            assert_eq!(same_track(&fresh, old).unwrap().title, old.title);
        }
        // A track without a number is only known by its file.
        let mut unnumbered = old[1].clone();
        unnumbered.number = None;
        assert!(same_track(&fresh, &unnumbered).is_none());
    }

    #[test]
    fn tracks_carry_chart_peaks_and_confirmed_singles() {
        let tracks = catalog(true).tracks("thriller").unwrap();
        let summary: Vec<_> = tracks
            .iter()
            .map(|track| {
                let labels: Vec<_> = track
                    .charts
                    .iter()
                    .map(|peak| (peak.chart.short_label(), peak.rank))
                    .collect();
                (track.title.as_str(), labels, track.single)
            })
            .collect();
        assert_eq!(
            summary,
            [
                // A possible single is not shown as one.
                ("Baby Be Mine", vec![], false),
                (
                    "Billie Jean",
                    vec![("HOT", 1), ("UK", 1), ("VG", 5), ("TI", 3)],
                    true
                ),
                // Keys are trimmed, as Music Library trims them.
                ("Human Nature", vec![("HOT", 7)], true),
            ]
        );
    }

    #[test]
    fn artists_carry_the_flag_of_their_country() {
        let catalog = catalog(true);
        // Without the origins table, older catalogs load without flags.
        assert_eq!(catalog.artists().unwrap()[0].flag, None);

        catalog
            .connection
            .execute_batch(
                "CREATE TABLE musicbrainz_artist_origin_countries (local_artist_key TEXT
                    PRIMARY KEY, country_code TEXT, country_name TEXT);
                 INSERT INTO musicbrainz_artist_origin_countries
                    VALUES ('michael jackson', 'US', 'United States'), ('kino', 'SU', NULL);
                 INSERT INTO albums (id, album, album_artist_display)
                    VALUES ('gruppa', 'Gruppa krovi', 'Kino');",
            )
            .unwrap();
        let catalog = Catalog::with_connection(catalog.connection).unwrap();
        let flags: Vec<_> = catalog
            .artists()
            .unwrap()
            .into_iter()
            .map(|artist| (artist.name, artist.flag, artist.country))
            .collect();
        assert_eq!(
            flags,
            [
                // The Soviet Union has no flag to show; without a name, the code is used.
                ("Kino".to_owned(), None, Some("SU".to_owned())),
                (
                    "Michael Jackson".to_owned(),
                    Some("flags/us.svg".to_owned()),
                    Some("United States".to_owned())
                ),
            ]
        );
    }

    #[test]
    fn albums_take_their_cover_from_the_catalog() {
        let catalog = catalog(true);
        // Without the table, older catalogs load without covers.
        assert!(!catalog.has_covers());
        assert!(
            catalog.artists().unwrap()[0]
                .albums
                .iter()
                .all(|album| album.cover.is_none())
        );

        catalog
            .connection
            .execute_batch(
                r"CREATE TABLE album_covers (album_id TEXT PRIMARY KEY, cache_path TEXT,
                    file_size_bytes INTEGER);
                 INSERT INTO album_covers VALUES
                    ('thriller', '\\?\C:\Covers\Michael Jackson - Thriller (1982).jpg', 100),
                    ('bad', 'C:\Covers\Michael Jackson - Bad (1987).jpg', 0);",
            )
            .unwrap();
        let catalog = Catalog::with_connection(catalog.connection).unwrap();
        assert!(catalog.has_covers());
        let covers: Vec<_> = catalog.artists().unwrap()[0]
            .albums
            .iter()
            .map(|album| (album.id.clone(), album.cover.clone()))
            .collect();
        assert_eq!(
            covers,
            [
                // An empty image counts as no cover.
                ("bad".to_owned(), None),
                (
                    "thriller".to_owned(),
                    Some(PathBuf::from(
                        r"C:\Covers\Michael Jackson - Thriller (1982).jpg"
                    ))
                ),
            ]
        );
    }

    #[test]
    fn older_catalogs_without_singles_still_load_tracks() {
        let tracks = catalog(false).tracks("thriller").unwrap();
        assert_eq!(tracks.len(), 3);
        assert!(tracks.iter().all(|track| !track.single));
    }

    #[test]
    fn album_added_order_uses_aurora_additions_and_falls_back_to_max_track_id() {
        let catalog = catalog(true);
        catalog
            .connection
            .execute(
                "INSERT INTO tracks (id, album_id, title, display_artist, album_artist_display,
                    disc_number, track_number, time_seconds, file_path, filename)
                 VALUES (10, 'bad', 'Bad', NULL, 'Michael Jackson', 1, 1, 247, 'D:\\Music', '01.mp3')",
                [],
            )
            .unwrap();

        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.sqlite3");
        let fallback = album_added_order_with_state(&catalog.connection, Some(&missing)).unwrap();
        assert_eq!(fallback.get("thriller"), Some(&3));
        assert_eq!(fallback.get("bad"), Some(&10));

        // A state database without `album_additions` still falls back cleanly.
        let empty_state = dir.path().join("empty-state.sqlite3");
        Connection::open(&empty_state).unwrap();
        let fallback =
            album_added_order_with_state(&catalog.connection, Some(&empty_state)).unwrap();
        assert_eq!(fallback.get("thriller"), Some(&3));
        assert_eq!(fallback.get("bad"), Some(&10));

        // Recorded additions from Aurora override track ids.
        let state_path = dir.path().join("aurora-state.sqlite3");
        let state = Connection::open(&state_path).unwrap();
        state
            .execute_batch(
                "CREATE TABLE album_additions (
                    album_id TEXT PRIMARY KEY,
                    destination_path TEXT NOT NULL,
                    import_run_id INTEGER NOT NULL,
                    added_at_ms INTEGER NOT NULL
                );
                INSERT INTO album_additions VALUES ('thriller', 'D:\\Music\\Thriller', 1, 1800000000000);",
            )
            .unwrap();
        drop(state);

        let with_additions =
            album_added_order_with_state(&catalog.connection, Some(&state_path)).unwrap();
        assert_eq!(with_additions.get("thriller"), Some(&1_800_000_000_000));
        assert_eq!(with_additions.get("bad"), Some(&10));
    }

    #[test]
    fn split_artist_identities_get_separate_artist_ranks_and_countries() {
        let connection = Connection::open_in_memory().unwrap();
        register_functions(&connection).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE albums (
                    id TEXT PRIMARY KEY,
                    album TEXT,
                    album_artist_display TEXT,
                    artist_identity_key TEXT,
                    year INTEGER,
                    publisher TEXT,
                    total_tracks INTEGER,
                    rated_tracks INTEGER,
                    total_seconds INTEGER,
                    effective_album_rating INTEGER,
                    album_score REAL,
                    canonical_genre TEXT,
                    billboard_rank INTEGER,
                    official_uk_rank INTEGER,
                    vg_lista_rank INTEGER
                );
                CREATE TABLE musicbrainz_artist_origin_countries (
                    local_artist_key TEXT PRIMARY KEY,
                    country_code TEXT,
                    country_name TEXT
                );
                INSERT INTO musicbrainz_artist_origin_countries VALUES
                    ('zoo', 'NO', 'Norway'),
                    ('artist:france', 'FR', 'France');
                INSERT INTO albums (
                    id, album, album_artist_display, artist_identity_key, year,
                    total_tracks, rated_tracks, album_score, canonical_genre
                ) VALUES
                    ('no1', 'Norsk 1', 'Zoo', 'zoo', 1980, 10, 10, 90.0, 'Pop'),
                    ('no2', 'Norsk 2', 'Zoo', 'zoo', 1981, 10, 10, 70.0, 'Pop'),
                    ('fr1', 'France 1', 'Zoo', 'artist:france', 1970, 10, 10, 60.0, 'Rock'),
                    ('dash1', 'Dash 1', 'A-B', NULL, 1990, 10, 10, 80.0, 'Pop'),
                    ('dash2', 'Dash 2', 'A\u{2013}B', NULL, 1991, 10, 10, 60.0, 'Pop');",
            )
            .unwrap();

        let catalog = Catalog::with_connection(connection).unwrap();
        let artists = catalog.artists().unwrap();
        let zoos: Vec<&Artist> = artists
            .iter()
            .filter(|artist| artist.name == "Zoo")
            .collect();
        assert_eq!(zoos.len(), 2);

        let by_id: HashMap<&str, Option<u32>> = artists
            .iter()
            .flat_map(|artist| &artist.albums)
            .map(|album| (album.id.as_str(), album.artist_rank))
            .collect();
        assert_eq!(by_id["no1"], Some(1));
        assert_eq!(by_id["no2"], Some(2));
        assert_eq!(by_id["fr1"], Some(1));
        // Unicode en-dash and ASCII hyphen merge into the same artist key.
        assert_eq!(by_id["dash1"], Some(1));
        assert_eq!(by_id["dash2"], Some(2));

        let countries: Vec<Option<&str>> = zoos
            .iter()
            .map(|artist| artist.country.as_deref())
            .collect();
        assert_eq!(countries, [Some("France"), Some("Norway")]);

        // Search `afrank:1` agrees with the cover badges for both split Zoos.
        let top_ids = catalog
            .search_album_ids(&crate::search::parse("afrank:1").unwrap())
            .unwrap();
        assert!(top_ids.contains("no1"));
        assert!(top_ids.contains("fr1"));
        assert!(top_ids.contains("dash1"));
        assert!(!top_ids.contains("no2"));
        assert!(!top_ids.contains("dash2"));
    }
}
