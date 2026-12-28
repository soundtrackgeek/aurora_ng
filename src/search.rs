//! Aurora's catalog search language, used to filter albums.
//!
//! Ported from Aurora (`src-tauri/src/catalog.rs`) so the same queries give
//! the same albums. `docs/search.md` in Aurora describes the language. Aurora NG
//! reads the catalog only, so Aurora's pending edits and audio analysis
//! (`sonic:`) are not part of it. `sound:` reads Aurora's sound descriptors
//! (see `sound.rs`).

use rusqlite::{Connection, params_from_iter, types::Value};
use std::collections::HashSet;

const MAX_TERMS: usize = 32;
const MAX_ALTERNATIVES: usize = 32;
pub const MAX_QUERY_CHARS: usize = 256;

/// The canonical genres `genre:scores` stands for.
pub const SCORE_GENRES: [&str; 13] = [
    "action",
    "animation",
    "comedy",
    "documentary",
    "drama",
    "fantasy",
    "horror",
    "sci-fi",
    "thriller",
    "tv",
    "video game",
    "western",
    "anime",
];

/// Columns an exact value without a field is compared with.
const EXACT_TEXT_COLUMNS: [&str; 6] = [
    "display_artist",
    "album_artist_display",
    "album",
    "canonical_genre",
    "publisher",
    "title",
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Extended {
    Dissolved,
    Founded,
    Dead,
    Born,
    Minutes,
    AlbumRating,
    /// `rank:`: the Rank on the album card, among the fully rated albums of
    /// its year and pool (see `library::assign_ranks`), provisional or final.
    Rank,
    /// `frank:`: only a final Rank, once every track is rated.
    FinalRank,
    /// `arank:`: the album's Rank among its artist's fully rated albums
    /// in the same pool, provisional or final (shown on the cover once at least one track is rated).
    ArtistRank,
    /// `afrank:`: only a final artist Rank, once every track is rated.
    FinalArtistRank,
    Billboard,
    Uk,
    Vg,
    Ti,
    Nt,
    /// `sbb:`, `suk:`, `svg:`, `sti:` and `snt:`: albums with a track that charted as
    /// a single in that range.
    SingleBillboard,
    SingleUk,
    SingleVg,
    SingleTi,
    SingleNt,
    /// `hot:`: albums with a track whose best week on the Billboard Hot 100 is
    /// in that range (see `hot_100`).
    Hot100,
}

impl Extended {
    /// The tracks column holding a singles chart's rank.
    fn single_column(self) -> Option<&'static str> {
        match self {
            Self::SingleBillboard => Some("billboard_single_rank"),
            Self::SingleUk => Some("official_uk_rank"),
            Self::SingleVg => Some("vg_lista_rank"),
            Self::SingleTi => Some("ti_i_skuddet_rank"),
            Self::SingleNt => Some("norsktoppen_rank"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ScoreCreditRole {
    Actor,
    Director,
    Writer,
    Screenplay,
    Creator,
}

impl ScoreCreditRole {
    fn sql_filter(self, alias: &str) -> String {
        match self {
            Self::Actor => format!("{alias}.role_group = 'actor'"),
            Self::Director => format!("{alias}.role_group = 'director'"),
            Self::Writer => format!("{alias}.role_group = 'writer'"),
            Self::Screenplay => {
                format!("{alias}.role_group = 'writer' AND lower({alias}.job) = 'screenplay'")
            }
            Self::Creator => format!("{alias}.role_group = 'creator'"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Field {
    Any,
    Artist,
    AlbumArtist,
    Album,
    Genre,
    Year,
    ReleaseYear,
    Publisher,
    Country,
    Title,
    Completeness,
    Love,
    Single,
    Sonic,
    Sound,
    Vibe,
    ScoreCredit(ScoreCreditRole),
    Book,
    Extended(Extended),
}

impl Field {
    fn column(self) -> Option<&'static str> {
        match self {
            Self::Artist => Some("display_artist"),
            Self::AlbumArtist => Some("album_artist_display"),
            Self::Album => Some("album"),
            Self::Genre => Some("canonical_genre"),
            Self::Publisher => Some("publisher"),
            Self::Title => Some("title"),
            _ => None,
        }
    }

    fn parse(name: &str) -> Option<Self> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "dissolved" => Self::Extended(Extended::Dissolved),
            "founded" => Self::Extended(Extended::Founded),
            "dead" => Self::Extended(Extended::Dead),
            "born" => Self::Extended(Extended::Born),
            "minutes" => Self::Extended(Extended::Minutes),
            "ar" => Self::Extended(Extended::AlbumRating),
            "rank" => Self::Extended(Extended::Rank),
            "frank" => Self::Extended(Extended::FinalRank),
            "arank" => Self::Extended(Extended::ArtistRank),
            "afrank" => Self::Extended(Extended::FinalArtistRank),
            "bb" => Self::Extended(Extended::Billboard),
            "uk" => Self::Extended(Extended::Uk),
            "vg" => Self::Extended(Extended::Vg),
            "ti" => Self::Extended(Extended::Ti),
            "nt" => Self::Extended(Extended::Nt),
            "sbb" => Self::Extended(Extended::SingleBillboard),
            "suk" => Self::Extended(Extended::SingleUk),
            "svg" => Self::Extended(Extended::SingleVg),
            "sti" => Self::Extended(Extended::SingleTi),
            "snt" => Self::Extended(Extended::SingleNt),
            "hot" => Self::Extended(Extended::Hot100),
            "artist" => Self::Artist,
            "aartist" => Self::AlbumArtist,
            "album" => Self::Album,
            "genre" => Self::Genre,
            "year" => Self::Year,
            "ryear" => Self::ReleaseYear,
            "publisher" => Self::Publisher,
            "country" => Self::Country,
            "title" => Self::Title,
            "cr" => Self::Completeness,
            "love" => Self::Love,
            "single" | "singles" => Self::Single,
            "sonic" => Self::Sonic,
            "sound" => Self::Sound,
            "vibe" => Self::Vibe,
            "actor" => Self::ScoreCredit(ScoreCreditRole::Actor),
            "director" => Self::ScoreCredit(ScoreCreditRole::Director),
            "writer" => Self::ScoreCredit(ScoreCreditRole::Writer),
            "screenplay" => Self::ScoreCredit(ScoreCreditRole::Screenplay),
            "creator" => Self::ScoreCredit(ScoreCreditRole::Creator),
            "book" => Self::Book,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Match {
    /// A full-text query for word prefixes.
    Prefix(String),
    Exact(String),
    Country {
        value: String,
        exact: bool,
    },
    ScoreGenres,
    Years {
        from: Option<i32>,
        to: Option<i32>,
    },
    Completeness {
        from: Option<u32>,
        to: Option<u32>,
    },
    LovedTracks {
        from: Option<u32>,
        to: Option<u32>,
    },
    Singles {
        from: Option<u32>,
        to: Option<u32>,
    },
    Extended {
        field: Extended,
        from: Option<f64>,
        to: Option<f64>,
        present: Option<bool>,
    },
    /// A sound descriptor's label index.
    Sound(u8),
    /// A normalized description; the best-fitting 2% of albums.
    Vibe(String),
    /// TMDB score credit person match (actor, director, writer, screenplay, creator).
    ScoreCredit {
        role: ScoreCreditRole,
        value: String,
        exact: bool,
    },
    /// TMDB `based_on_book` match (`book:yes` / `book:no`).
    BasedOnBook(bool),
}

#[derive(Clone, Debug, PartialEq)]
struct Alternative {
    field: Field,
    matcher: Match,
}

/// Alternatives joined by OR; the whole group may be negated.
#[derive(Clone, Debug, PartialEq)]
struct Group {
    negated: bool,
    alternatives: Vec<Alternative>,
}

/// A parsed query: every group must match.
#[derive(Clone, Debug, PartialEq)]
pub struct Search {
    groups: Vec<Group>,
}

impl Search {
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// Every `vibe:` description, in order; `sort:vibe` uses the first.
    pub fn vibes(&self) -> Vec<&str> {
        let mut vibes = Vec::new();
        for alternative in self.groups.iter().flat_map(|group| &group.alternatives) {
            if let Match::Vibe(text) = &alternative.matcher
                && !vibes.contains(&text.as_str())
            {
                vibes.push(text.as_str());
            }
        }
        vibes
    }
}

// ── Parsing ─────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
enum Operator {
    And,
    Or,
    Not,
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Text(String),
    Operator(Operator),
}

fn push_text(tokens: &mut Vec<Token>, value: &str) {
    let value = value.trim();
    if !value.is_empty() {
        tokens.push(Token::Text(value.to_owned()));
    }
}

/// Splits on commas and the uppercase words AND, OR and NOT, outside quotes.
fn tokenize(input: &str) -> Result<Vec<Token>, String> {
    let characters: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut value = String::new();
    let mut quoted = false;
    let mut index = 0;

    while index < characters.len() {
        let character = characters[index];
        if character == '"' {
            quoted = !quoted;
            value.push(character);
            index += 1;
            continue;
        }
        if !quoted && character == ',' {
            push_text(&mut tokens, &value);
            value.clear();
            tokens.push(Token::Operator(Operator::And));
            index += 1;
            continue;
        }
        let at_word_start =
            index == 0 || characters[index - 1].is_whitespace() || characters[index - 1] == ',';
        if !quoted && at_word_start && character.is_ascii_alphabetic() {
            let mut end = index;
            while end < characters.len() && characters[end].is_ascii_alphabetic() {
                end += 1;
            }
            let at_word_end = end == characters.len()
                || characters[end].is_whitespace()
                || characters[end] == ',';
            if at_word_end {
                let word: String = characters[index..end].iter().collect();
                let operator = match word.as_str() {
                    "AND" => Some(Operator::And),
                    "OR" => Some(Operator::Or),
                    "NOT" => Some(Operator::Not),
                    _ => None,
                };
                if let Some(operator) = operator {
                    push_text(&mut tokens, &value);
                    value.clear();
                    tokens.push(Token::Operator(operator));
                    index = end;
                    continue;
                }
            }
        }
        value.push(character);
        index += 1;
    }

    if quoted {
        return Err("Search quotes are not closed.".to_owned());
    }
    push_text(&mut tokens, &value);
    Ok(tokens)
}

/// A second field needs its own clause. Ignore colons inside quoted values.
fn missing_clause_separator(clause: &str) -> Option<&str> {
    let (field, value) = split_field(clause)?;
    if !value.starts_with('"')
        && !matches!(
            field,
            Field::Extended(_)
                | Field::Year
                | Field::ReleaseYear
                | Field::Completeness
                | Field::Love
                | Field::Single
                | Field::Sound
        )
    {
        return None;
    }
    let mut quoted = false;
    for (index, character) in value.char_indices() {
        if character == '"' {
            quoted = !quoted;
        }
        if !quoted && character.is_whitespace() {
            let rest = value[index..].trim_start();
            if let Some((name, _)) = rest.split_once([':', '='])
                && Field::parse(name.trim_start_matches('-')).is_some()
            {
                return Some(name);
            }
        }
    }
    None
}

/// `field:value` or `field=value`, when the part before the separator is a field.
fn split_field(value: &str) -> Option<(Field, &str)> {
    let (separator, _) = value
        .char_indices()
        .find(|(_, character)| matches!(character, ':' | '='))?;
    let field = Field::parse(&value[..separator])?;
    Some((field, value[separator + 1..].trim()))
}

fn parse_extended(field: Extended, value: &str) -> Result<Match, String> {
    use Extended::*;
    if (matches!(
        field,
        Dissolved | Dead | Billboard | Uk | Vg | Ti | Nt | Hot100
    ) || field.single_column().is_some())
        && matches!(value.to_ascii_lowercase().as_str(), "yes" | "no")
    {
        return Ok(Match::Extended {
            field,
            from: None,
            to: None,
            present: Some(value.eq_ignore_ascii_case("yes")),
        });
    }
    let number = |raw: &str| -> Result<f64, String> {
        let n = raw.parse::<f64>().map_err(|_| {
            "Search requires a number, range, or supported yes/no value.".to_owned()
        })?;
        let valid = n.is_finite()
            && n >= 0.0
            && match field {
                AlbumRating => n <= 5.0,
                Minutes => true,
                Dissolved | Founded | Dead | Born => {
                    n.fract() == 0.0 && (1.0..=9999.0).contains(&n)
                }
                _ => n.fract() == 0.0 && (1.0..=i32::MAX as f64).contains(&n),
            };
        if valid {
            Ok(n)
        } else {
            Err("Search bound is outside the supported range.".to_owned())
        }
    };
    let (from, to) = if let Some((from, to)) = value.split_once("..") {
        (
            (!from.is_empty()).then(|| number(from)).transpose()?,
            (!to.is_empty()).then(|| number(to)).transpose()?,
        )
    } else {
        let n = number(value)?;
        (Some(n), Some(n))
    };
    if (from.is_none() && to.is_none()) || matches!((from, to), (Some(a), Some(b)) if a > b) {
        return Err("Search range needs an ordered lower or upper bound.".to_owned());
    }
    Ok(Match::Extended {
        field,
        from,
        to,
        present: None,
    })
}

fn number_label(field: Field) -> &'static str {
    match field {
        Field::Completeness => "cr",
        Field::Single => "single",
        _ => "love",
    }
}

fn parse_number(value: &str, field: Field) -> Result<u32, String> {
    let invalid = match field {
        Field::Completeness => "cr bounds must be whole percentages from 0 through 100.".to_owned(),
        field => format!(
            "{} bounds must be non-negative whole track counts.",
            number_label(field)
        ),
    };
    let parsed = value.trim().parse::<u32>().map_err(|_| invalid.clone())?;
    if field != Field::Completeness || parsed <= 100 {
        Ok(parsed)
    } else {
        Err(invalid)
    }
}

/// `cr:85` is exact (85% only; use `cr:..85` or `cr:0..85` for 0–85%); `love:1`
/// and `single:1` mean one or more; `0` means none.
fn parse_number_range(value: &str, field: Field) -> Result<(Option<u32>, Option<u32>), String> {
    let value = value.trim();
    let name = number_label(field);
    let Some((raw_from, raw_to)) = value.split_once("..") else {
        let number = parse_number(value, field)?;
        return match field {
            Field::Completeness => Ok((Some(number), Some(number))),
            _ if number == 0 => Ok((Some(0), Some(0))),
            _ if number == 1 => Ok((Some(1), None)),
            _ => Err(format!(
                "{name} must be 0, 1, or an inclusive range such as {name}:1..3."
            )),
        };
    };
    if raw_to.contains("..") {
        return Err(format!(
            "{name} range must use one '..', for example {name}:1..3."
        ));
    }
    let from = (!raw_from.trim().is_empty())
        .then(|| parse_number(raw_from, field))
        .transpose()?;
    let to = (!raw_to.trim().is_empty())
        .then(|| parse_number(raw_to, field))
        .transpose()?;
    if from.is_none() && to.is_none() {
        return Err(format!("{name} range needs a starting or ending number."));
    }
    if from.zip(to).is_some_and(|(from, to)| from > to) {
        return Err(format!(
            "{name} range must start at or before its ending number."
        ));
    }
    Ok((from, to))
}

/// Every word becomes a quoted FTS5 prefix, like `album : "love"*`.
fn prefix_query(input: &str, column: Option<&str>, terms: &mut usize) -> Result<String, String> {
    let mut parts = Vec::new();
    for word in input
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        if *terms >= MAX_TERMS {
            return Err(format!("Search can contain at most {MAX_TERMS} words."));
        }
        *terms += 1;
        let bounded: String = word.chars().take(64).collect();
        let prefix = format!("\"{}\"*", bounded.replace('"', "\"\""));
        parts.push(match column {
            Some(column) => format!("{column} : {prefix}"),
            None => prefix,
        });
    }
    if parts.is_empty() {
        return Err("Search needs a word or an exact quoted value.".to_owned());
    }
    Ok(parts.join(" AND "))
}

fn parse_year(value: &str, field: &str) -> Result<i32, String> {
    let year = value
        .trim()
        .parse::<i32>()
        .map_err(|_| format!("{field} must be a year between 1000 and 2999."))?;
    if !(1000..=2999).contains(&year) {
        return Err(format!("{field} must be a year between 1000 and 2999."));
    }
    Ok(year)
}

fn parse_year_range(value: &str, field: &str) -> Result<(Option<i32>, Option<i32>), String> {
    let value = value.trim();
    let Some((raw_from, raw_to)) = value.split_once("..") else {
        let year = parse_year(value, field)?;
        return Ok((Some(year), Some(year)));
    };
    if raw_to.contains("..") {
        return Err(format!(
            "{field} range must use one '..', for example {field}:1985..1987."
        ));
    }
    let from = (!raw_from.trim().is_empty())
        .then(|| parse_year(raw_from, field))
        .transpose()?;
    let to = (!raw_to.trim().is_empty())
        .then(|| parse_year(raw_to, field))
        .transpose()?;
    if from.is_none() && to.is_none() {
        return Err(format!("{field} range needs a starting or ending year."));
    }
    if from.zip(to).is_some_and(|(from, to)| from > to) {
        return Err(format!(
            "{field} range must start at or before its ending year."
        ));
    }
    Ok((from, to))
}

/// The value inside quotes, or `None` for an unquoted value.
fn exact_value(value: &str) -> Result<Option<String>, String> {
    let value = value.trim();
    let starts = value.starts_with('"');
    let ends = value.len() > 1 && value.ends_with('"');
    if starts != ends || (!starts && value.contains('"')) {
        return Err("Quotes must wrap one complete search value.".to_owned());
    }
    if !starts {
        return Ok(None);
    }
    let exact = value[1..value.len() - 1].trim();
    if exact.is_empty() {
        return Err("Exact search quotes cannot be empty.".to_owned());
    }
    Ok(Some(exact.replace("\"\"", "\"")))
}

pub fn parse(input: &str) -> Result<Search, String> {
    if input.chars().count() > MAX_QUERY_CHARS {
        return Err(format!(
            "Search can be at most {MAX_QUERY_CHARS} characters."
        ));
    }
    let mut groups = Vec::new();
    let mut current: Option<Group> = None;
    let mut inherited_field = None;
    let mut pending_not = false;
    let mut after_or = false;
    let mut terms = 0;
    let mut alternatives = 0;

    for token in tokenize(input)? {
        match token {
            Token::Text(raw) => {
                let mut raw = raw.trim();
                let negative = raw.starts_with('-');
                if negative {
                    raw = raw[1..].trim();
                    if raw.is_empty() {
                        return Err("Negative search needs a value after '-'.".to_owned());
                    }
                    if current.is_some() {
                        return Err(
                            "Use a comma, AND, or NOT before a negative '-' clause.".to_owned()
                        );
                    }
                }
                if current.is_none() {
                    current = Some(Group {
                        negated: pending_not || negative,
                        alternatives: Vec::new(),
                    });
                    pending_not = false;
                }

                if let Some(field) = missing_clause_separator(raw) {
                    return Err(format!("Add AND or a comma before {field}:."));
                }

                // Alternatives after OR use the field before them.
                let (field, value) = match split_field(raw) {
                    Some((field, value)) => {
                        inherited_field = Some(field);
                        (field, value)
                    }
                    None => (inherited_field.unwrap_or(Field::Any), raw),
                };
                if value.is_empty() {
                    return Err("Search field needs a value.".to_owned());
                }
                let exact = exact_value(value)?;
                let plain = exact.as_deref().unwrap_or(value);
                let matcher = match field {
                    Field::Extended(field) => parse_extended(field, plain)?,
                    Field::Year | Field::ReleaseYear => {
                        let name = if field == Field::Year {
                            "year"
                        } else {
                            "ryear"
                        };
                        let (from, to) = parse_year_range(plain, name)?;
                        Match::Years { from, to }
                    }
                    Field::Genre
                        if exact.is_none()
                            && matches!(
                                value.to_ascii_lowercase().as_str(),
                                "score" | "scores"
                            ) =>
                    {
                        Match::ScoreGenres
                    }
                    Field::Country => match exact {
                        Some(value) => Match::Country { value, exact: true },
                        None => {
                            let words = value
                                .split(|character: char| !character.is_alphanumeric())
                                .filter(|word| !word.is_empty())
                                .count();
                            if words == 0 {
                                return Err(
                                    "Search needs a word or an exact quoted value.".to_owned()
                                );
                            }
                            terms += words;
                            if terms > MAX_TERMS {
                                return Err(format!(
                                    "Search can contain at most {MAX_TERMS} words."
                                ));
                            }
                            Match::Country {
                                value: value.trim().to_owned(),
                                exact: false,
                            }
                        }
                    },
                    Field::Completeness => {
                        let (from, to) = parse_number_range(plain, field)?;
                        Match::Completeness { from, to }
                    }
                    Field::Love => {
                        let (from, to) = parse_number_range(plain, field)?;
                        Match::LovedTracks { from, to }
                    }
                    Field::Single => {
                        let (from, to) = parse_number_range(plain, field)?;
                        Match::Singles { from, to }
                    }
                    Field::Sonic => {
                        return Err(
                            "sonic: needs Aurora's audio analysis, which Aurora NG cannot read yet."
                                .to_owned(),
                        );
                    }
                    Field::Sound => Match::Sound(crate::sound::parse_label(plain)?),
                    Field::Vibe => Match::Vibe(crate::vibe::normalize(plain)?),
                    Field::ScoreCredit(role) => match exact {
                        Some(value) => Match::ScoreCredit {
                            role,
                            value,
                            exact: true,
                        },
                        None => {
                            let words = value
                                .split(|character: char| !character.is_alphanumeric())
                                .filter(|word| !word.is_empty())
                                .count();
                            if words == 0 {
                                return Err(
                                    "Search needs a word or an exact quoted value.".to_owned()
                                );
                            }
                            terms += words;
                            if terms > MAX_TERMS {
                                return Err(format!(
                                    "Search can contain at most {MAX_TERMS} words."
                                ));
                            }
                            Match::ScoreCredit {
                                role,
                                value: value.trim().to_owned(),
                                exact: false,
                            }
                        }
                    },
                    Field::Book => match plain.to_ascii_lowercase().as_str() {
                        "yes" => Match::BasedOnBook(true),
                        "no" => Match::BasedOnBook(false),
                        _ => {
                            return Err(
                                "Use book:yes or book:no to filter scores based on a book."
                                    .to_owned(),
                            );
                        }
                    },
                    _ => match exact {
                        Some(value) => Match::Exact(value),
                        None => Match::Prefix(prefix_query(value, field.column(), &mut terms)?),
                    },
                };
                alternatives += 1;
                if alternatives > MAX_ALTERNATIVES {
                    return Err(format!(
                        "Search can contain at most {MAX_ALTERNATIVES} alternatives."
                    ));
                }
                current
                    .as_mut()
                    .expect("a search value starts a group")
                    .alternatives
                    .push(Alternative { field, matcher });
                after_or = false;
            }
            Token::Operator(Operator::Or) => {
                if current
                    .as_ref()
                    .is_none_or(|group| group.alternatives.is_empty())
                    || after_or
                {
                    return Err("OR needs a search value on both sides.".to_owned());
                }
                after_or = true;
            }
            Token::Operator(Operator::And) => {
                if after_or {
                    return Err("OR needs a search value on both sides.".to_owned());
                }
                groups.extend(current.take());
                inherited_field = None;
                pending_not = false;
            }
            Token::Operator(Operator::Not) => {
                if after_or {
                    return Err("NOT cannot replace a value after OR.".to_owned());
                }
                groups.extend(current.take());
                inherited_field = None;
                if pending_not {
                    return Err("NOT needs one search clause.".to_owned());
                }
                pending_not = true;
            }
        }
    }
    if after_or {
        return Err("OR needs a search value on both sides.".to_owned());
    }
    if pending_not {
        return Err("NOT needs one search clause.".to_owned());
    }
    groups.extend(current);
    Ok(Search { groups })
}

// ── Sorting and grouping ────────────────────────────────────────────────

/// How the cover wall orders its albums. Like Aurora's `sort:`, it does not
/// filter anything.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sort {
    Random,
    /// Oldest first.
    YearAscending,
    /// Newest first.
    YearDescending,
    /// Order added to the library: oldest first (`sort:added..`) or most
    /// recently added first (`sort:..added`).
    Added {
        descending: bool,
    },
    Album {
        descending: bool,
    },
    AlbumArtist {
        descending: bool,
    },
    /// Album Score, highest first (`sort:score` / `sort:score..`) or lowest
    /// first (`sort:..score`). Albums without a score go last either way.
    Score {
        descending: bool,
    },
    /// Final Album Score only (`sort:fscore` / `sort:fscore..` /
    /// `sort:..fscore`): albums still being rated and unrated albums go last.
    FinalScore {
        descending: bool,
    },
    /// The Rank on the album card, 1 first (`sort:rank`), or last first
    /// (`sort:..rank`); equal ranks by Album Score, highest first. Albums
    /// without a Rank go last either way.
    Rank {
        descending: bool,
    },
    /// The same with final ranks only (`sort:frank`): albums still being
    /// rated go last with the unranked ones.
    FinalRank {
        descending: bool,
    },
    /// The album's Rank among its artist's albums, 1 first (`sort:arank`), or
    /// last first (`sort:..arank`); equal ranks by Album Score, highest first.
    /// Albums with no rated tracks go last either way.
    ArtistRank {
        descending: bool,
    },
    /// The same with final artist ranks only (`sort:afrank`): albums still
    /// being rated go last with the unranked ones.
    FinalArtistRank {
        descending: bool,
    },
    /// Best fit to the search's first `vibe:` description first.
    Vibe,
}

/// What `group:` puts the cover wall's albums together by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GroupField {
    Genre,
    AlbumArtist,
    Publisher,
    Country,
    Year,
    Decade,
    Love,
    AlbumRating,
    Sound,
    Actor,
    Director,
    Writer,
    Screenplay,
    Creator,
    Book,
}

impl GroupField {
    /// Text groups go A–Z by default; years oldest first; Love and album
    /// rating highest first.
    fn descending_by_default(self) -> bool {
        matches!(self, Self::Love | Self::AlbumRating)
    }

    fn is_text(self) -> bool {
        matches!(
            self,
            Self::Genre
                | Self::AlbumArtist
                | Self::Publisher
                | Self::Country
                | Self::Sound
                | Self::Actor
                | Self::Director
                | Self::Writer
                | Self::Screenplay
                | Self::Creator
                | Self::Book
        )
    }

    /// Whether this group reads TMDB score credits or book-adaptation status
    /// from the catalog on demand.
    pub fn is_score_credit(self) -> bool {
        matches!(
            self,
            Self::Actor
                | Self::Director
                | Self::Writer
                | Self::Screenplay
                | Self::Creator
                | Self::Book
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallGrouping {
    pub field: GroupField,
    /// Z–A, newest or lowest first, rather than the field's usual order.
    pub descending: bool,
}

/// The `sort:` and `group:` in a query; they arrange the wall and filter
/// nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    pub sort: Option<Sort>,
    pub group: Option<WallGrouping>,
}

const SORT_HELP: &str = "Use sort:random, sort:year.., sort:..year, sort:added.., sort:..added, sort:score, sort:score.., sort:fscore, sort:fscore.., sort:rank, sort:frank, sort:..rank, sort:arank, sort:afrank, sort:..arank, sort:az, sort:za, sort:album az, sort:aartist za or sort:vibe.";
const GROUP_HELP: &str = "Use group:genre, group:aartist, group:publisher, group:country, group:year, group:decade, group:love, group:ar, group:sound, group:actor, group:director, group:writer, group:screenplay, group:creator or group:book.";

fn parse_sort(value: &str, descending: bool) -> Result<Sort, String> {
    Ok(match value {
        "random" => Sort::Random,
        "vibe" => Sort::Vibe,
        "year.." => Sort::YearAscending,
        "..year" => Sort::YearDescending,
        "added.." => Sort::Added { descending: false },
        "..added" => Sort::Added { descending: true },
        "score" | "score.." => Sort::Score { descending: true },
        "..score" => Sort::Score { descending: false },
        "fscore" | "fscore.." => Sort::FinalScore { descending: true },
        "..fscore" => Sort::FinalScore { descending: false },
        "rank" | "rank.." => Sort::Rank { descending: false },
        "..rank" => Sort::Rank { descending: true },
        "frank" | "frank.." => Sort::FinalRank { descending: false },
        "..frank" => Sort::FinalRank { descending: true },
        "arank" | "arank.." => Sort::ArtistRank { descending: false },
        "..arank" => Sort::ArtistRank { descending: true },
        "afrank" | "afrank.." => Sort::FinalArtistRank { descending: false },
        "..afrank" => Sort::FinalArtistRank { descending: true },
        "az" => Sort::Album { descending: false },
        "za" => Sort::Album { descending: true },
        "album" | "albums" => Sort::Album { descending },
        "aartist" => Sort::AlbumArtist { descending },
        "" => return Err(format!("sort: needs a value. {SORT_HELP}")),
        other => return Err(format!("Unknown sort \"{other}\". {SORT_HELP}")),
    })
}

fn group_field(name: &str) -> Option<GroupField> {
    Some(match name {
        "genre" => GroupField::Genre,
        "aartist" => GroupField::AlbumArtist,
        "publisher" => GroupField::Publisher,
        "country" => GroupField::Country,
        "year" => GroupField::Year,
        "decade" => GroupField::Decade,
        "love" => GroupField::Love,
        "ar" => GroupField::AlbumRating,
        "sound" => GroupField::Sound,
        "actor" => GroupField::Actor,
        "director" => GroupField::Director,
        "writer" => GroupField::Writer,
        "screenplay" => GroupField::Screenplay,
        "creator" => GroupField::Creator,
        "book" => GroupField::Book,
        _ => return None,
    })
}

/// `genre`, `genre za`, `year`, `year..`, `..year`: `direction` is the
/// `az`/`za` after a text field.
fn parse_group(value: &str, direction: Option<bool>) -> Result<WallGrouping, String> {
    if value.is_empty() {
        return Err(format!("group: needs a value. {GROUP_HELP}"));
    }
    let unknown = || format!("Unknown group \"{value}\". {GROUP_HELP}");
    let (name, descending) = if let Some(name) = value.strip_suffix("..") {
        (name, Some(false))
    } else if let Some(name) = value.strip_prefix("..") {
        (name, Some(true))
    } else {
        (value, direction)
    };
    let field = group_field(name).ok_or_else(unknown)?;
    // `..` orders numbers; `az`/`za` order text.
    if value.contains("..") && field.is_text() {
        return Err(unknown());
    }
    Ok(WallGrouping {
        field,
        descending: descending.unwrap_or(field.descending_by_default()),
    })
}

/// Takes the `sort:` and `group:` clauses out of a query, wherever they are,
/// and returns the rest of the query with them. `sort:album`,
/// `sort:aartist` and the text groups may be followed by `az` or `za` after
/// a space.
pub fn split_view(input: &str) -> Result<(String, View), String> {
    let is_break = |ch: char| ch.is_whitespace() || ch == ',';
    let mut rest = String::new();
    let mut view = View::default();
    let mut quoted = false;
    let mut ix = 0;
    while let Some(ch) = input[ix..].chars().next() {
        let tail = &input[ix..];
        let at_word_start = input[..ix].chars().next_back().is_none_or(is_break);
        let keyword = ["sort", "group"].into_iter().find(|keyword| {
            tail.get(..keyword.len())
                .is_some_and(|word| word.eq_ignore_ascii_case(keyword))
                && matches!(tail[keyword.len()..].chars().next(), Some(':' | '='))
        });
        let Some(keyword) = keyword.filter(|_| !quoted && at_word_start) else {
            if ch == '"' {
                quoted = !quoted;
            }
            rest.push(ch);
            ix += ch.len_utf8();
            continue;
        };

        let after = &tail[keyword.len() + 1..];
        let end = after.find(is_break).unwrap_or(after.len());
        let value = after[..end].to_ascii_lowercase();
        let mut consumed = keyword.len() + 1 + end;
        // An optional direction after a text value.
        let takes_direction = if keyword == "sort" {
            matches!(value.as_str(), "album" | "albums" | "aartist")
        } else {
            group_field(&value).is_some_and(GroupField::is_text)
        };
        let mut direction = None;
        if takes_direction {
            let next = &after[end..];
            let spaces = next.len() - next.trim_start_matches(char::is_whitespace).len();
            let word_end = next[spaces..]
                .find(is_break)
                .map_or(next.len(), |end| spaces + end);
            direction = match next[spaces..word_end].to_ascii_lowercase().as_str() {
                "az" => Some(false),
                "za" => Some(true),
                _ => None,
            };
            if direction.is_some() {
                consumed += word_end;
            }
        }
        if keyword == "sort" {
            let parsed = parse_sort(&value, direction.unwrap_or(false))?;
            if view.sort.replace(parsed).is_some() {
                return Err("Use one sort: per search.".to_owned());
            }
        } else {
            let parsed = parse_group(&value, direction)?;
            if view.group.replace(parsed).is_some() {
                return Err("Use one group: per search.".to_owned());
            }
        }
        ix += consumed;
    }
    Ok((rest, view))
}

/// A seed for `sort:random`; a new one gives a new draw.
pub fn new_seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish()
}

/// The cover wall's order, as positions in the albums listed artist by
/// artist (each artist's albums oldest first). The sorts are stable, so ties
/// keep that order: same-year albums by artist then title, same titles by
/// artist then year.
pub fn wall_order(artists: &[crate::library::Artist], sort: Sort, seed: u64) -> Vec<usize> {
    let albums: Vec<(&str, &crate::library::Album)> = artists
        .iter()
        .flat_map(|artist| {
            artist
                .albums
                .iter()
                .map(move |album| (artist.sort_key.as_str(), album))
        })
        .collect();
    let mut order: Vec<usize> = (0..albums.len()).collect();
    match sort {
        Sort::Random => shuffle(&mut order, seed),
        Sort::YearAscending | Sort::YearDescending => {
            let newest_first = sort == Sort::YearDescending;
            // Albums without a year go last either way.
            order.sort_by(|&a, &b| match (albums[a].1.year, albums[b].1.year) {
                (Some(a), Some(b)) if newest_first => b.cmp(&a),
                (Some(a), Some(b)) => a.cmp(&b),
                (a, b) => b.is_some().cmp(&a.is_some()),
            });
        }
        Sort::Added { descending } => {
            // Albums without an added order go last either way.
            order.sort_by(|&a, &b| match (albums[a].1.added, albums[b].1.added) {
                (Some(a), Some(b)) if descending => b.cmp(&a),
                (Some(a), Some(b)) => a.cmp(&b),
                (a, b) => b.is_some().cmp(&a.is_some()),
            });
        }
        Sort::Album { descending } => {
            let titles: Vec<String> = albums
                .iter()
                .map(|(_, album)| album.title.to_lowercase())
                .collect();
            order.sort_by(|&a, &b| {
                let order = titles[a].cmp(&titles[b]);
                if descending { order.reverse() } else { order }
            });
        }
        // Already in artist order.
        Sort::AlbumArtist { descending: false } => {}
        Sort::AlbumArtist { descending: true } => {
            order.sort_by(|&a, &b| albums[b].0.cmp(albums[a].0));
        }
        Sort::Score { descending } | Sort::FinalScore { descending } => {
            let final_only = matches!(sort, Sort::FinalScore { .. });
            let score = |album: &crate::library::Album| {
                album
                    .score
                    .filter(|_| !final_only || album.is_fully_rated())
            };
            order.sort_by(|&a, &b| match (score(albums[a].1), score(albums[b].1)) {
                (Some(score_a), Some(score_b)) => {
                    let order = score_a.total_cmp(&score_b);
                    if descending { order.reverse() } else { order }
                }
                (a, b) => b.is_some().cmp(&a.is_some()),
            });
        }
        Sort::Rank { descending }
        | Sort::FinalRank { descending }
        | Sort::ArtistRank { descending }
        | Sort::FinalArtistRank { descending } => {
            let final_only = matches!(sort, Sort::FinalRank { .. } | Sort::FinalArtistRank { .. });
            let artist_rank =
                matches!(sort, Sort::ArtistRank { .. } | Sort::FinalArtistRank { .. });
            let rank = |album: &crate::library::Album| {
                let value = if artist_rank {
                    album.artist_rank
                } else {
                    album.rank
                };
                value
                    .filter(|_| !final_only || album.is_fully_rated())
                    .map(|rank| (rank, album.score.unwrap_or_default()))
            };
            order.sort_by(|&a, &b| match (rank(albums[a].1), rank(albums[b].1)) {
                (Some((rank_a, score_a)), Some((rank_b, score_b))) => {
                    let order = rank_a.cmp(&rank_b).then(score_b.total_cmp(&score_a));
                    if descending { order.reverse() } else { order }
                }
                (a, b) => b.is_some().cmp(&a.is_some()),
            });
        }
        // Best fit first; albums without a score last.
        Sort::Vibe => order.sort_by(|&a, &b| albums[b].1.vibe.cmp(&albums[a].1.vibe)),
    }
    order
}

/// Fisher–Yates with SplitMix64: the same seed always gives the same order.
fn shuffle(order: &mut [usize], seed: u64) {
    let mut state = seed;
    let mut next = || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    for i in (1..order.len()).rev() {
        let j = (next() % (i as u64 + 1)) as usize;
        order.swap(i, j);
    }
}

/// A run of albums on the wall that share a `group:` value, under a header.
#[derive(Clone, Debug, PartialEq)]
pub struct WallGroup {
    pub label: String,
    /// The wall position of the group's first album.
    pub start: usize,
    pub len: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum GroupKey {
    Number(i64),
    Text(String),
}

/// The key and label of one album's group; `None` when it has no value.
fn group_key(
    artist: &crate::library::Artist,
    album: &crate::library::Album,
    field: GroupField,
) -> Option<(GroupKey, String)> {
    let text = |value: Option<&str>| {
        value.map(|value| (GroupKey::Text(value.to_lowercase()), value.to_owned()))
    };
    match field {
        GroupField::Genre => text(album.genre.as_deref()),
        GroupField::AlbumArtist => {
            Some((GroupKey::Text(artist.sort_key.clone()), artist.name.clone()))
        }
        GroupField::Publisher => text(album.publisher.as_deref()),
        GroupField::Country => text(artist.country.as_deref()),
        GroupField::Year => album
            .year
            .map(|year| (GroupKey::Number(year), year.to_string())),
        GroupField::Decade => album.year.map(|year| {
            let decade = year.div_euclid(10) * 10;
            (GroupKey::Number(decade), format!("{decade}s"))
        }),
        GroupField::Love => {
            let loved = album.loved_tracks.unwrap_or(0).max(0);
            let label = match loved {
                0 => "No loved tracks".to_owned(),
                1 => "1 loved track".to_owned(),
                n => format!("{n} loved tracks"),
            };
            Some((GroupKey::Number(loved), label))
        }
        // Half stars: 0–100 in steps of 10.
        GroupField::AlbumRating => album.rating.filter(|&rating| rating > 0).map(|rating| {
            let half_stars = ((rating.min(100) + 5) / 10).max(1);
            let stars = half_stars as f64 / 2.;
            let label = if half_stars == 2 {
                "1 star".to_owned()
            } else {
                format!("{stars} stars")
            };
            (GroupKey::Number(half_stars), label)
        }),
        GroupField::Sound => album
            .sound
            .and_then(crate::sound::label_name)
            .map(|name| (GroupKey::Text(name.to_lowercase()), name.to_owned())),
        GroupField::Actor
        | GroupField::Director
        | GroupField::Writer
        | GroupField::Screenplay
        | GroupField::Creator
        | GroupField::Book => text(album.credit_group.as_deref()),
    }
}

fn missing_label(field: GroupField) -> &'static str {
    match field {
        GroupField::Genre => "No genre",
        GroupField::AlbumArtist => "No album artist",
        GroupField::Publisher => "No publisher",
        GroupField::Country => "No country",
        GroupField::Year | GroupField::Decade => "No year",
        GroupField::Love => "No loved tracks",
        GroupField::AlbumRating => "Not rated",
        GroupField::Sound => "No sound descriptor",
        GroupField::Actor => "No actor",
        GroupField::Director => "No director",
        GroupField::Writer => "No writer",
        GroupField::Screenplay => "No screenplay",
        GroupField::Creator => "No creator",
        GroupField::Book => "No book info",
    }
}

/// Puts the wall's albums together by `group`, keeping the order they are
/// in (`order`, or artist by artist when it is empty) within each group,
/// and lists the groups. Albums without a value go last.
pub fn group_wall(
    artists: &[crate::library::Artist],
    order: Vec<usize>,
    group: WallGrouping,
) -> (Vec<usize>, Vec<WallGroup>) {
    let albums: Vec<_> = artists
        .iter()
        .flat_map(|artist| artist.albums.iter().map(move |album| (artist, album)))
        .collect();
    let mut order = if order.is_empty() {
        (0..albums.len()).collect()
    } else {
        order
    };
    let keys: Vec<Option<(GroupKey, String)>> = albums
        .iter()
        .map(|(artist, album)| group_key(artist, album, group.field))
        .collect();
    order.sort_by(|&a, &b| match (&keys[a], &keys[b]) {
        (Some((a, _)), Some((b, _))) if group.descending => b.cmp(a),
        (Some((a, _)), Some((b, _))) => a.cmp(b),
        (a, b) => b.is_some().cmp(&a.is_some()),
    });

    let mut groups: Vec<WallGroup> = Vec::new();
    let mut previous: Option<Option<&GroupKey>> = None;
    for (position, &album) in order.iter().enumerate() {
        let key = keys[album].as_ref().map(|(key, _)| key);
        if previous == Some(key) {
            if let Some(last) = groups.last_mut() {
                last.len += 1;
            }
            continue;
        }
        previous = Some(key);
        let label = keys[album].as_ref().map_or_else(
            || missing_label(group.field).to_owned(),
            |(_, label)| label.clone(),
        );
        groups.push(WallGroup {
            label,
            start: position,
            len: 1,
        });
    }
    (order, groups)
}

// ── SQL ─────────────────────────────────────────────────────────────────

/// `column >= ? AND column <= ?` for the bounds that are set.
fn range_sql<T: Copy>(
    column: &str,
    from: Option<T>,
    to: Option<T>,
    value: impl Fn(T) -> Value,
    params: &mut Vec<Value>,
) -> String {
    let mut parts = Vec::new();
    if let Some(from) = from {
        params.push(value(from));
        parts.push(format!("{column} >= ?"));
    }
    if let Some(to) = to {
        params.push(value(to));
        parts.push(format!("{column} <= ?"));
    }
    format!("({})", parts.join(" AND "))
}

/// The key Music Library files artist info under: trimmed, lowercase, with
/// Unicode dashes made plain.
pub fn artist_key_sql(field: &str) -> String {
    let normalized = [8208, 8209, 8210, 8211, 8212, 8722]
        .iter()
        .fold(format!("COALESCE({field}, '')"), |expression, codepoint| {
            format!("REPLACE({expression}, CHAR({codepoint}), '-')")
        });
    format!("COALESCE(NULLIF(TRIM(unicode_lower({normalized})), ''), 'unknown')")
}

/// Music Library's published artist identity key when present on `albums`,
/// falling back to `artist_key_sql` so split same-name artists stay distinct
/// while older catalogs behave identically. Matches Aurora's
/// `artist_identity::key_sql`.
pub fn artist_identity_key_sql(field: &str, has_artist_identities: bool) -> String {
    if has_artist_identities {
        format!(
            "COALESCE(NULLIF({}, ''), {})",
            field.replace("album_artist_display", "artist_identity_key"),
            artist_key_sql(field)
        )
    } else {
        artist_key_sql(field)
    }
}

/// Lowercase without accents, so `gunther` finds Günther and `tiesto`
/// Tiësto, like the catalog's word index already does. Same as Aurora's
/// `search_fold`.
pub fn fold(value: &str) -> String {
    use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
    if value.is_ascii() {
        return value.to_ascii_lowercase();
    }
    value
        .to_lowercase()
        .nfd()
        .filter(|character| !is_combining_mark(*character))
        .fold(
            String::with_capacity(value.len()),
            |mut folded, character| {
                match character {
                    'æ' => folded.push_str("ae"),
                    'œ' => folded.push_str("oe"),
                    'ß' => folded.push_str("ss"),
                    'þ' => folded.push_str("th"),
                    'ø' => folded.push('o'),
                    'ð' | 'đ' => folded.push('d'),
                    'ł' => folded.push('l'),
                    'ı' => folded.push('i'),
                    _ => folded.push(character),
                }
                folded
            },
        )
}

/// Whether `value` folds to `folded` (already passed through [`fold`]).
/// ASCII values, most of the catalog, skip allocating.
pub fn fold_eq(value: &str, folded: &str) -> bool {
    if value.is_ascii() {
        value.eq_ignore_ascii_case(folded)
    } else {
        fold(value) == folded
    }
}

/// Whether every whitespace-separated folded word in `folded_words` is a prefix
/// of at least one alphanumeric word in `value`, ignoring case and accents.
pub fn fold_prefix(value: &str, folded_words: &str) -> bool {
    if value.is_ascii() {
        return folded_words.split_whitespace().all(|needle| {
            value
                .split(|character: char| !character.is_ascii_alphanumeric())
                .filter(|word| !word.is_empty())
                .any(|word| {
                    word.len() >= needle.len()
                        && word.as_bytes()[..needle.len()].eq_ignore_ascii_case(needle.as_bytes())
                })
        });
    }
    let folded_value = fold(value);
    folded_words.split_whitespace().all(|needle| {
        folded_value
            .split(|character: char| !character.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .any(|word| word.starts_with(needle))
    })
}

fn folded_words(value: &str) -> String {
    fold(value)
        .split(|character: char| !character.is_alphanumeric())
        .filter(|term| !term.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

const MAX_EXACT_FTS_VARIANTS_PER_TOKEN: usize = 128;
const MAX_EXACT_FTS_TOTAL_VARIANTS: usize = 256;

/// Expands a `fold`ed token back to the non-decomposing Latin characters that
/// SQLite FTS5's `unicode61` tokenizer does not fold (e.g. `ø`, `æ`, `ł`).
/// Returns `None` if expansion would exceed `limit`.
fn exact_fts_token_variants(token: &str, limit: usize) -> Option<Vec<String>> {
    fn expand(rest: &str, current: &mut String, out: &mut Vec<String>, limit: usize) -> bool {
        let Some(ch) = rest.chars().next() else {
            if out.len() >= limit {
                return false;
            }
            out.push(current.clone());
            return true;
        };
        let saved = current.len();
        let singles: &[char] = match ch {
            'o' => &['o', 'ø'],
            'd' => &['d', 'ð', 'đ'],
            'l' => &['l', 'ł'],
            'i' => &['i', 'ı'],
            _ => &[],
        };
        if singles.is_empty() {
            current.push(ch);
            if !expand(&rest[ch.len_utf8()..], current, out, limit) {
                current.truncate(saved);
                return false;
            }
            current.truncate(saved);
        } else {
            for &candidate in singles {
                current.push(candidate);
                if !expand(&rest[ch.len_utf8()..], current, out, limit) {
                    current.truncate(saved);
                    return false;
                }
                current.truncate(saved);
            }
        }
        let digraph = if rest.starts_with("ae") {
            Some('æ')
        } else if rest.starts_with("oe") {
            Some('œ')
        } else if rest.starts_with("ss") {
            Some('ß')
        } else if rest.starts_with("th") {
            Some('þ')
        } else {
            None
        };
        if let Some(folded_char) = digraph {
            current.push(folded_char);
            if !expand(&rest[2..], current, out, limit) {
                current.truncate(saved);
                return false;
            }
            current.truncate(saved);
        }
        true
    }

    let mut current = String::with_capacity(token.len());
    let mut out = Vec::new();
    expand(token, &mut current, &mut out, limit).then_some(out)
}

fn build_exact_fts_query(value: &str, field: Field) -> Option<String> {
    let scope = match field.column() {
        Some(column) => column.to_owned(),
        None => format!("{{{}}}", EXACT_TEXT_COLUMNS.join(" ")),
    };
    let folded = fold(value);
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    for token in folded
        .split(|character: char| !character.is_alphanumeric())
        .filter(|token| !token.is_empty() && token.chars().count() <= 64)
    {
        if !seen.insert(token) {
            continue;
        }
        if let Some(variants) = exact_fts_token_variants(token, MAX_EXACT_FTS_VARIANTS_PER_TOKEN) {
            candidates.push((variants.len(), token.len(), variants));
        }
    }
    if candidates.is_empty() {
        return None;
    }
    // Prefer tokens with fewer variants first, then longer (more selective) tokens.
    candidates.sort_by_key(|(count, len, _)| (*count, std::cmp::Reverse(*len)));
    let mut total_variants = 0;
    let mut clauses = Vec::new();
    for (count, _, variants) in candidates {
        if !clauses.is_empty() && total_variants + count > MAX_EXACT_FTS_TOTAL_VARIANTS {
            break;
        }
        total_variants += count;
        let terms = variants
            .into_iter()
            .map(|variant| format!("\"{variant}\""))
            .collect::<Vec<_>>()
            .join(" OR ");
        clauses.push(format!("{scope} : ({terms})"));
    }
    Some(clauses.join(" AND "))
}

/// Evaluates an exact quoted text search directly against `track_search_fts`
/// content columns without prefix wildcards or random lookups into `tracks`.
/// Returns `None` when the value has no indexable tokens (caller falls back to
/// `track_predicate`).
fn push_exact_fts_predicate(field: Field, value: &str, params: &mut Vec<Value>) -> Option<String> {
    let match_query = build_exact_fts_query(value, field)?;
    let folded = fold(value);
    let column = field.column();
    let single;
    let columns: &[&str] = match &column {
        Some(column) => {
            single = [*column];
            &single
        }
        None => &EXACT_TEXT_COLUMNS[..],
    };
    params.push(Value::Text(match_query));
    let parts: Vec<String> = columns
        .iter()
        .map(|column| {
            params.push(Value::Text(folded.clone()));
            format!("search_fold_eq(TRIM(COALESCE({column}, '')), ?)")
        })
        .collect();
    Some(format!(
        "a.id IN (SELECT album_id FROM track_search_fts WHERE track_search_fts MATCH ? AND album_id IS NOT NULL AND ({}))",
        parts.join(" OR ")
    ))
}

/// Track conditions that are not full-text prefixes.
fn track_predicate(
    alias: &str,
    alternative: &Alternative,
    tables: Tables,
    params: &mut Vec<Value>,
) -> Option<String> {
    match &alternative.matcher {
        Match::Exact(value) => {
            let columns: &[&str] = match alternative.field.column() {
                Some(column) => &[column][..],
                None => &EXACT_TEXT_COLUMNS[..],
            };
            let parts: Vec<String> = columns
                .iter()
                .map(|column| {
                    params.push(Value::Text(fold(value)));
                    format!("search_fold_eq(TRIM(COALESCE({alias}.{column}, '')), ?)")
                })
                .collect();
            Some(format!("({})", parts.join(" OR ")))
        }
        Match::Country { value, exact } => {
            let key = artist_identity_key_sql(
                &format!("{alias}.album_artist_display"),
                tables.artist_identities,
            );
            let normalized = value.trim().to_lowercase();
            let condition = if *exact {
                params.push(Value::Text(normalized.clone()));
                params.push(Value::Text(normalized));
                "(unicode_lower(TRIM(COALESCE(origin.country_name, ''))) = ? OR unicode_lower(TRIM(COALESCE(origin.country_code, ''))) = ?)".to_owned()
            } else {
                normalized
                    .split(|character: char| !character.is_alphanumeric())
                    .filter(|word| !word.is_empty())
                    .map(|word| {
                        let pattern = format!("% {}%", escape_like(word));
                        params.push(Value::Text(pattern.clone()));
                        params.push(Value::Text(pattern));
                        "((' ' || unicode_lower(REPLACE(TRIM(COALESCE(origin.country_name, '')), '-', ' '))) LIKE ? ESCAPE '\\' OR (' ' || unicode_lower(TRIM(COALESCE(origin.country_code, '')))) LIKE ? ESCAPE '\\')".to_owned()
                    })
                    .collect::<Vec<_>>()
                    .join(" AND ")
            };
            Some(format!(
                "EXISTS (SELECT 1 FROM musicbrainz_artist_origin_countries AS origin WHERE origin.local_artist_key = {key} AND ({condition}))"
            ))
        }
        Match::ScoreGenres => {
            let placeholders: Vec<&str> = SCORE_GENRES
                .iter()
                .map(|genre| {
                    params.push(Value::Text((*genre).to_owned()));
                    "?"
                })
                .collect();
            Some(format!(
                "LOWER(TRIM(COALESCE({alias}.canonical_genre, ''))) IN ({})",
                placeholders.join(", ")
            ))
        }
        Match::Years { from, to } => {
            let column = if alternative.field == Field::Year {
                "year"
            } else {
                "release_year"
            };
            if from == to {
                params.push(Value::Integer(i64::from(from.expect("one year"))));
                return Some(format!("{alias}.{column} = ?"));
            }
            Some(range_sql(
                &format!("{alias}.{column}"),
                *from,
                *to,
                |year| Value::Integer(i64::from(year)),
                params,
            ))
        }
        _ => None,
    }
}

/// Conditions on the album's own totals.
fn album_predicate(
    alias: &str,
    matcher: &Match,
    tables: Tables,
    params: &mut Vec<Value>,
) -> Option<String> {
    let count = |n: u32| Value::Integer(i64::from(n));
    match matcher {
        // Without Aurora's descriptors no album has one.
        Match::Sound(_) if !tables.sound => Some("0".to_owned()),
        Match::Sound(label) => {
            params.push(Value::Integer(1 << label));
            Some(format!(
                "(COALESCE((SELECT sound_album.mask FROM sound.sound_albums AS sound_album WHERE sound_album.album_id = {alias}.id), 0) & ?) != 0"
            ))
        }
        // Scored before the query runs (`album_ids`).
        Match::Vibe(text) => Some(format!(
            "{} IS NOT NULL",
            crate::vibe::album_sql(text, &format!("{alias}.id"))
        )),
        Match::ScoreCredit { .. } | Match::BasedOnBook(_) if !tables.score_credits => {
            Some("0".to_owned())
        }
        Match::ScoreCredit { role, value, exact } => {
            let role_filter = role.sql_filter("credit");
            let name_match = if *exact {
                params.push(Value::Text(fold(value)));
                "search_fold_eq(TRIM(COALESCE(credit.person_name, '')), ?)"
            } else {
                params.push(Value::Text(folded_words(value)));
                "search_fold_prefix(COALESCE(credit.person_name, ''), ?)"
            };
            Some(format!(
                "{alias}.id IN (SELECT credit.album_id FROM tmdb_score_credits AS credit JOIN tmdb_score_matches AS score_match ON score_match.album_id = credit.album_id WHERE score_match.status = 'matched' AND {role_filter} AND {name_match})"
            ))
        }
        Match::BasedOnBook(yes) => {
            params.push(Value::Integer(i64::from(*yes)));
            Some(format!(
                "{alias}.id IN (SELECT score_match.album_id FROM tmdb_score_matches AS score_match WHERE score_match.status = 'matched' AND score_match.based_on_book = ?)"
            ))
        }
        // Stored as a fraction, 0–1.
        Match::Completeness { from, to } => Some(range_sql(
            &format!("{alias}.rating_completeness"),
            *from,
            *to,
            |percent| Value::Real(f64::from(percent) / 100.0),
            params,
        )),
        Match::LovedTracks { from, to } => Some(range_sql(
            &format!("{alias}.loved_tracks"),
            *from,
            *to,
            count,
            params,
        )),
        Match::Singles { from, to } => {
            // Catalogs from before Music Library knew singles have none.
            let is_single = if tables.singles {
                "EXISTS (SELECT 1 FROM track_singles AS single WHERE single.confidence = 'confirmed' \
                 AND single.artist_key = lower(trim(single_track.album_artist_display)) \
                 AND single.track_key = lower(trim(single_track.title)))"
            } else {
                "0"
            };
            let column = format!(
                "(SELECT COUNT(*) FROM tracks AS single_track WHERE single_track.album_id = {alias}.id AND {is_single})"
            );
            Some(range_sql(&column, *from, *to, count, params))
        }
        _ => None,
    }
}

/// Artist lifespans, length, album rating and chart ranks.
fn extended_predicate(
    alias: &str,
    matcher: &Match,
    tables: Tables,
    params: &mut Vec<Value>,
) -> Option<String> {
    use Extended::*;
    let Match::Extended {
        field,
        from,
        to,
        present,
    } = matcher
    else {
        return None;
    };
    let real = |n: f64| Value::Real(n);
    if matches!(field, Dissolved | Founded | Dead | Born) {
        let kind = if matches!(field, Dead | Born) {
            "Person"
        } else {
            "Group"
        };
        let key = artist_identity_key_sql(
            &format!("{alias}.album_artist_display"),
            tables.artist_identities,
        );
        let condition = match present {
            Some(true) => {
                "(i.life_ended = 1 OR NULLIF(TRIM(i.life_end_date), '') IS NOT NULL)".to_owned()
            }
            Some(false) => {
                "(i.life_ended = 0 AND NULLIF(TRIM(i.life_end_date), '') IS NULL)".to_owned()
            }
            None => {
                let date = if matches!(field, Born | Founded) {
                    "i.life_begin_date"
                } else {
                    "i.life_end_date"
                };
                format!(
                    "substr({date}, 1, 4) GLOB '[0-9][0-9][0-9][0-9]' AND {}",
                    range_sql(
                        &format!("CAST(substr({date}, 1, 4) AS INTEGER)"),
                        *from,
                        *to,
                        real,
                        params
                    )
                )
            }
        };
        return Some(format!(
            "EXISTS (SELECT 1 FROM musicbrainz_artist_infos AS i WHERE i.local_artist_key = {key} AND i.artist_type = '{kind}' COLLATE NOCASE AND {condition})"
        ));
    }
    if let Some(rank) = field.single_column() {
        // A track of the album charted as a single in the range; `no` means
        // none of its tracks charted at all.
        let column = format!("chart_track.{rank}");
        let condition = match present {
            Some(_) => format!("COALESCE({column}, 0) > 0"),
            None => {
                let range = range_sql(&column, *from, *to, real, params);
                format!("COALESCE(({column} > 0 AND {range}), 0)")
            }
        };
        let exists = format!(
            "EXISTS (SELECT 1 FROM tracks AS chart_track WHERE chart_track.album_id = {alias}.id AND {condition})"
        );
        return Some(if *present == Some(false) {
            format!("NOT {exists}")
        } else {
            exists
        });
    }
    if *field == Hot100 {
        params.push(real(from.unwrap_or(1.0)));
        params.push(real(to.unwrap_or(f64::from(i32::MAX))));
        let not = if *present == Some(false) { "NOT " } else { "" };
        return Some(format!(
            "{alias}.id {not}IN {}",
            crate::hot_100::tracks_sql("album_id")
        ));
    }
    if matches!(field, Rank | FinalRank | ArtistRank | FinalArtistRank) {
        // Older catalogs have no `rated_tracks`: nothing is ranked against, so
        // no album has a Rank.
        if !tables.rated_tracks {
            return Some("0".to_owned());
        }
        let (rank, query) = match field {
            Rank => ("ranked.album_rank", ranks_sql()),
            FinalRank => ("ranked.final_rank", ranks_sql()),
            ArtistRank => (
                "ranked.artist_rank",
                artist_ranks_sql(tables.artist_identities),
            ),
            FinalArtistRank => (
                "ranked.final_artist_rank",
                artist_ranks_sql(tables.artist_identities),
            ),
            _ => unreachable!(),
        };
        let condition = range_sql(rank, *from, *to, real, params);
        return Some(format!(
            "{alias}.id IN (SELECT ranked.album_id FROM ({query}) AS ranked WHERE {condition})"
        ));
    }
    // Songs-only charts have no album ranks.
    if matches!(field, Ti | Nt) {
        return Some("0".to_owned());
    }
    let column = match field {
        Minutes => format!("{alias}.total_seconds / 60.0"),
        AlbumRating => format!(
            "COALESCE({alias}.effective_album_rating, {alias}.calculated_album_rating, {alias}.album_rating) / 20.0"
        ),
        Billboard => format!("{alias}.billboard_rank"),
        Uk => format!("{alias}.official_uk_rank"),
        Vg => format!("{alias}.vg_lista_rank"),
        _ => unreachable!("handled above"),
    };
    Some(match present {
        Some(true) => format!("COALESCE({column}, 0) > 0"),
        Some(false) => format!("COALESCE({column}, 0) <= 0"),
        None => {
            let range = range_sql(&column, *from, *to, real, params);
            if matches!(field, Billboard | Uk | Vg) {
                format!("COALESCE(({column} > 0 AND {range}), 0)")
            } else {
                format!("COALESCE({range}, 0)")
            }
        }
    })
}

/// Which optional tables the connection has.
#[derive(Clone, Copy)]
struct Tables {
    /// Music Library's official singles.
    singles: bool,
    /// Aurora's sound descriptors, attached as `sound`.
    sound: bool,
    /// `albums.rated_tracks`, which makes a Rank final.
    rated_tracks: bool,
    /// `albums.artist_identity_key`, which separates same-name artists.
    artist_identities: bool,
    /// Music Library's TMDB score matches and credits.
    score_credits: bool,
}

/// `library::rank_pool` in SQL, for the albums aliased `ranked_album`: 1 for
/// scores, 2 for soundtracks and 0 for everything else.
fn rank_pool_sql() -> String {
    let genre = "lower(trim(COALESCE(ranked_album.canonical_genre, '')))";
    let scores = SCORE_GENRES
        .iter()
        .map(|genre| format!("'{genre}'"))
        .collect::<Vec<_>>()
        .join(", ");
    format!("CASE WHEN {genre} = 'soundtrack' THEN 2 WHEN {genre} IN ({scores}) THEN 1 ELSE 0 END")
}

/// `album_id`, `album_rank` and `final_rank` for every album with an Album
/// Score and a year, as `library::assign_ranks` gives them: `album_rank` is one
/// more than the fully rated albums of its year and pool with a higher score
/// (none when its pool has no fully rated album yet), and `final_rank` the same
/// once every track is rated. Equal scores share a rank (1, 2, 2, 4).
fn ranks_sql() -> String {
    let pool = rank_pool_sql();
    // EXCLUDE GROUP leaves out the album and its equal scores: the fully rated
    // albums that remain all score higher.
    format!(
        "SELECT album_id, album_rank, CASE WHEN complete THEN album_rank END AS final_rank \
         FROM (SELECT album_id, complete, \
             CASE WHEN SUM(complete) OVER (PARTITION BY year, pool) > 0 \
               THEN 1 + COALESCE(SUM(complete) OVER (PARTITION BY year, pool ORDER BY album_score DESC \
                 RANGE BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW EXCLUDE GROUP), 0) END AS album_rank \
           FROM (SELECT ranked_album.id AS album_id, ranked_album.year AS year, \
               ranked_album.album_score AS album_score, \
               COALESCE(ranked_album.total_tracks > 0 AND ranked_album.rated_tracks >= ranked_album.total_tracks, 0) AS complete, \
               {pool} AS pool \
             FROM albums AS ranked_album \
             WHERE ranked_album.year IS NOT NULL AND ranked_album.album_score IS NOT NULL))"
    )
}

/// `album_id`, `artist_rank` and `final_artist_rank` for every album with an
/// Album Score and at least one rated track, matching `library::assign_ranks`:
/// `artist_rank` is one more than the artist's fully rated albums with a higher
/// Album Score (across all years, in the same pool), and `final_artist_rank` is the
/// same once every track is rated. Equal scores share a rank (1, 2, 2, 4).
fn artist_ranks_sql(has_artist_identities: bool) -> String {
    let artist_key =
        artist_identity_key_sql("ranked_album.album_artist_display", has_artist_identities);
    let pool = rank_pool_sql();
    format!(
        "SELECT album_id, artist_rank, CASE WHEN complete THEN artist_rank END AS final_artist_rank \
         FROM (SELECT album_id, complete, \
             1 + COALESCE(SUM(complete) OVER (PARTITION BY artist_key, pool ORDER BY album_score DESC \
               RANGE BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW EXCLUDE GROUP), 0) AS artist_rank \
           FROM (SELECT ranked_album.id AS album_id, \
               {artist_key} AS artist_key, \
               {pool} AS pool, \
               ranked_album.album_score AS album_score, \
               COALESCE(ranked_album.total_tracks > 0 AND ranked_album.rated_tracks >= ranked_album.total_tracks, 0) AS complete \
             FROM albums AS ranked_album \
             WHERE ranked_album.album_score IS NOT NULL AND COALESCE(ranked_album.rated_tracks, 0) > 0))"
    )
}

/// Appends ` AND (…)` for every group, testing albums aliased `a`.
fn push_album_predicates(
    sql: &mut String,
    params: &mut Vec<Value>,
    search: &Search,
    tables: Tables,
) {
    for group in &search.groups {
        let mut alternatives = Vec::new();

        let prefixes: Vec<String> = group
            .alternatives
            .iter()
            .filter_map(|alternative| match &alternative.matcher {
                Match::Prefix(query) => Some(format!("({query})")),
                _ => None,
            })
            .collect();
        if !prefixes.is_empty() {
            alternatives.push(
                "a.id IN (SELECT album_id FROM track_search_fts WHERE track_search_fts MATCH ?)"
                    .to_owned(),
            );
            params.push(Value::Text(prefixes.join(" OR ")));
        }

        let mut remaining = Vec::new();
        for alternative in &group.alternatives {
            if let Match::Exact(value) = &alternative.matcher
                && let Some(predicate) = push_exact_fts_predicate(alternative.field, value, params)
            {
                alternatives.push(predicate);
            } else if !matches!(
                alternative.matcher,
                Match::ScoreGenres | Match::Country { .. }
            ) {
                remaining.push(alternative);
            }
        }

        // Build the matching album set once, rather than probing per album.
        let track_predicates: Vec<String> = remaining
            .into_iter()
            .filter_map(|alternative| track_predicate("search_track", alternative, tables, params))
            .collect();
        if !track_predicates.is_empty() {
            alternatives.push(format!(
                "a.id IN (SELECT search_track.album_id FROM tracks AS search_track WHERE search_track.album_id IS NOT NULL AND ({}))",
                track_predicates.join(" OR ")
            ));
        }

        // Country belongs to the album artist, so test albums, not tracks.
        alternatives.extend(
            group
                .alternatives
                .iter()
                .filter(|alternative| matches!(alternative.matcher, Match::Country { .. }))
                .filter_map(|alternative| track_predicate("a", alternative, tables, params)),
        );

        // The score genres have no index, so probe each candidate album's tracks.
        for alternative in &group.alternatives {
            if alternative.matcher == Match::ScoreGenres
                && let Some(predicate) = track_predicate("score_track", alternative, tables, params)
            {
                alternatives.push(format!(
                    "EXISTS (SELECT 1 FROM tracks AS score_track WHERE score_track.album_id = a.id AND {predicate})"
                ));
            }
        }

        alternatives.extend(
            group.alternatives.iter().filter_map(|alternative| {
                album_predicate("a", &alternative.matcher, tables, params)
            }),
        );
        alternatives.extend(group.alternatives.iter().filter_map(|alternative| {
            extended_predicate("a", &alternative.matcher, tables, params)
        }));

        sql.push_str(if group.negated {
            " AND NOT ("
        } else {
            " AND ("
        });
        sql.push_str(&alternatives.join(" OR "));
        sql.push(')');
    }
}

/// The ids of every album that matches.
pub fn album_ids(connection: &Connection, search: &Search) -> Result<HashSet<String>, String> {
    let singles: bool = connection
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'track_singles')",
            [],
            |row| row.get(0),
        )
        .map_err(|error| format!("Could not search: {error}"))?;
    let rated_tracks: bool = connection
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info('albums') WHERE name = 'rated_tracks')",
            [],
            |row| row.get(0),
        )
        .map_err(|error| format!("Could not search: {error}"))?;
    let artist_identities: bool = connection
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info('albums') WHERE name = 'artist_identity_key')",
            [],
            |row| row.get(0),
        )
        .map_err(|error| format!("Could not search: {error}"))?;
    let score_credits = has_score_credits_tables(connection)?;
    let tables = Tables {
        singles,
        sound: crate::sound::attached(connection)?,
        rated_tracks,
        artist_identities,
        score_credits,
    };
    // Score each description once, before SQLite asks album by album.
    let vibes = search
        .vibes()
        .into_iter()
        .map(|text| Ok((text.to_owned(), crate::vibe::scores(connection, text)?)))
        .collect::<Result<_, String>>()?;
    crate::vibe::register(connection, vibes)?;
    let mut sql = String::from("SELECT a.id FROM albums AS a WHERE 1 = 1");
    let mut params = Vec::new();
    push_album_predicates(&mut sql, &mut params, search, tables);
    let mut statement = connection
        .prepare(&sql)
        .map_err(|error| format!("Could not search: {error}"))?;
    statement
        .query_map(params_from_iter(params.iter()), |row| {
            row.get::<_, String>(0)
        })
        .map_err(|error| format!("Could not search: {error}"))?
        .collect::<Result<_, _>>()
        .map_err(|error| format!("Could not search: {error}"))
}

fn has_score_credits_tables(connection: &Connection) -> Result<bool, String> {
    connection
        .query_row(
            "SELECT (SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('tmdb_score_matches', 'tmdb_score_credits')) = 2",
            [],
            |row| row.get(0),
        )
        .map_err(|error| format!("Could not inspect score credits: {error}"))
}

/// Top-billed TMDB credit or book-adaptation label per album, for `group:actor`,
/// `group:director`, `group:writer`, `group:screenplay`, `group:creator`, and
/// `group:book`. Returns an empty map when the catalog has no TMDB tables.
pub fn score_credit_group_labels(
    connection: &Connection,
    field: GroupField,
) -> Result<std::collections::HashMap<String, String>, String> {
    if !field.is_score_credit() || !has_score_credits_tables(connection)? {
        return Ok(std::collections::HashMap::new());
    }
    let mut labels = std::collections::HashMap::new();
    if field == GroupField::Book {
        let mut statement = connection
            .prepare(
                "SELECT album_id, CASE WHEN based_on_book = 1 THEN 'Based on a book' ELSE 'Not based on a book' END \
                 FROM tmdb_score_matches WHERE status = 'matched'",
            )
            .map_err(|error| format!("Could not read score book info: {error}"))?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|error| format!("Could not read score book info: {error}"))?;
        for row in rows {
            let (album_id, label) =
                row.map_err(|error| format!("Could not read score book info: {error}"))?;
            labels.insert(album_id, label);
        }
        return Ok(labels);
    }
    let role_filter = match field {
        GroupField::Actor => "c.role_group = 'actor'",
        GroupField::Director => "c.role_group = 'director'",
        GroupField::Writer => "c.role_group = 'writer'",
        GroupField::Screenplay => "c.role_group = 'writer' AND lower(c.job) = 'screenplay'",
        GroupField::Creator => "c.role_group = 'creator'",
        _ => return Ok(labels),
    };
    let mut statement = connection
        .prepare(&format!(
            "SELECT c.album_id, TRIM(c.person_name) \
             FROM tmdb_score_credits AS c \
             JOIN tmdb_score_matches AS m ON m.album_id = c.album_id \
             WHERE m.status = 'matched' AND {role_filter} AND NULLIF(TRIM(c.person_name), '') IS NOT NULL \
             ORDER BY c.album_id, c.billing_order ASC, c.id ASC"
        ))
        .map_err(|error| format!("Could not read score credits: {error}"))?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|error| format!("Could not read score credits: {error}"))?;
    for row in rows {
        let (album_id, person) =
            row.map_err(|error| format!("Could not read score credits: {error}"))?;
        labels.entry(album_id).or_insert(person);
    }
    Ok(labels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_sort_out_of_a_query() {
        for (query, descending) in [
            ("sort:rank", false),
            ("sort:rank..", false),
            ("sort:..rank", true),
        ] {
            assert_eq!(
                split_view(query).unwrap().1.sort,
                Some(Sort::Rank { descending }),
                "{query}"
            );
        }
        for (query, descending) in [
            ("sort:frank", false),
            ("sort:frank..", false),
            ("sort:..frank", true),
        ] {
            assert_eq!(
                split_view(query).unwrap().1.sort,
                Some(Sort::FinalRank { descending }),
                "{query}"
            );
        }
        let split = |query: &str| {
            let (rest, view) = split_view(query).unwrap();
            assert_eq!(view.group, None);
            (rest, view.sort)
        };
        assert_eq!(split("sort:random"), (String::new(), Some(Sort::Random)));
        assert_eq!(
            split("year:1981 sort:az"),
            (
                "year:1981 ".to_owned(),
                Some(Sort::Album { descending: false })
            )
        );
        assert_eq!(
            split("sort:aartist za, genre:scores"),
            (
                ", genre:scores".to_owned(),
                Some(Sort::AlbumArtist { descending: true })
            )
        );
        assert_eq!(
            split("genre:rock AND sort=..year"),
            ("genre:rock AND ".to_owned(), Some(Sort::YearDescending))
        );
        assert_eq!(
            split("sort:added.."),
            (String::new(), Some(Sort::Added { descending: false }))
        );
        assert_eq!(
            split("genre:scores sort=..added"),
            (
                "genre:scores ".to_owned(),
                Some(Sort::Added { descending: true })
            )
        );
        assert_eq!(
            split("SORT:Albums ZA year:1999"),
            (
                " year:1999".to_owned(),
                Some(Sort::Album { descending: true })
            )
        );
        assert_eq!(
            split("sort:album year:1999").1,
            Some(Sort::Album { descending: false })
        );
        // Not a clause: inside quotes, or in the middle of a word.
        assert_eq!(split("title:\"sort:az\"").1, None);
        assert_eq!(split("aartist:resort:az").1, None);
        assert!(parse(&split("year:1981 AND sort:year..").0).is_ok());

        assert!(split_view("sort:").is_err());
        assert!(split_view("sort:added").is_err());
        assert!(split_view("sort:sideways").is_err());
        assert!(split_view("sort:az sort:za").is_err());
    }

    #[test]
    fn takes_the_group_out_of_a_query() {
        let group = |field, descending| Some(WallGrouping { field, descending });
        let split = |query: &str| split_view(query).unwrap();
        assert_eq!(
            split("group:genre"),
            (
                String::new(),
                View {
                    sort: None,
                    group: group(GroupField::Genre, false)
                }
            )
        );
        assert_eq!(
            split("year:1980..1989 group:country za sort:random"),
            (
                "year:1980..1989  ".to_owned(),
                View {
                    sort: Some(Sort::Random),
                    group: group(GroupField::Country, true)
                }
            )
        );
        // Years go oldest first, Love and album rating highest first.
        assert_eq!(split("group:year").1.group, group(GroupField::Year, false));
        assert_eq!(split("group:..year").1.group, group(GroupField::Year, true));
        assert_eq!(
            split("GROUP=Decade").1.group,
            group(GroupField::Decade, false)
        );
        assert_eq!(split("group:love").1.group, group(GroupField::Love, true));
        assert_eq!(
            split("group:love..").1.group,
            group(GroupField::Love, false)
        );
        assert_eq!(
            split("group:ar").1.group,
            group(GroupField::AlbumRating, true)
        );
        assert_eq!(
            split("group:aartist za").1.group,
            group(GroupField::AlbumArtist, true)
        );
        assert_eq!(
            split("group:publisher, genre:rock"),
            (
                ", genre:rock".to_owned(),
                View {
                    sort: None,
                    group: group(GroupField::Publisher, false)
                }
            )
        );
        assert_eq!(split("title:\"group:genre\"").1.group, None);

        assert!(split_view("group:").is_err());
        assert!(split_view("group:mood").is_err());
        assert_eq!(
            split("group:sound za").1.group,
            group(GroupField::Sound, true)
        );
        assert!(split_view("group:genre..").is_err());
        assert!(split_view("group:genre group:year").is_err());
    }

    #[test]
    fn orders_the_wall() {
        use crate::library::{Album, Artist};
        let album = |title: &str, year: Option<i64>| Album {
            id: title.to_owned(),
            title: title.to_owned(),
            year,
            publisher: None,
            genre: None,
            total_tracks: None,
            rated_tracks: None,
            total_seconds: None,
            rating: None,
            score: None,
            rank: None,
            artist_rank: None,
            loved_tracks: None,
            cover: None,
            sound: None,
            vibe: None,
            credit_group: None,
            added: None,
            charts: Vec::new(),
        };
        let artist = |name: &str, albums: Vec<Album>| Artist {
            name: name.to_owned(),
            sort_key: name.to_lowercase(),
            flag: None,
            country: None,
            albums,
        };
        // Positions: 0 ABBA/Waterloo, 1 ABBA/Arrival, 2 Kiss/Destroyer, 3 Kiss/Unknown.
        let artists = [
            artist(
                "ABBA",
                vec![album("Waterloo", Some(1974)), album("Arrival", Some(1976))],
            ),
            artist(
                "Kiss",
                vec![album("Destroyer", Some(1976)), album("Unknown", None)],
            ),
        ];
        let order = |sort| wall_order(&artists, sort, 7);
        assert_eq!(order(Sort::YearAscending), [0, 1, 2, 3]);
        assert_eq!(order(Sort::YearDescending), [1, 2, 0, 3]);
        assert_eq!(order(Sort::Album { descending: false }), [1, 2, 3, 0]);
        assert_eq!(order(Sort::Album { descending: true }), [0, 3, 2, 1]);
        assert_eq!(order(Sort::AlbumArtist { descending: false }), [0, 1, 2, 3]);
        assert_eq!(order(Sort::AlbumArtist { descending: true }), [2, 3, 0, 1]);
        // sort:vibe: the best fit first, albums without a score last.
        let mut scored = artists.clone();
        scored[1].albums[0].vibe = Some(900_000);
        scored[0].albums[0].vibe = Some(500_000);
        assert_eq!(wall_order(&scored, Sort::Vibe, 7), [2, 0, 1, 3]);

        // sort:added.. / sort:..added: oldest / newest added first, missing last.
        let mut added = artists.clone();
        added[0].albums[0].added = Some(50);
        added[0].albums[1].added = Some(1_800_000_000_000);
        added[1].albums[0].added = Some(10);
        assert_eq!(
            wall_order(&added, Sort::Added { descending: false }, 7),
            [2, 0, 1, 3]
        );
        assert_eq!(
            wall_order(&added, Sort::Added { descending: true }, 7),
            [1, 0, 2, 3]
        );

        let mut shuffled = order(Sort::Random);
        assert_eq!(
            shuffled,
            order(Sort::Random),
            "the same seed, the same draw"
        );
        shuffled.sort();
        assert_eq!(shuffled, [0, 1, 2, 3]);

        // sort:rank: final ranks only, 1 first, the higher Album Score first among
        // equal ranks; provisional and missing ranks last, in wall order.
        let mut ranked = artists.clone();
        let mut set = |artist: usize, album: usize, rank: u32, score: f64, rated: i64| {
            let album = &mut ranked[artist].albums[album];
            album.rank = Some(rank);
            album.score = Some(score);
            album.total_tracks = Some(10);
            album.rated_tracks = Some(rated);
        };
        set(0, 0, 2, 40.0, 10);
        set(0, 1, 1, 30.0, 10);
        set(1, 0, 1, 90.0, 10);
        // Still being rated: its Rank 1 is provisional.
        set(1, 1, 1, 99.0, 9);
        let order = |sort| wall_order(&ranked, sort, 7);
        assert_eq!(order(Sort::FinalRank { descending: false }), [2, 1, 0, 3]);
        assert_eq!(order(Sort::FinalRank { descending: true }), [0, 1, 2, 3]);
        // sort:rank counts the provisional Rank 1 too, with the highest score.
        assert_eq!(order(Sort::Rank { descending: false }), [3, 2, 1, 0]);
        assert_eq!(order(Sort::Rank { descending: true }), [0, 1, 2, 3]);
    }

    #[test]
    fn finds_final_ranks_in_each_pool() {
        let connection = catalog();
        // Without `rated_tracks` no Rank is final, so nothing matches.
        assert!(ids(&connection, "rank:1..").is_empty());
        connection
            .execute_batch(
                "ALTER TABLE albums ADD COLUMN album_score REAL;
                 ALTER TABLE albums ADD COLUMN total_tracks INTEGER;
                 ALTER TABLE albums ADD COLUMN rated_tracks INTEGER;
                 UPDATE albums SET total_tracks = 10, rated_tracks = 10;
                 INSERT INTO albums (id, album, album_artist_display, canonical_genre, year,
                     total_tracks, rated_tracks, album_score)
                 VALUES ('rival', 'rival', 'Kim Wilde', 'Synthpop', 1984, 10, 10, 80),
                        ('drama', 'drama', 'Hans Zimmer', 'Drama', 1984, 10, 10, 5),
                        ('ost', 'ost', 'Vangelis', 'Soundtrack', 1984, 10, 10, 1),
                        ('partial', 'partial', 'Kim Wilde', 'Synthpop', 1984, 10, 9, 500);
                 UPDATE albums SET album_score = 50 WHERE id = 'synth';",
            )
            .unwrap();
        let in_1984 = |mut found: Vec<String>| {
            found.retain(|id| ["rival", "drama", "ost", "synth", "partial"].contains(&id.as_str()));
            found
        };
        // 1984: rival beats synth in the general pool; the score and the
        // soundtrack top their own pools; the partly rated album is not final.
        assert_eq!(
            in_1984(ids(&connection, "frank:1")),
            ["drama", "ost", "rival"]
        );
        assert_eq!(ids(&connection, "frank:2"), ["synth"]);
        assert_eq!(ids(&connection, "frank:2.."), ["synth"]);
        assert!(!ids(&connection, "NOT frank:1..").contains(&"synth".to_owned()));
        assert!(ids(&connection, "NOT frank:1..").contains(&"partial".to_owned()));
        // rank: is the card's Rank: the partly rated album outscores rival
        // without pushing it down.
        assert_eq!(
            in_1984(ids(&connection, "rank:1")),
            ["drama", "ost", "partial", "rival"]
        );
        assert_eq!(ids(&connection, "rank:2"), ["synth"]);
        // Every album's rank: agrees with the Rank `assign_ranks` puts on its card.
        let mut statement = connection
            .prepare("SELECT id, year, canonical_genre, album_score, total_tracks, rated_tracks FROM albums")
            .unwrap();
        let albums = statement
            .query_map([], |row| {
                Ok(crate::library::Album {
                    id: row.get(0)?,
                    title: String::new(),
                    year: row.get(1)?,
                    publisher: None,
                    genre: row.get(2)?,
                    total_tracks: row.get(4)?,
                    rated_tracks: row.get(5)?,
                    total_seconds: None,
                    rating: None,
                    score: row.get(3)?,
                    rank: None,
                    artist_rank: None,
                    loved_tracks: None,
                    cover: None,
                    charts: Vec::new(),
                    sound: None,
                    vibe: None,
                    credit_group: None,
                    added: None,
                })
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let mut artists = [crate::library::Artist {
            name: String::new(),
            sort_key: String::new(),
            flag: None,
            country: None,
            albums,
        }];
        crate::library::assign_ranks(&mut artists);
        for album in &artists[0].albums {
            let found = |query: &str| ids(&connection, query).contains(&album.id);
            match album.rank {
                Some(rank) => assert!(found(&format!("rank:{rank}")), "{}", album.id),
                None => assert!(!found("rank:1.."), "{}", album.id),
            }
        }
    }

    #[test]
    fn finds_and_sorts_by_artist_rank() {
        let connection = catalog();
        // Without `rated_tracks` no album has an artist rank.
        assert!(ids(&connection, "arank:1..").is_empty());
        assert!(ids(&connection, "afrank:1..").is_empty());
        connection
            .execute_batch(
                "ALTER TABLE albums ADD COLUMN album_score REAL;
                 ALTER TABLE albums ADD COLUMN total_tracks INTEGER;
                 ALTER TABLE albums ADD COLUMN rated_tracks INTEGER;
                 UPDATE albums SET total_tracks = 10, rated_tracks = 0, album_score = NULL;
                 INSERT INTO albums (id, album, album_artist_display, canonical_genre, year,
                     total_tracks, rated_tracks, album_score)
                 VALUES ('hz1', 'Inception', 'Hans Zimmer', 'Sci-Fi', 2010, 10, 10, 95),
                        ('hz2', 'Interstellar', 'Hans Zimmer', 'Sci-Fi', 2014, 10, 10, 80),
                        ('hz3', 'Dune', 'Hans Zimmer', 'Drama', 2021, 10, 10, 70),
                        ('hz4', 'Gladiator', 'Hans Zimmer', 'Soundtrack', 2000, 10, 10, 60),
                        ('hz5', 'The Rock', 'Hans Zimmer', 'Action', 1996, 10, 10, 50),
                        ('hz_wip', 'Dune Part Two', 'Hans Zimmer', 'Sci-Fi', 2024, 10, 3, 120),
                        ('hz_zero', 'Unrated', 'Hans Zimmer', 'Drama', 2025, 10, 0, 99),
                        ('kw1', 'Select', 'Kim Wilde', 'Synthpop', 1982, 10, 10, 40),
                        ('kw_wip', 'Close', 'Kim Wilde', 'Synthpop', 1988, 10, 2, 65);
                 INSERT INTO tracks (id, album_id, title, album_artist_display)
                 VALUES (100, 'hz1', 'Time', 'Hans Zimmer'),
                        (101, 'hz2', 'Cornfield Chase', 'Hans Zimmer'),
                        (102, 'hz3', 'Paul''s Dream', 'Hans Zimmer'),
                        (103, 'hz4', 'Now We Are Free', 'Hans Zimmer'),
                        (104, 'hz5', 'Hummell Gets the Rockets', 'Hans Zimmer'),
                        (105, 'hz_wip', 'Beginnings', 'Hans Zimmer'),
                        (106, 'hz_zero', 'Track', 'Hans Zimmer'),
                        (107, 'kw1', 'View from a Bridge', 'Kim Wilde'),
                        (108, 'kw_wip', 'You Came', 'Kim Wilde');",
            )
            .unwrap();
        // Final artist ranks: one #1 per artist and pool (hz4 is a soundtrack, the
        // other hz albums are scores), provisional albums excluded.
        assert_eq!(ids(&connection, "afrank:1"), ["hz1", "hz4", "kw1"]);
        assert_eq!(ids(&connection, "afrank:3..5"), ["hz3", "hz5"]);
        assert_eq!(
            ids(&connection, "afrank:..3"),
            ["hz1", "hz2", "hz3", "hz4", "kw1"]
        );
        // arank: includes provisional ranks too; zero rated tracks never match.
        assert_eq!(
            ids(&connection, "arank:1"),
            ["hz1", "hz4", "hz_wip", "kw1", "kw_wip"]
        );
        assert!(!ids(&connection, "arank:1..").contains(&"hz_zero".to_owned()));
        // Provisional #1 only via AND NOT afrank:1..
        assert_eq!(
            ids(&connection, "arank:1 AND NOT afrank:1.."),
            ["hz_wip", "kw_wip"]
        );

        // Parsing `aartist:Hans Zimmer AND sort:afrank` and reverse forms.
        let (filter, view) = split_view("aartist:Hans Zimmer AND sort:afrank").unwrap();
        assert_eq!(view.sort, Some(Sort::FinalArtistRank { descending: false }));
        assert!(parse(&filter).is_ok());
        assert_eq!(
            split_view("sort:..afrank").unwrap().1.sort,
            Some(Sort::FinalArtistRank { descending: true })
        );
        assert_eq!(
            split_view("sort:arank").unwrap().1.sort,
            Some(Sort::ArtistRank { descending: false })
        );
        assert_eq!(
            split_view("sort:..arank").unwrap().1.sort,
            Some(Sort::ArtistRank { descending: true })
        );

        // SQL `arank:` agrees with `library::assign_ranks` for every album.
        let mut by_artist: std::collections::BTreeMap<String, Vec<crate::library::Album>> =
            std::collections::BTreeMap::new();
        let mut statement = connection
            .prepare(
                "SELECT id, album_artist_display, year, canonical_genre, album_score,
                        total_tracks, rated_tracks
                 FROM albums",
            )
            .unwrap();
        let rows = statement
            .query_map([], |row| {
                let artist: Option<String> = row.get(1)?;
                let key = artist
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Unknown Artist")
                    .to_lowercase();
                Ok((
                    key,
                    crate::library::Album {
                        id: row.get(0)?,
                        title: String::new(),
                        year: row.get(2)?,
                        publisher: None,
                        genre: row.get(3)?,
                        total_tracks: row.get(5)?,
                        rated_tracks: row.get(6)?,
                        total_seconds: None,
                        rating: None,
                        score: row.get(4)?,
                        rank: None,
                        artist_rank: None,
                        loved_tracks: None,
                        cover: None,
                        charts: Vec::new(),
                        sound: None,
                        vibe: None,
                        credit_group: None,
                        added: None,
                    },
                ))
            })
            .unwrap();
        for row in rows {
            let (key, album) = row.unwrap();
            by_artist.entry(key).or_default().push(album);
        }
        let mut artists: Vec<crate::library::Artist> = by_artist
            .into_iter()
            .map(|(sort_key, albums)| crate::library::Artist {
                name: sort_key.clone(),
                sort_key,
                flag: None,
                country: None,
                albums,
            })
            .collect();
        crate::library::assign_ranks(&mut artists);
        for album in artists.iter().flat_map(|artist| &artist.albums) {
            let found = |query: &str| ids(&connection, query).contains(&album.id);
            match album.artist_rank {
                Some(rank) => assert!(found(&format!("arank:{rank}")), "{}", album.id),
                None => assert!(!found("arank:1.."), "{}", album.id),
            }
        }

        // Wall sort by artist rank puts #1s first, higher score first among ties,
        // and unranked / provisional (for afrank) last.
        let hz = artists
            .into_iter()
            .filter(|artist| artist.sort_key == "hans zimmer")
            .map(|mut artist| {
                artist.albums.retain(|album| album.id.starts_with("hz"));
                artist
            })
            .collect::<Vec<_>>();
        let order_ids = |sort| {
            wall_order(&hz, sort, 1)
                .into_iter()
                .map(|ix| hz[0].albums[ix].id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            order_ids(Sort::FinalArtistRank { descending: false }),
            ["hz1", "hz4", "hz2", "hz3", "hz5", "hz_wip", "hz_zero"]
        );
        assert_eq!(
            order_ids(Sort::FinalArtistRank { descending: true }),
            ["hz5", "hz3", "hz2", "hz4", "hz1", "hz_wip", "hz_zero"]
        );
        assert_eq!(
            order_ids(Sort::ArtistRank { descending: false }),
            ["hz_wip", "hz1", "hz4", "hz2", "hz3", "hz5", "hz_zero"]
        );
        assert_eq!(
            order_ids(Sort::ArtistRank { descending: true }),
            ["hz5", "hz3", "hz2", "hz4", "hz1", "hz_wip", "hz_zero"]
        );
    }

    #[test]
    fn sorts_by_album_score_and_final_album_score_across_artists() {
        for (query, expected) in [
            ("sort:score", Sort::Score { descending: true }),
            ("sort:score..", Sort::Score { descending: true }),
            ("sort:..score", Sort::Score { descending: false }),
            ("sort:fscore", Sort::FinalScore { descending: true }),
            ("sort:fscore..", Sort::FinalScore { descending: true }),
            ("sort:..fscore", Sort::FinalScore { descending: false }),
        ] {
            assert_eq!(split_view(query).unwrap().1.sort, Some(expected), "{query}");
        }

        let make = |id: &str, score: Option<f64>, rated: i64| crate::library::Album {
            id: id.to_owned(),
            title: id.to_owned(),
            year: Some(2000),
            publisher: None,
            genre: Some("Action".to_owned()),
            total_tracks: Some(10),
            rated_tracks: Some(rated),
            total_seconds: None,
            rating: None,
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
        };
        let artists = vec![
            crate::library::Artist {
                name: "Hans Zimmer".to_owned(),
                sort_key: "hans zimmer".to_owned(),
                flag: None,
                country: None,
                albums: vec![
                    make("solo_top", Some(64.73), 10),
                    make("solo_mid", Some(57.00), 10),
                    make("solo_wip", Some(72.10), 4),
                    make("solo_unrated", None, 0),
                ],
            },
            crate::library::Artist {
                name: "Hans Zimmer & Lisa Gerrard".to_owned(),
                sort_key: "hans zimmer & lisa gerrard".to_owned(),
                flag: None,
                country: None,
                albums: vec![make("collab", Some(61.50), 10)],
            },
        ];
        let all: Vec<&str> = artists
            .iter()
            .flat_map(|artist| &artist.albums)
            .map(|album| album.id.as_str())
            .collect();
        let order_ids = |sort| {
            wall_order(&artists, sort, 1)
                .into_iter()
                .map(|ix| all[ix])
                .collect::<Vec<_>>()
        };

        assert_eq!(
            order_ids(Sort::Score { descending: true }),
            ["solo_wip", "solo_top", "collab", "solo_mid", "solo_unrated"]
        );
        assert_eq!(
            order_ids(Sort::Score { descending: false }),
            ["solo_mid", "collab", "solo_top", "solo_wip", "solo_unrated"]
        );
        assert_eq!(
            order_ids(Sort::FinalScore { descending: true }),
            ["solo_top", "collab", "solo_mid", "solo_wip", "solo_unrated"]
        );
        assert_eq!(
            order_ids(Sort::FinalScore { descending: false }),
            ["solo_mid", "collab", "solo_top", "solo_wip", "solo_unrated"]
        );
    }

    #[test]
    fn groups_the_wall() {
        use crate::library::{Album, Artist};
        let album =
            |title: &str, year: Option<i64>, rating: Option<i64>, loved: Option<i64>| Album {
                id: title.to_owned(),
                title: title.to_owned(),
                year,
                publisher: None,
                genre: (year.is_some()).then(|| "Rock".to_owned()),
                total_tracks: None,
                rated_tracks: None,
                total_seconds: None,
                rating,
                score: None,
                rank: None,
                artist_rank: None,
                loved_tracks: loved,
                cover: None,
                sound: None,
                vibe: None,
                credit_group: None,
                added: None,
                charts: Vec::new(),
            };
        let artist = |name: &str, country: Option<&str>, albums: Vec<Album>| Artist {
            name: name.to_owned(),
            sort_key: name.to_lowercase(),
            flag: None,
            country: country.map(str::to_owned),
            albums,
        };
        // Positions: 0 ABBA/Waterloo, 1 ABBA/Arrival, 2 Kiss/Destroyer, 3 Kiss/Unknown.
        let artists = [
            artist(
                "ABBA",
                Some("Sweden"),
                vec![
                    album("Waterloo", Some(1974), Some(80), Some(2)),
                    album("Arrival", Some(1976), Some(90), Some(0)),
                ],
            ),
            artist(
                "Kiss",
                Some("United States"),
                vec![
                    album("Destroyer", Some(1976), Some(84), Some(2)),
                    album("Unknown", None, None, None),
                ],
            ),
        ];
        let grouped = |order: Vec<usize>, field, descending| {
            let (order, groups) = group_wall(&artists, order, WallGrouping { field, descending });
            let groups: Vec<(String, usize, usize)> = groups
                .into_iter()
                .map(|group| (group.label, group.start, group.len))
                .collect();
            (order, groups)
        };
        let group = |label: &str, start, len| (label.to_owned(), start, len);

        assert_eq!(
            grouped(Vec::new(), GroupField::Country, false),
            (
                vec![0, 1, 2, 3],
                vec![group("Sweden", 0, 2), group("United States", 2, 2)]
            )
        );
        // Albums without a year go last; within a year, the sort's order stays.
        assert_eq!(
            grouped(vec![3, 2, 1, 0], GroupField::Year, true),
            (
                vec![2, 1, 0, 3],
                vec![
                    group("1976", 0, 2),
                    group("1974", 2, 1),
                    group("No year", 3, 1)
                ]
            )
        );
        assert_eq!(
            grouped(Vec::new(), GroupField::Decade, false).1,
            [group("1970s", 0, 3), group("No year", 3, 1)]
        );
        assert_eq!(
            grouped(Vec::new(), GroupField::Genre, false).1,
            [group("Rock", 0, 3), group("No genre", 3, 1)]
        );
        // Most loved first; no count is none loved.
        assert_eq!(
            grouped(Vec::new(), GroupField::Love, true),
            (
                vec![0, 2, 1, 3],
                vec![
                    group("2 loved tracks", 0, 2),
                    group("No loved tracks", 2, 2)
                ]
            )
        );
        assert_eq!(
            grouped(Vec::new(), GroupField::Sound, false).1,
            [group("No sound descriptor", 0, 4)]
        );
        let mut described = artists.clone();
        described[0].albums[0].sound = Some(5);
        described[1].albums[0].sound = Some(1);
        let (order, groups) = group_wall(
            &described,
            Vec::new(),
            WallGrouping {
                field: GroupField::Sound,
                descending: false,
            },
        );
        assert_eq!(order, [2, 0, 1, 3]);
        let labels: Vec<&str> = groups.iter().map(|group| group.label.as_str()).collect();
        assert_eq!(labels, ["Choir", "Synth", "No sound descriptor"]);
        // Half stars: 80 is four, 84 rounds to four, 90 is four and a half.
        assert_eq!(
            grouped(Vec::new(), GroupField::AlbumRating, true),
            (
                vec![1, 0, 2, 3],
                vec![
                    group("4.5 stars", 0, 1),
                    group("4 stars", 1, 2),
                    group("Not rated", 3, 1)
                ]
            )
        );
    }

    fn ids(connection: &Connection, query: &str) -> Vec<String> {
        let search = parse(query).unwrap();
        let mut ids: Vec<String> = album_ids(connection, &search)
            .unwrap()
            .into_iter()
            .collect();
        ids.sort();
        ids
    }

    /// A tiny catalog: (id, album artist, genre, year, completeness, loved tracks).
    fn catalog() -> Connection {
        let connection = Connection::open_in_memory().unwrap();
        crate::library::register_functions(&connection).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE albums (id TEXT PRIMARY KEY, album TEXT, album_artist_display TEXT,
                    canonical_genre TEXT, publisher TEXT, year INTEGER, release_year INTEGER,
                    rating_completeness REAL, loved_tracks INTEGER, total_seconds INTEGER,
                    album_rating INTEGER, calculated_album_rating INTEGER, effective_album_rating INTEGER,
                    billboard_rank INTEGER, official_uk_rank INTEGER, vg_lista_rank INTEGER);
                 CREATE TABLE tracks (id INTEGER PRIMARY KEY, album_id TEXT, title TEXT,
                    display_artist TEXT, album_artist_display TEXT, album TEXT, canonical_genre TEXT,
                    publisher TEXT, year INTEGER, release_year INTEGER);
                 CREATE VIRTUAL TABLE track_search_fts USING fts5(track_id UNINDEXED, album_id UNINDEXED,
                    title, display_artist, album, album_artist_display, canonical_genre, publisher,
                    file_path, filename);",
            )
            .unwrap();
        let albums = [
            ("bj", "Bon Jovi", "Hard Rock", 1986, 1.0, 2),
            ("jbj", "Jon Bon Jovi", "Soundtrack", 1990, 0.5, 0),
            ("zimmer", "Hans Zimmer", "Action", 2005, 0.4, 0),
            ("williams", "John Williams", "Fantasy", 1999, 0.2, 0),
            ("vangelis", "Vangelis", "Sci-Fi", 1982, 0.9, 1),
            ("blade", "Vangelis", "Soundtrack", 1983, 0.5, 3),
            ("synth", "Kim Wilde", "Synthpop", 1984, 0.3, 1),
            ("full", "Kim Wilde", "Synthpop", 1981, 1.0, 4),
        ];
        for (track, (id, artist, genre, year, completeness, loved)) in albums.iter().enumerate() {
            connection
                .execute(
                    "INSERT INTO albums (id, album, album_artist_display, canonical_genre, year,
                        rating_completeness, loved_tracks, total_seconds)
                     VALUES (?1, ?1, ?2, ?3, ?4, ?5, ?6, 2400)",
                    rusqlite::params![id, artist, genre, year, completeness, loved],
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO tracks (id, album_id, title, display_artist, album_artist_display,
                        album, canonical_genre, year) VALUES (?1, ?2, 'Song', ?3, ?3, ?2, ?4, ?5)",
                    rusqlite::params![track as i64, id, artist, genre, year],
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO track_search_fts (track_id, album_id, title, display_artist, album,
                        album_artist_display, canonical_genre) VALUES (?1, ?2, 'Song', ?3, ?2, ?3, ?4)",
                    rusqlite::params![track.to_string(), id, artist, genre],
                )
                .unwrap();
        }
        connection
    }

    #[test]
    fn finds_albums_by_their_sound() {
        use crate::sound::tests::{MODEL_FOR_TESTS, write_cache};
        let connection = catalog();
        // Without Aurora's descriptors, sound: finds nothing; unknown sounds fail.
        assert!(ids(&connection, "sound:synth").is_empty());
        assert_eq!(ids(&connection, "NOT sound:synth").len(), 8);
        assert!(
            parse("sound:kazoo")
                .unwrap_err()
                .starts_with("Unknown sound \"kazoo\"")
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sound.sqlite3");
        // Orchestral is bit 0, choir 1, synth 5.
        write_cache(
            &path,
            MODEL_FOR_TESTS,
            &[
                ("vangelis", 1 << 5, Some(5)),
                ("blade", (1 << 5) | 1, Some(5)),
                ("williams", 0b11, Some(0)),
                ("zimmer", 0, None),
            ],
        );
        assert!(crate::sound::attach(&connection, &path));
        assert_eq!(ids(&connection, "sound:synth"), ["blade", "vangelis"]);
        assert_eq!(
            ids(&connection, "genre:scores AND sound:synthesizer"),
            ["vangelis"]
        );
        assert_eq!(
            ids(&connection, "sound:choral OR synth"),
            ["blade", "vangelis", "williams"]
        );
        assert_eq!(
            ids(&connection, "sound:orchestral NOT sound:choir"),
            ["blade"]
        );
        assert_eq!(
            crate::sound::album_tops(&connection)
                .unwrap()
                .get("williams"),
            Some(&0)
        );
    }

    #[test]
    fn finds_albums_by_their_vibe() {
        use crate::sound::tests::{MODEL_FOR_TESTS, write_cache};
        // Without Aurora 0.66.0's album sounds, vibe: explains what it needs.
        let error = album_ids(&catalog(), &parse("vibe:\"ng test drone\"").unwrap()).unwrap_err();
        assert!(error.starts_with("vibe: needs Aurora 0.66.0"), "{error}");
        assert!(parse("vibe:\"   \"").is_err());

        let connection = catalog();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sound.sqlite3");
        write_cache(&path, MODEL_FOR_TESTS, &[]);
        // A hundred albums, so the best 2% is two: blade, then williams.
        let mut albums: Vec<String> = (0..98).map(|index| format!("other{index}")).collect();
        albums.extend(["williams".to_owned(), "blade".to_owned()]);
        let albums: Vec<&str> = albums.iter().map(String::as_str).collect();
        crate::vibe::tests::write_vectors(&path, "ng test drone", &albums);
        assert!(crate::sound::attach(&connection, &path));

        assert_eq!(
            ids(&connection, "vibe:\"NG  test Drone\""),
            ["blade", "williams"]
        );
        assert_eq!(
            ids(&connection, "vibe:\"ng test drone\" AND year:..1990"),
            ["blade"]
        );
        assert_eq!(ids(&connection, "NOT vibe:\"ng test drone\"").len(), 6);
        assert_eq!(
            ids(
                &connection,
                "vibe:\"ng test drone\" OR aartist:\"bon jovi\""
            ),
            ["bj", "blade", "williams"]
        );
        let scores = crate::vibe::scores(&connection, "ng test drone").unwrap();
        assert!(scores["blade"] > scores["williams"]);

        let (rest, view) = split_view("vibe:\"ng test drone\" sort:vibe").unwrap();
        assert_eq!(view.sort, Some(Sort::Vibe));
        assert_eq!(parse(&rest).unwrap().vibes(), ["ng test drone"]);
    }

    #[test]
    fn exact_album_artist_skips_longer_names() {
        let connection = catalog();
        assert_eq!(ids(&connection, "aartist:\"bon jovi\""), ["bj"]);
        assert_eq!(ids(&connection, "aartist:bon jovi"), ["bj", "jbj"]);
    }

    #[test]
    fn accents_do_not_count() {
        let connection = catalog();
        connection
            .execute_batch(
                "INSERT INTO albums (id, album, album_artist_display, canonical_genre, year,
                    rating_completeness, loved_tracks, total_seconds)
                 VALUES ('pleasureman', 'Pleasureman', 'Günther', 'Eurodance', 2004, 1.0, 0, 2400);
                 INSERT INTO tracks (id, album_id, title, display_artist, album_artist_display,
                    album, canonical_genre, year)
                 VALUES (100, 'pleasureman', 'Ding Dong Song', 'Günther', 'Günther', 'Pleasureman', 'Eurodance', 2004);
                 INSERT INTO track_search_fts (track_id, album_id, title, display_artist, album,
                    album_artist_display, canonical_genre)
                 VALUES ('100', 'pleasureman', 'Ding Dong Song', 'Günther', 'Pleasureman', 'Günther', 'Eurodance');",
            )
            .unwrap();
        for query in [
            "aartist:gunther",
            "gunther",
            "aartist:\"gunther\"",
            "aartist:\"GÜNTHER\"",
            "artist:\"Gunther\"",
        ] {
            assert_eq!(ids(&connection, query), ["pleasureman"], "{query}");
        }
        assert!(ids(&connection, "aartist:\"gunter\"").is_empty());
    }

    #[test]
    fn fold_drops_case_and_accents() {
        assert_eq!(fold("Tiësto"), "tiesto");
        assert_eq!(fold("Mötley Crüe"), "motley crue");
        assert_eq!(fold("Røyksopp"), "royksopp");
        assert_eq!(fold("Sæglópur"), "saeglopur");
        assert_eq!(fold("AC/DC"), "ac/dc");
        assert!(fold_eq("Günther", "gunther"));
        assert!(fold_eq("KISS", "kiss"));
        assert!(!fold_eq("Kiss", "kis"));
    }

    #[test]
    fn scores_in_a_decade_that_are_not_fully_rated() {
        let connection = catalog();
        assert_eq!(
            ids(&connection, "year:2000..2009 AND genre:scores AND cr:..99"),
            ["zimmer"]
        );
        assert_eq!(
            ids(&connection, "year:1990..2009 AND genre:scores AND cr:..99"),
            ["williams", "zimmer"]
        );
    }

    #[test]
    fn excludes_score_and_soundtrack_genres() {
        let connection = catalog();
        assert_eq!(
            ids(
                &connection,
                "year:1980..1985 AND cr:..99 AND love:1.. NOT genre:scores OR soundtrack"
            ),
            ["synth"]
        );
    }

    #[test]
    fn plain_words_search_everything() {
        let connection = catalog();
        assert_eq!(ids(&connection, "wilde"), ["full", "synth"]);
        assert_eq!(ids(&connection, "genre:synthpop,-year:1984"), ["full"]);
    }

    #[test]
    fn alternatives_inherit_their_field() {
        let search = parse("year:1985 OR 1987").unwrap();
        assert_eq!(search.groups.len(), 1);
        assert!(
            search.groups[0]
                .alternatives
                .iter()
                .all(|alternative| alternative.field == Field::Year)
        );
        let search = parse("genre:scores NOT genre:\"video game\"").unwrap();
        assert_eq!(search.groups.len(), 2);
        assert!(search.groups[1].negated);
        assert_eq!(
            search.groups[1].alternatives[0].matcher,
            Match::Exact("video game".to_owned())
        );
    }

    #[test]
    fn lowercase_operators_are_words() {
        let search = parse("rock and roll").unwrap();
        assert_eq!(search.groups.len(), 1);
        assert_eq!(search.groups[0].alternatives.len(), 1);
    }

    #[test]
    fn number_shorthands() {
        let cr = parse("cr:85").unwrap();
        assert_eq!(
            cr.groups[0].alternatives[0].matcher,
            Match::Completeness {
                from: Some(85),
                to: Some(85)
            }
        );
        let up_to = parse("cr:..85").unwrap();
        assert_eq!(
            up_to.groups[0].alternatives[0].matcher,
            Match::Completeness {
                from: None,
                to: Some(85)
            }
        );
        let zero_to = parse("cr:0..85").unwrap();
        assert_eq!(
            zero_to.groups[0].alternatives[0].matcher,
            Match::Completeness {
                from: Some(0),
                to: Some(85)
            }
        );
        let love = parse("love=1").unwrap();
        assert_eq!(
            love.groups[0].alternatives[0].matcher,
            Match::LovedTracks {
                from: Some(1),
                to: None
            }
        );

        let connection = catalog();
        assert_eq!(ids(&connection, "cr:100"), ["bj", "full"]);
        assert_eq!(ids(&connection, "cr:50"), ["blade", "jbj"]);
        assert_eq!(ids(&connection, "cr:85"), Vec::<String>::new());
        assert_eq!(ids(&connection, "cr:..85"), ids(&connection, "cr:0..85"));
    }

    #[test]
    fn singles_charts_find_albums_by_their_tracks() {
        let connection = catalog();
        connection
            .execute_batch(
                "ALTER TABLE tracks ADD COLUMN billboard_single_rank INTEGER;
                 ALTER TABLE tracks ADD COLUMN official_uk_rank INTEGER;
                 ALTER TABLE tracks ADD COLUMN vg_lista_rank INTEGER;
                 ALTER TABLE tracks ADD COLUMN ti_i_skuddet_rank INTEGER;
                 ALTER TABLE tracks ADD COLUMN norsktoppen_rank INTEGER;
                 UPDATE tracks SET ti_i_skuddet_rank = 7, billboard_single_rank = 3 WHERE album_id = 'bj';
                 UPDATE tracks SET ti_i_skuddet_rank = 12, norsktoppen_rank = 0 WHERE album_id = 'synth';
                 UPDATE tracks SET vg_lista_rank = 4 WHERE album_id = 'blade';
                 UPDATE albums SET vg_lista_rank = 2 WHERE id = 'vangelis';",
            )
            .unwrap();
        assert_eq!(ids(&connection, "sti:5..10"), ["bj"]);
        assert_eq!(ids(&connection, "year:1986 AND sti:5..10"), ["bj"]);
        assert!(ids(&connection, "year:1984 AND sti:5..10").is_empty());
        assert_eq!(ids(&connection, "sti:yes"), ["bj", "synth"]);
        assert_eq!(ids(&connection, "sti:11.."), ["synth"]);
        assert_eq!(ids(&connection, "sbb:..5"), ["bj"]);
        assert_eq!(ids(&connection, "svg:yes"), ["blade"]);
        assert_eq!(ids(&connection, "svg:..5 AND year:1983"), ["blade"]);
        // vg: still reads the album chart, not the album's singles.
        assert_eq!(ids(&connection, "vg:yes"), ["vangelis"]);
        assert_eq!(ids(&connection, "svg:no").len(), 7);
        assert!(ids(&connection, "snt:yes").is_empty());
        assert!(ids(&connection, "suk:1..40").is_empty());
        assert_eq!(ids(&connection, "sti:no").len(), 6);
        assert_eq!(ids(&connection, "snt:no").len(), 8);
        assert!(parse("sti:0..5").is_err());
    }

    #[test]
    fn hot_searches_the_weekly_hot_100_peak() {
        let directory = tempfile::tempdir().unwrap();
        let connection = Connection::open(directory.path().join("catalog.sqlite3")).unwrap();
        connection
            .execute_batch(crate::hot_100::tests::CHARTS)
            .unwrap();
        connection
            .execute_batch(
                "CREATE TABLE albums (id TEXT);
                 INSERT INTO albums VALUES ('abbey'), ('artist'), ('other');
                 CREATE TABLE tracks (id INTEGER, album_id TEXT, display_artist TEXT, title TEXT, billboard_single_rank INTEGER);
                 INSERT INTO tracks VALUES
                   (1, 'abbey', 'The Beatles', 'Something', 30),
                   (2, 'artist', 'Artist', 'Song', 1),
                   (3, 'other', 'Other', 'Song', NULL);",
            )
            .unwrap();
        crate::library::register_functions(&connection).unwrap();
        // The weekly peak, not the annual Billboard rank `sbb:` reads.
        assert_eq!(ids(&connection, "hot:1"), ["abbey"]);
        assert_eq!(ids(&connection, "sbb:1"), ["artist"]);
        assert_eq!(ids(&connection, "hot:..10"), ["abbey", "artist"]);
        assert_eq!(ids(&connection, "hot:2.. AND sbb:1"), ["artist"]);
        assert_eq!(ids(&connection, "hot:no"), ["other"]);
        assert_eq!(ids(&connection, "NOT hot:1"), ["artist", "other"]);
        assert!(parse("hot:0").is_err());
    }

    /// `cargo test --release real_hot_100 -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_hot_100_counts() {
        let path = std::path::PathBuf::from(std::env::var("APPDATA").unwrap())
            .join("com.local.musiclibrary/music-library.sqlite3");
        let connection =
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        crate::library::register_functions(&connection).unwrap();
        for query in ["hot:1", "hot:1", "hot:no"] {
            let start = std::time::Instant::now();
            println!(
                "{query}: {} in {:?}",
                ids(&connection, query).len(),
                start.elapsed()
            );
        }
    }

    #[test]
    fn rejects_malformed_queries() {
        for query in [
            "aartist:\"Kiss",
            "year:1990..1980",
            "year:..",
            "cr:101",
            "love:3",
            "genre:rock OR",
            "NOT",
            "artist:",
            "ar:6",
        ] {
            assert!(parse(query).is_err(), "{query} should be rejected");
        }
    }

    /// Runs the user's example queries on the real catalog and prints timings:
    /// `cargo test real_catalog -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_catalog() {
        let catalog =
            crate::library::Catalog::open(&crate::library::catalog_path().unwrap()).unwrap();
        for query in [
            "year:2000..2009 AND genre:scores AND cr:..99",
            "aartist:\"bon jovi\"",
            "aartist:bon jovi",
            "year:1980..1985 AND cr:..99 AND love:1.. NOT genre:scores OR soundtrack",
            "country:norway AND year:1990..",
            "single:3..",
            "bb:..5 AND uk:yes",
            "vibe:\"dark ambient drone\" AND year:1990..1999 AND cr:..50",
            "vibe:\"heroic orchestral fanfare\" AND genre:scores",
        ] {
            let started = std::time::Instant::now();
            let found = catalog.search_album_ids(&parse(query).unwrap()).unwrap();
            println!(
                "{:>6} albums in {:>5} ms: {query}",
                found.len(),
                started.elapsed().as_millis()
            );
        }
    }

    #[test]
    fn score_credit_search_and_grouping() {
        let connection = catalog();
        // Without TMDB tables, credit queries match nothing and group labels are empty.
        assert!(ids(&connection, "actor:sylvester stallone").is_empty());
        assert!(ids(&connection, "book:yes").is_empty());
        assert!(ids(&connection, "book:no").is_empty());
        assert!(
            score_credit_group_labels(&connection, GroupField::Director)
                .unwrap()
                .is_empty()
        );

        connection
            .execute_batch(
                "CREATE TABLE tmdb_score_matches (
                     album_id TEXT PRIMARY KEY,
                     status TEXT NOT NULL,
                     based_on_book INTEGER NOT NULL DEFAULT 0
                 );
                 CREATE TABLE tmdb_score_credits (
                     id INTEGER PRIMARY KEY AUTOINCREMENT,
                     album_id TEXT NOT NULL,
                     person_name TEXT NOT NULL,
                     role_group TEXT NOT NULL,
                     job TEXT NOT NULL,
                     billing_order INTEGER NOT NULL DEFAULT 999
                 );
                 INSERT INTO tmdb_score_matches VALUES
                     ('zimmer', 'matched', 0),
                     ('vangelis', 'matched', 1),
                     ('williams', 'matched', 0);
                 INSERT INTO tmdb_score_credits (album_id, person_name, role_group, job, billing_order) VALUES
                     ('zimmer', 'Sylvester Stallone', 'actor', 'Actor', 0),
                     ('zimmer', 'Stellan Skarsgård', 'actor', 'Actor', 1),
                     ('vangelis', 'Ridley Scott', 'director', 'Director', 0),
                     ('vangelis', 'Akiva Goldsman', 'writer', 'Screenplay', 1),
                     ('williams', 'George Lucas', 'writer', 'Writer', 0),
                     ('williams', 'Greg Berlanti', 'creator', 'Creator', 0);",
            )
            .unwrap();

        assert_eq!(ids(&connection, "actor:sylvester stallone"), ["zimmer"]);
        assert_eq!(ids(&connection, "actor:skarsgard"), ["zimmer"]);
        assert_eq!(ids(&connection, "actor:\"Stellan Skarsgard\""), ["zimmer"]);
        assert_eq!(ids(&connection, "director:scott"), ["vangelis"]);
        assert_eq!(ids(&connection, "writer:\"george lucas\""), ["williams"]);
        assert_eq!(ids(&connection, "writer:goldsman"), ["vangelis"]);
        assert_eq!(ids(&connection, "screenplay:akiva goldsman"), ["vangelis"]);
        assert!(ids(&connection, "screenplay:george lucas").is_empty());
        assert_eq!(ids(&connection, "creator:greg berlanti"), ["williams"]);
        assert_eq!(ids(&connection, "book:yes"), ["vangelis"]);
        assert_eq!(ids(&connection, "book:no"), ["williams", "zimmer"]);
        assert!(parse("book:maybe").is_err());

        // Grouping parses and picks the top-billed person or book label.
        assert_eq!(
            split_view("group:actor").unwrap().1.group,
            Some(WallGrouping {
                field: GroupField::Actor,
                descending: false,
            })
        );
        assert_eq!(
            split_view("group:director za").unwrap().1.group,
            Some(WallGrouping {
                field: GroupField::Director,
                descending: true,
            })
        );
        assert!(split_view("group:director..").is_err());

        let actors = score_credit_group_labels(&connection, GroupField::Actor).unwrap();
        assert_eq!(
            actors.get("zimmer").map(String::as_str),
            Some("Sylvester Stallone")
        );
        let directors = score_credit_group_labels(&connection, GroupField::Director).unwrap();
        assert_eq!(
            directors.get("vangelis").map(String::as_str),
            Some("Ridley Scott")
        );
        let books = score_credit_group_labels(&connection, GroupField::Book).unwrap();
        assert_eq!(
            books.get("vangelis").map(String::as_str),
            Some("Based on a book")
        );
        assert_eq!(
            books.get("zimmer").map(String::as_str),
            Some("Not based on a book")
        );
    }

    #[test]
    fn exact_fts_variant_expansion_and_query_plan() {
        let animal = exact_fts_token_variants("animal", MAX_EXACT_FTS_VARIANTS_PER_TOKEN).unwrap();
        assert_eq!(animal, vec!["animal", "animał", "anımal", "anımał"]);

        let oe = exact_fts_token_variants("oe", MAX_EXACT_FTS_VARIANTS_PER_TOKEN).unwrap();
        assert!(oe.contains(&"oe".to_owned()));
        assert!(oe.contains(&"øe".to_owned()));
        assert!(oe.contains(&"œ".to_owned()));

        let sss = exact_fts_token_variants("sss", MAX_EXACT_FTS_VARIANTS_PER_TOKEN).unwrap();
        assert!(sss.contains(&"sss".to_owned()));
        assert!(sss.contains(&"sß".to_owned()));
        assert!(sss.contains(&"ßs".to_owned()));

        assert!(exact_fts_token_variants("ddddddd", MAX_EXACT_FTS_VARIANTS_PER_TOKEN).is_none());
        assert!(build_exact_fts_query("...", Field::Album).is_none());
        assert_eq!(
            build_exact_fts_query("the the", Field::Album).unwrap(),
            "album : (\"the\" OR \"þe\")"
        );
        assert!(
            build_exact_fts_query("animal", Field::Any)
                .unwrap()
                .starts_with(
                    "{display_artist album_artist_display album canonical_genre publisher title} : ("
                )
        );

        let connection = Connection::open_in_memory().unwrap();
        crate::library::register_functions(&connection).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE albums (id TEXT PRIMARY KEY, album TEXT);
                 CREATE TABLE tracks (
                   id INTEGER PRIMARY KEY, album_id TEXT, title TEXT, display_artist TEXT,
                   album TEXT, album_artist_display TEXT, canonical_genre TEXT, publisher TEXT
                 );
                 CREATE VIRTUAL TABLE track_search_fts USING fts5(
                   track_id UNINDEXED, album_id UNINDEXED, title, display_artist, album,
                   album_artist_display, canonical_genre, publisher, file_path, filename,
                   tokenize = 'unicode61 remove_diacritics 2'
                 );
                 INSERT INTO albums VALUES
                   ('a1', 'Animal'),
                   ('a2', 'Animal Instinct'),
                   ('a3', 'Ágætis byrjun'),
                   ('a4', 'Drømmesang'),
                   ('a5', 'Straße'),
                   ('a6', '...');
                 INSERT INTO tracks VALUES
                   (1, 'a1', 'One', 'Artist', 'Animal', 'Artist', 'Rock', 'Label'),
                   (2, 'a2', 'Two', 'Artist', 'Animal Instinct', 'Artist', 'Rock', 'Label'),
                   (3, 'a3', 'Sæglópur', 'Sigur Rós', 'Ágætis byrjun', 'Sigur Rós', 'Post-Rock', 'EMI'),
                   (4, 'a4', 'Intro', 'Nord', 'Drømmesang', 'Nord', 'Folk', 'Label'),
                   (5, 'a5', 'Weg', 'De', 'Straße', 'De', 'Pop', 'Label'),
                   (6, 'a6', 'Dots', 'Art', '...', 'Art', 'Noise', 'Label'),
                   (7, NULL, 'Animal', 'Orphan', 'Animal', 'Orphan', 'Rock', 'Label');
                 INSERT INTO track_search_fts
                   SELECT id, album_id, title, display_artist, album, album_artist_display,
                          canonical_genre, publisher, '', ''
                   FROM tracks;",
            )
            .unwrap();

        let matched = |query: &str| {
            let search = parse(query).unwrap();
            let mut found: Vec<String> = album_ids(&connection, &search)
                .unwrap()
                .into_iter()
                .collect();
            found.sort();
            found
        };

        assert_eq!(matched("album:\"animal\""), vec!["a1"]);
        assert_eq!(matched("album:\"agaetis byrjun\""), vec!["a3"]);
        assert_eq!(matched("album:\"drommesang\""), vec!["a4"]);
        assert_eq!(matched("album:\"strasse\""), vec!["a5"]);
        assert_eq!(matched("album:\"...\""), vec!["a6"]);
        assert_eq!(matched("\"animal\""), vec!["a1"]);
        assert_eq!(matched("title:\"saeglopur\""), vec!["a3"]);
        assert_eq!(
            matched("album:\"animal\" OR album:\"strasse\""),
            vec!["a1", "a5"]
        );

        let search = parse("album:\"animal\"").unwrap();
        let tables = Tables {
            singles: false,
            sound: false,
            rated_tracks: false,
            artist_identities: false,
            score_credits: false,
        };
        let mut sql = String::from("SELECT a.id FROM albums AS a WHERE 1 = 1");
        let mut params = Vec::new();
        push_album_predicates(&mut sql, &mut params, &search, tables);
        let plan: Vec<String> = connection
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .query_map(params_from_iter(params.iter()), |row| row.get(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            plan.iter()
                .any(|detail| detail.contains("track_search_fts")),
            "expected FTS5 plan, got {plan:?}"
        );
        assert!(
            plan.iter().all(|detail| !detail.contains("search_track")),
            "must not read tracks table, got {plan:?}"
        );
    }
}
