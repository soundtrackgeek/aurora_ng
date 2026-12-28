//! `hot:` search and the `HOT` song badge: a song's best week on the Billboard Hot 100.
//!
//! `sbb:` reads Music Library's annual Billboard list, where 1 is the song of
//! the year. The weekly Hot 100 is only in the published chart books, which
//! have no link to library tracks, so songs are matched by artist and title
//! with the rules of Aurora's Chart info, plus the single
//! sides of a double A-side ("Come Together / Something").
//! Copied from Aurora (`src-tauri/src/hot_100.rs`); keep them aligned.

use crate::chart_identity::{
    artist_group_key, is_recording_variant, main_performers, text_key, without_parentheses,
};
use rusqlite::{Connection, OpenFlags, functions::FunctionFlags};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

const CHART: &str = "Billboard Hot 100";

type Peaks = HashMap<(String, String), i64>;

/// Hot 100 peaks by normalized artist and title.
#[derive(Default)]
pub(crate) struct Index {
    /// Every artist key and lead performer, to skip other artists' tracks.
    artists: HashSet<String>,
    exact: Peaks,
    /// Collaborations by their lead performer ("Andy Gibb & Olivia Newton-John").
    leads: Peaks,
    /// Titles printed with a subtitle, by the title without it.
    subtitled: Peaks,
    /// Each side of a double A-side, by artist and by lead performer.
    sides: Peaks,
}

fn keep_best(peaks: &mut Peaks, artist: &str, title: String, peak: i64) {
    if !title.is_empty() {
        peaks
            .entry((artist.to_owned(), title))
            .and_modify(|best| *best = (*best).min(peak))
            .or_insert(peak);
    }
}

/// The title without its subtitle, unless the subtitle names another recording.
fn plain_title(printed: &str) -> Option<String> {
    without_parentheses(printed)
        .filter(|_| !is_recording_variant(printed))
        .map(|base| text_key(&base))
}

impl Index {
    fn add(&mut self, artist: &str, title: &str, peak: i64) {
        let artist_key = artist_group_key(artist);
        let title_key = text_key(title);
        if artist_key.is_empty() || title_key.is_empty() {
            return;
        }
        let lead = main_performers(artist).into_iter().next();
        if let Some(lead) = &lead
            && artist_key.starts_with(&format!("{lead} "))
        {
            keep_best(&mut self.leads, lead, title_key.clone(), peak);
        }
        if let Some(base) = plain_title(title)
            && title_key.starts_with(&format!("{base} "))
        {
            keep_best(&mut self.subtitled, &artist_key, base, peak);
        }
        let sides = title.split(" / ").collect::<Vec<_>>();
        if sides.len() > 1 {
            for side in sides {
                for name in std::iter::once(&artist_key).chain(&lead) {
                    keep_best(&mut self.sides, name, text_key(side), peak);
                    if let Some(base) = plain_title(side) {
                        keep_best(&mut self.sides, name, base, peak);
                    }
                }
            }
        }
        keep_best(&mut self.exact, &artist_key, title_key, peak);
        self.artists.extend(lead);
        self.artists.insert(artist_key);
    }

    fn has_artist(&self, artist: &str) -> bool {
        self.artists.contains(&artist_group_key(artist))
            || main_performers(artist)
                .iter()
                .any(|performer| self.artists.contains(performer))
    }

    /// The best position of a library song, as Chart info shows it.
    pub(crate) fn peak(&self, artist: &str, title: &str) -> Option<i64> {
        let performers = main_performers(artist);
        let mut artists = vec![artist_group_key(artist)];
        artists.extend(performers.iter().cloned());
        let mut titles = vec![text_key(title)];
        titles.extend(without_parentheses(title).map(|base| text_key(&base)));
        let find = |peaks: &Peaks, artists: &[String]| {
            artists
                .iter()
                .flat_map(|artist| titles.iter().map(move |title| (artist, title)))
                .filter_map(|(artist, title)| peaks.get(&(artist.clone(), title.clone())).copied())
                .collect::<Vec<_>>()
        };
        let printed = find(&self.exact, &artists)
            .first()
            .copied()
            .or_else(|| find(&self.leads, &performers).first().copied());
        let subtitled = find(&self.subtitled, &artists).into_iter().min();
        printed
            .into_iter()
            .chain(subtitled)
            .min()
            .or_else(|| find(&self.sides, &artists).into_iter().min())
    }
}

/// Reads the whole chart. A catalog without published charts has no peaks.
fn load(connection: &Connection) -> rusqlite::Result<Index> {
    let mut index = Index::default();
    if !has_charts(connection)? {
        return Ok(index);
    }
    let mut statement = connection.prepare(
        "SELECT e.artist, e.title,
                MIN(CASE WHEN CAST(e.peak_position AS INTEGER) > 0
                    THEN MIN(e.position, CAST(e.peak_position AS INTEGER)) ELSE e.position END)
         FROM published_chart_books AS b JOIN published_chart_entries AS e ON e.book_id = b.id
         WHERE b.chart = ?1 AND e.position > 0
         GROUP BY e.artist, e.title",
    )?;
    let mut rows = statement.query([CHART])?;
    while let Some(row) = rows.next()? {
        index.add(
            &row.get::<_, String>(0)?,
            &row.get::<_, String>(1)?,
            row.get(2)?,
        );
    }
    Ok(index)
}

fn has_charts(connection: &Connection) -> rusqlite::Result<bool> {
    connection.query_row(
        "SELECT COUNT(*) = 2 FROM sqlite_master
         WHERE type = 'table' AND name IN ('published_chart_books', 'published_chart_entries')",
        [],
        |row| row.get(0),
    )
}

/// The catalog's path and its Hot 100 books, which change with a new import.
type Version = (String, i64, i64, i64);
type Cached = (Version, Arc<Index>);

fn version(connection: &Connection) -> rusqlite::Result<Version> {
    let path = connection.path().unwrap_or_default().to_owned();
    if !has_charts(connection)? {
        return Ok((path, 0, 0, 0));
    }
    connection.query_row(
        "SELECT COUNT(*), COALESCE(SUM(row_count), 0), COALESCE(MAX(id), 0)
         FROM published_chart_books WHERE chart = ?1",
        [CHART],
        |row| Ok((path, row.get(0)?, row.get(1)?, row.get(2)?)),
    )
}

/// The catalog's index, kept in memory until its Hot 100 books change.
pub(crate) fn index(connection: &Connection) -> rusqlite::Result<Arc<Index>> {
    static CACHE: OnceLock<Mutex<Option<Cached>>> = OnceLock::new();
    if connection.path().is_none_or(str::is_empty) {
        // An in-memory catalog has no path to tell it from another.
        return Ok(Arc::new(load(connection)?));
    }
    let version = version(connection)?;
    let mut cache = CACHE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some((cached, index)) = &*cache
        && *cached == version
    {
        return Ok(index.clone());
    }
    let index = Arc::new(load(connection)?);
    *cache = Some((version, index.clone()));
    Ok(index)
}

/// Tracks whose peak is between two parameters, as a subquery of `column`.
/// Distinct artists are checked first; checking a million titles is slow.
pub(crate) fn tracks_sql(column: &str) -> String {
    format!(
        "(WITH hot_artists AS MATERIALIZED (SELECT DISTINCT display_artist COLLATE NOCASE AS artist FROM tracks)
          SELECT hot_track.{column} FROM tracks AS hot_track
          WHERE hot_track.display_artist COLLATE NOCASE IN (SELECT artist FROM hot_artists WHERE aurora_hot_artist(artist))
            AND aurora_hot_peak(hot_track.display_artist, hot_track.title) BETWEEN ? AND ?)"
    )
}

/// Adds the SQL functions `tracks_sql` uses. The chart is read the first time
/// a search asks for it, through a connection of its own.
pub(crate) fn register(connection: &Connection) -> Result<(), String> {
    let path = connection.path().unwrap_or_default().to_owned();
    let loaded = Arc::new(OnceLock::<Arc<Index>>::new());
    let chart = move || -> rusqlite::Result<Arc<Index>> {
        if let Some(index) = loaded.get() {
            return Ok(index.clone());
        }
        let found = if path.is_empty() {
            Arc::default()
        } else {
            index(&Connection::open_with_flags(
                &path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?)?
        };
        Ok(loaded.get_or_init(|| found).clone())
    };
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    let artists = chart.clone();
    connection
        .create_scalar_function("aurora_hot_artist", 1, flags, move |context| {
            let artist = context.get::<Option<String>>(0)?.unwrap_or_default();
            Ok(artists()?.has_artist(&artist))
        })
        .and_then(|()| {
            connection.create_scalar_function("aurora_hot_peak", 2, flags, move |context| {
                let artist = context.get::<Option<String>>(0)?.unwrap_or_default();
                let title = context.get::<Option<String>>(1)?.unwrap_or_default();
                Ok(chart()?.peak(&artist, &title))
            })
        })
        .map_err(|error| format!("Could not prepare hot: search: {error}"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Published charts with a few Hot 100 songs.
    pub(crate) const CHARTS: &str = "
        CREATE TABLE published_chart_books (id INTEGER, chart TEXT, book TEXT, row_count INTEGER);
        INSERT INTO published_chart_books VALUES
          (1, 'Billboard Hot 100', '1969_us_singles', 6), (2, 'Radio Songs', '1969_us_singles', 1);
        CREATE TABLE published_chart_entries (book_id INTEGER, artist TEXT, title TEXT, position INTEGER, peak_position TEXT);
        INSERT INTO published_chart_entries VALUES
          (1, 'The Beatles', 'Come Together / Something', 3, '1'),
          (1, 'Mike + The Mechanics', 'Silent Running (On Dangerous Ground)', 6, ''),
          (1, 'Andy Gibb & Olivia Newton-John', 'I Can''t Help It', 12, ''),
          (1, 'Artist', 'Song', 40, ''),
          (1, 'Artist', 'Song', 7, ''),
          (1, 'Artist', 'Other (Live)', 2, ''),
          (2, 'Artist', 'Song', 1, '1');";

    #[test]
    fn peaks_follow_chart_info_matching_and_split_double_a_sides() {
        let connection = Connection::open_in_memory().unwrap();
        assert!(load(&connection).unwrap().exact.is_empty());
        connection.execute_batch(CHARTS).unwrap();
        let index = load(&connection).unwrap();
        for (artist, title, peak) in [
            ("Artist", "Song", Some(7)),
            ("ARTIST", "Song (Remastered)", Some(7)),
            ("Artist", "Other", None),
            ("Someone Else", "Song", None),
            ("Beatles", "Something", Some(1)),
            ("The Beatles", "Come Together (Remastered 2009)", Some(1)),
            ("Mike & The Mechanics", "Silent Running", Some(6)),
            (
                "Andy Gibb with Olivia Newton-John",
                "I Can't Help It",
                Some(12),
            ),
        ] {
            assert_eq!(index.peak(artist, title), peak, "{artist} - {title}");
            assert!(peak.is_none() || index.has_artist(artist), "{artist}");
        }
        assert!(!index.has_artist("Someone Else"));
    }

    #[test]
    fn a_new_import_replaces_the_cached_chart() {
        let directory = tempfile::tempdir().unwrap();
        let connection = Connection::open(directory.path().join("catalog.sqlite3")).unwrap();
        connection.execute_batch(CHARTS).unwrap();
        assert_eq!(index(&connection).unwrap().peak("New", "Hit"), None);
        connection
            .execute_batch(
                "INSERT INTO published_chart_books VALUES (3, 'Billboard Hot 100', '1970_us_singles', 1);
                 INSERT INTO published_chart_entries VALUES (3, 'New', 'Hit', 1, '');",
            )
            .unwrap();
        assert_eq!(index(&connection).unwrap().peak("New", "Hit"), Some(1));
    }
}
