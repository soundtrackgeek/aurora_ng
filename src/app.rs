//! The main window: Artists → Albums → Tracks, or a wall of album covers,
//! with a now-playing bar.

use crate::{
    audio::Audio,
    covers,
    history::{History, Outcome, Session, Stats, TrackInfo},
    library::{Album, Artist, Catalog, Track, catalog_path},
    music_library, popularity,
    rating::{self, Change, Love, PendingRating, Stars, Values},
    rating_log::{self, TrackNames},
    search, search_help,
    settings::SeekBarColour,
    settings::{self, SavedWindow, Settings},
    shortcuts,
    sound_map::SoundMap,
    sync_errors,
    text_input::{InputEvent, TextInput},
    update::{self, Release},
    waveform::Waveform,
};
use gpui::{
    Bounds, ClickEvent, Context, Div, Entity, FocusHandle, Focusable, ImageSource, KeyDownEvent,
    ListAlignment, ListOffset, ListState, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, Pixels, RenderImage, Resource, ScrollStrategy, SharedString, Stateful,
    Subscription, Task, UniformListScrollHandle, Window, WindowBounds, actions, canvas, div, fill,
    img, list, point, prelude::*, px, relative, rgb, rgba, size, svg, uniform_list,
};
use rusqlite::InterruptHandle;
use std::{
    cell::Cell,
    collections::{HashMap, HashSet, VecDeque},
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

const ROW_HEIGHT: Pixels = px(30.);
const TICK: Duration = Duration::from_millis(250);
/// How often to see whether Music Library has changed the catalog.
const CATALOG_CHECK: Duration = Duration::from_secs(2);
/// Keystrokes this close together build one search, like "pink f".
const TYPE_AHEAD_WINDOW: Duration = Duration::from_millis(1000);
/// A search starts once typing has paused this long, so it does not run for
/// every letter of a query. Enter searches right away.
const SEARCH_DELAY: Duration = Duration::from_millis(450);

/// Cover wall tiles: the square cover, then two lines of text when there is room.
const TILE_MIN: f32 = 50.;
const TILE_MAX: f32 = 500.;
/// Tiles narrower than this show only the cover.
const TILE_MIN_FOR_TEXT: f32 = 100.;
/// From this cover size, every cover shows its album's info under the title,
/// and the details panel leaves it out.
const TILE_MIN_FOR_INFO: f32 = 300.;
/// Room for the title and artist lines under a cover.
const TILE_TEXT_HEIGHT: Pixels = px(52.);
/// Room for the info, chart and rating lines under the title on big covers.
const TILE_INFO_HEIGHT: Pixels = px(66.);
/// Memory for thumbnails; the ones off screen longest are dropped past this.
const COVER_MEMORY_BYTES: usize = 192 * 1024 * 1024;
/// How long to wait before giving Music Library a rating again, when it was
/// busy, and when it turned the file down.
const RATING_SYNC_RETRY: Duration = Duration::from_secs(30);
const RATING_SYNC_RETRY_AFTER_ERROR: Duration = Duration::from_secs(10 * 60);
/// How long "Rating saved" and the like stay in the now-playing bar.
const RATING_STATUS_TIME: Duration = Duration::from_secs(6);

actions!(aurora, [FocusSearch]);

pub(crate) mod color {
    pub const BACKGROUND: u32 = 0x0e1016;
    pub const PANEL: u32 = 0x141720;
    pub const BORDER: u32 = 0x222634;
    pub const TEXT: u32 = 0xe6e8ef;
    pub const MUTED: u32 = 0x868ca0;
    pub const HOVER: u32 = 0x1b1f2b;
    pub const SELECTED: u32 = 0x23304a;
    pub const ACCENT: u32 = 0x5eead4;
    pub const ACCENT_HOVER: u32 = 0x99f6e4;
    pub const BAR: u32 = 0x2a2f3f;
    pub const ERROR: u32 = 0xf87171;
    pub const STAR: u32 = 0xfbbf24;
    pub const LOVE: u32 = 0xf472b6;
    /// Chart labels, like "HOT" and "UK" after a track's title.
    pub const CHART: u32 = 0xc084fc;
    /// The flame on an album's most-listened tracks on Last.fm.
    pub const FLAME: u32 = 0xfb923c;
    /// A Rank whose album has every track rated.
    pub const COMPLETE: u32 = 0x78d5a1;
    /// Empty stars and hearts.
    pub const UNSET: u32 = 0x3a4052;
    /// The waveform in the seek bar: played from start to end of the track,
    /// then what is still to come.
    pub const WAVE_PLAYED_START: u32 = 0xe879f9;
    pub const WAVE_PLAYED_END: u32 = 0xc026d3;
    pub const WAVE_START: u32 = 0x4c2d6e;
    pub const WAVE_END: u32 = 0x1e5f5a;
    /// The coloured seek bar, as in Aurora: dull to bright, narrow to wide,
    /// and seconds without sound.
    pub const BRIGHTNESS: [u32; 3] = [0x3b4cc0, 0xc056d6, 0xffd166];
    pub const WIDTH: [u32; 3] = [0xff8a3d, 0xa855f7, 0x22d3ee];
    pub const SILENT: u32 = 0x5b6573;
    /// The section ticks in the seek bar.
    pub const SECTION: u32 = 0x6b6f86;
    /// The marker where the main part starts, and the skip button.
    pub const MAIN_PART: u32 = 0x8fdde8;
}

/// An item in the cover wall's list: a row of covers (or a `group:`
/// header), or the details of the open album, which sits right under its row.
#[derive(Clone, Copy, PartialEq, Debug)]
enum WallItem {
    Row(usize),
    Details,
}

/// A row of the cover wall.
#[derive(Clone, Copy, PartialEq, Debug)]
enum WallRow {
    /// The header of `wall_groups[group]`, above its covers.
    Header { group: usize },
    /// The covers at wall positions `start..end`.
    Covers { start: usize, end: usize },
}

impl WallRow {
    /// The first wall position on or after the row.
    fn start(self, groups: &[search::WallGroup]) -> usize {
        match self {
            Self::Header { group } => groups[group].start,
            Self::Covers { start, .. } => start,
        }
    }
}

enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Installing(Release),
    Failed(String),
}

/// The matching album ids, `group:sound`'s descriptors, `sort:vibe`'s scores,
/// TMDB credit / book grouping labels, and `sort:added..` / `sort:..added`
/// order keys when requested.
struct SearchOutput {
    ids: Option<HashSet<String>>,
    sound: Option<HashMap<String, u8>>,
    vibe: Option<crate::vibe::Scores>,
    credit_group: Option<HashMap<String, String>>,
    added: Option<HashMap<String, i64>>,
}

type SearchResult = Result<SearchOutput, String>;

enum SearchState {
    Idle,
    /// The query being run.
    Searching(String),
    Failed(String),
}

enum LoadState {
    Loading,
    Ready,
    Failed(String),
}

/// Work on a rating or Love, done in the background one at a time, in order.
#[derive(Clone)]
enum RatingJob {
    /// Write the change into the MP3.
    Save {
        path: PathBuf,
        album_id: String,
        title: String,
        change: Change,
        /// For the rating log.
        names: TrackNames,
    },
    /// Have Music Library read an MP3 that was saved.
    Sync { path: PathBuf, album_id: String },
}

impl RatingJob {
    /// The rating a waiting or running save will give its track.
    fn saving_rating(&self, track: &Path) -> Option<Option<i64>> {
        match self {
            Self::Save {
                path,
                change: Change::Rating(stars),
                ..
            } if path == track => Some(stars.map(Stars::points)),
            _ => None,
        }
    }
}

struct RatingStatus {
    text: String,
    error: bool,
    at: Instant,
}

struct Loaded {
    catalog: Catalog,
    /// [`Catalog::latest_import`] when the albums were read.
    import: Option<i64>,
    search_values: search_help::CatalogValues,
    artists: Vec<Artist>,
    covers: Result<usize, String>,
}

/// A cover on the wall. The numbers are the wall frame it was last on screen,
/// so jobs and thumbnails that scrolled away can be cancelled or dropped.
enum Cover {
    /// Dropping the task cancels the job if it has not started.
    Loading {
        _task: Task<()>,
        wanted: u64,
        /// A smaller thumbnail to show until the new one is ready.
        previous: Option<Arc<RenderImage>>,
    },
    Ready {
        image: Arc<RenderImage>,
        size: u32,
        used: u64,
    },
    Missing,
}

pub struct AuroraApp {
    focus_handle: FocusHandle,
    load_state: LoadState,
    catalog: Option<Catalog>,
    /// The import the shown albums are from; a newer one means they have to
    /// be read again.
    catalog_import: Option<i64>,
    next_catalog_check: Instant,
    /// Reads the changed catalog.
    catalog_task: Option<Task<()>>,
    /// The library changed after the shown search ran, so Enter runs it again.
    search_outdated: bool,
    /// Every album artist in the catalog.
    library: Vec<Artist>,
    library_album_count: usize,
    /// The artists and albums shown: the library, or what the search found.
    artists: Vec<Artist>,
    album_count: usize,

    search_input: Entity<TextInput>,
    search_help_open: bool,
    search_values: search_help::CatalogValues,
    /// Recent searches, newest first.
    search_history: Vec<String>,
    /// Position in `search_history` while stepping with Up/Down; `None` when
    /// editing live text.
    search_history_index: Option<usize>,
    /// Text typed before stepping into `search_history`, restored on Down.
    search_draft: String,
    /// The query the shown albums match; `None` shows the whole library.
    search: Option<String>,
    search_state: SearchState,
    /// The delay before searching, then the search itself. Replacing it
    /// cancels both.
    search_task: Option<Task<()>>,
    /// Stops a search the catalog is still running when a newer one starts.
    search_interrupt: Option<InterruptHandle>,
    /// Whether the search filters the albums, rather than only sorting them.
    filtered: bool,
    /// The cover wall's order from `sort:`; the wall lists artist by artist
    /// without one.
    sort: Option<search::Sort>,
    /// What `group:` puts the wall's albums together by.
    group: Option<search::WallGrouping>,
    /// The groups on the wall, in wall order. Empty without a group.
    wall_groups: Vec<search::WallGroup>,
    /// The wall's rows for the current columns: covers, and headers when
    /// grouping.
    wall_rows: Vec<WallRow>,
    /// The draw `sort:random` shows; a new seed shuffles again.
    shuffle_seed: u64,
    /// Wall position → album, counting albums artist by artist. Empty
    /// without a sort.
    wall_order: Vec<usize>,
    /// The other way round: album → wall position.
    wall_position: Vec<usize>,
    _search_events: Subscription,

    /// Where each artist's albums start in the cover wall, which lists every
    /// album in artist order.
    album_offsets: Vec<usize>,
    /// How many albums have a cover, or why none do.
    covers_found: Result<usize, String>,

    cover_wall: bool,
    /// Rows of covers, plus the open album's details when there is one.
    wall_list: ListState,
    /// The wall position of the album whose details are open.
    open_album: Option<usize>,
    /// Frames left to scroll newly opened details into view; their height is
    /// only known once they have been drawn.
    reveal_details: u8,
    wall_columns: usize,
    wall_row_height: Pixels,
    /// Cover width in pixels, set with the slider.
    tile_size: f32,
    /// The thumbnail size the wall is drawn with, from the tile size.
    thumbnail_size: u32,
    dragging_size: bool,
    size_slider_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Counts renders, to tell which covers are still on screen.
    wall_frame: u64,
    covers: HashMap<usize, Cover>,
    thumbnail_dir: Option<PathBuf>,
    /// Thumbnails dropped from memory, to be removed from the GPU on the next render.
    stale_images: Vec<Arc<RenderImage>>,

    selected_artist: Option<usize>,
    selected_album: Option<usize>,
    selected_track: Option<usize>,
    tracks: Vec<Track>,
    tracks_error: Option<String>,
    /// Where the Last.fm counts behind the 🔥 tracks are read and saved.
    popularity: popularity::Sources,
    /// Ranks the open album's tracks, then asks Last.fm about the rest.
    _popularity_task: Option<Task<()>>,
    artist_scroll: UniformListScrollHandle,
    album_scroll: UniformListScrollHandle,
    track_scroll: UniformListScrollHandle,

    audio: Result<Audio, String>,
    /// The album that is playing, which stays put while you browse elsewhere.
    queue: Vec<Track>,
    queue_album: SharedString,
    /// The playing album's genre, saved with each listen.
    queue_genre: Option<String>,
    current: Option<usize>,
    playback_error: Option<String>,
    dragging_seek: bool,
    seek_bar_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The playing track's waveform, drawn in the seek bar once it has
    /// been read from the file.
    waveform: Option<(PathBuf, Arc<Waveform>)>,
    _waveform_task: Option<Task<()>>,
    /// The playing track's brightness, width, sections and main part, from
    /// Music Library's timeline.
    sound_map: Option<(PathBuf, Arc<SoundMap>)>,
    _sound_map_task: Option<Task<()>>,
    seek_bar_colour: SeekBarColour,
    /// The listening history shared with Aurora and Music Library.
    history: Option<History>,
    /// The listen to the track playing now.
    session: Option<Session>,
    /// The playing track's plays and listening time before this listen.
    track_stats: Option<(String, Stats)>,
    _stats_task: Option<Task<()>>,

    type_ahead: String,
    type_ahead_at: Instant,
    _ticker: Task<()>,
    /// Receives the Windows-wide shortcuts (Ctrl+Alt+P and so on).
    _shortcut_listener: Task<()>,

    update: UpdateState,
    /// Checks for updates at startup and then every 30 minutes.
    _update_checker: Task<()>,

    /// The settings the app started with: the album to go back to once the
    /// library has loaded, and what to save if it closes before then.
    restore: Settings,
    /// Where the window is, kept so the settings can be saved without it.
    window_bounds: Option<WindowBounds>,

    /// Ratings waiting their turn, oldest first.
    rating_jobs: VecDeque<RatingJob>,
    /// The rating job running now; dropping the task does not stop it.
    rating_running: Option<(RatingJob, Task<()>)>,
    /// Ratings saved in MP3s that Music Library has not read yet; they are
    /// shown instead of the catalog's until it has.
    pending_ratings: Vec<PendingRating>,
    /// When to hand the pending ratings to Music Library again.
    next_rating_sync: Instant,
    rating_status: Option<RatingStatus>,
    /// The star under the mouse, to preview the rating it gives: where the
    /// stars are, the track id, and the star.
    star_hover: Option<(&'static str, i64, u8)>,
}

/// Reads every album from the catalog.
fn load_library() -> Result<Loaded, String> {
    let catalog = Catalog::open(&catalog_path()?)?;
    // Before the albums: an import that finishes meanwhile is read next time.
    let import = catalog.latest_import();
    let artists = catalog.artists()?;
    let search_values = search_help::CatalogValues::from_library(&artists);
    let covers = if catalog.has_covers() {
        Ok(artists
            .iter()
            .flat_map(|artist| &artist.albums)
            .filter(|album| album.cover.is_some())
            .count())
    } else {
        Err("This Music Library catalog does not list album covers.".to_owned())
    };
    Ok(Loaded {
        catalog,
        import,
        search_values,
        artists,
        covers,
    })
}

impl AuroraApp {
    pub fn new(settings: Settings, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle);

        let search_input = cx.new(|cx| {
            TextInput::new(
                "Search albums — aartist:\"bon jovi\", year:1980..1989 AND cr:..99   (Ctrl+K)",
                cx,
            )
        });
        let search_events = cx.subscribe_in(&search_input, window, Self::on_search_event);

        // Remember how everything looks for next time.
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, _| {
                this.window_bounds = Some(window.window_bounds());
                this.current_settings().save();
                this.close_history();
            })
            .ok();
            true
        });

        // Reading 74k albums takes a moment, so it happens off the UI thread.
        let loading = cx.background_executor().spawn(async { load_library() });
        cx.spawn(async move |this, cx| {
            let result = loading.await;
            this.update(cx, |this, cx| this.finish_loading(result, cx))
                .ok();
        })
        .detach();

        let ticker = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        });

        let shortcut_listener = cx.spawn(async move |this, cx| {
            let events = shortcuts::start();
            while let Ok(event) = events.recv().await {
                if this
                    .update(cx, |this, cx| this.on_shortcut(event, cx))
                    .is_err()
                {
                    break;
                }
            }
        });

        let update_checker = cx.spawn(async move |this, cx| {
            loop {
                if this
                    .update(cx, |this, cx| this.check_for_updates(cx))
                    .is_err()
                {
                    break;
                }
                cx.background_executor().timer(update::CHECK_INTERVAL).await;
            }
        });

        Self {
            focus_handle,
            load_state: LoadState::Loading,
            catalog: None,
            catalog_import: None,
            next_catalog_check: Instant::now(),
            catalog_task: None,
            search_outdated: false,
            library: Vec::new(),
            library_album_count: 0,
            artists: Vec::new(),
            album_count: 0,
            search_input,
            search_help_open: false,
            search_values: search_help::CatalogValues::default(),
            search_history: settings.search_history.clone(),
            search_history_index: None,
            search_draft: String::new(),
            search: None,
            search_state: SearchState::Idle,
            search_task: None,
            search_interrupt: None,
            filtered: false,
            sort: None,
            group: None,
            wall_groups: Vec::new(),
            wall_rows: Vec::new(),
            shuffle_seed: settings.shuffle_seed.unwrap_or_else(search::new_seed),
            wall_order: Vec::new(),
            wall_position: Vec::new(),
            _search_events: search_events,
            album_offsets: Vec::new(),
            covers_found: Ok(0),
            cover_wall: settings.cover_wall,
            wall_list: ListState::new(0, ListAlignment::Top, px(600.)),
            open_album: None,
            reveal_details: 0,
            wall_columns: 1,
            wall_row_height: px(0.),
            tile_size: if settings.cover_size.is_finite() {
                settings.cover_size.clamp(TILE_MIN, TILE_MAX)
            } else {
                settings::DEFAULT_COVER_SIZE
            },
            thumbnail_size: covers::THUMBNAIL_SIZES[0],
            dragging_size: false,
            size_slider_bounds: Rc::new(Cell::new(Bounds::default())),
            wall_frame: 0,
            covers: HashMap::new(),
            thumbnail_dir: covers::thumbnail_dir(),
            stale_images: Vec::new(),
            selected_artist: None,
            selected_album: None,
            selected_track: None,
            tracks: Vec::new(),
            popularity: popularity::Sources::new(catalog_path().ok()),
            _popularity_task: None,
            tracks_error: None,
            artist_scroll: UniformListScrollHandle::new(),
            album_scroll: UniformListScrollHandle::new(),
            track_scroll: UniformListScrollHandle::new(),
            audio: Audio::new(),
            queue: Vec::new(),
            queue_album: SharedString::default(),
            queue_genre: None,
            current: None,
            playback_error: None,
            dragging_seek: false,
            seek_bar_bounds: Rc::new(Cell::new(Bounds::default())),
            waveform: None,
            _waveform_task: None,
            sound_map: None,
            _sound_map_task: None,
            seek_bar_colour: settings.seek_bar_colour,
            history: History::open().ok(),
            session: None,
            track_stats: None,
            _stats_task: None,
            type_ahead: String::new(),
            type_ahead_at: Instant::now(),
            _ticker: ticker,
            _shortcut_listener: shortcut_listener,
            update: UpdateState::Idle,
            _update_checker: update_checker,
            restore: settings,
            window_bounds: None,
            rating_jobs: VecDeque::new(),
            rating_running: None,
            pending_ratings: rating::load_pending(),
            // Ratings left from last time go to Music Library once the app is up.
            next_rating_sync: Instant::now() + Duration::from_secs(5),
            rating_status: None,
            star_hover: None,
        }
    }

    fn finish_loading(&mut self, result: Result<Loaded, String>, cx: &mut Context<Self>) {
        match result {
            Ok(Loaded {
                catalog,
                import,
                search_values,
                artists,
                covers,
            }) => {
                self.catalog_import = import;
                self.covers_found = covers;
                self.search_values = search_values;
                self.catalog = Some(catalog);
                self.library_album_count = artists.iter().map(|artist| artist.albums.len()).sum();
                self.library = artists;
                self.set_artists(self.library.clone());
                self.load_state = LoadState::Ready;
                self.reset_wall_items();
                if !self.restore_album(cx) && !self.artists.is_empty() {
                    self.select_artist(0, cx);
                }
                // Search again for what was shown last time; the album
                // stays selected if it is among the results.
                if !self.restore.search.is_empty() {
                    let query = self.restore.search.clone();
                    self.search_input
                        .update(cx, |input, cx| input.set_text(query, cx));
                    self.run_search(cx);
                }
            }
            Err(error) => self.load_state = LoadState::Failed(error),
        }
        cx.notify();
    }

    // ── Catalog changes ─────────────────────────────────────────────────

    /// Reads the library again in the background when Music Library has
    /// changed the catalog: an album was added, retagged, renamed or rated.
    fn tick_catalog(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.load_state, LoadState::Ready)
            || self.catalog_task.is_some()
            || self.saving_ratings()
            || Instant::now() < self.next_catalog_check
        {
            return;
        }
        self.next_catalog_check = Instant::now() + CATALOG_CHECK;
        let latest = self.catalog.as_ref().and_then(Catalog::latest_import);
        if latest.is_none() || latest == self.catalog_import {
            return;
        }
        let job = cx.background_executor().spawn(async { load_library() });
        self.catalog_task = Some(cx.spawn(async move |this, cx| {
            let result = job.await;
            this.update(cx, |this, cx| {
                this.catalog_task = None;
                this.next_catalog_check = Instant::now() + CATALOG_CHECK;
                // After an error, or a rating given meanwhile, the next check
                // tries again.
                if let Ok(loaded) = result
                    && !this.saving_ratings()
                {
                    this.show_changed_library(loaded, cx);
                }
            })
            .ok();
        }));
    }

    fn saving_ratings(&self) -> bool {
        self.rating_running.is_some() || !self.rating_jobs.is_empty()
    }

    /// Shows a newer reading of the catalog without moving what is on screen.
    fn show_changed_library(&mut self, loaded: Loaded, cx: &mut Context<Self>) {
        let Loaded {
            catalog,
            import,
            search_values,
            artists: mut fresh,
            covers,
        } = loaded;
        self.catalog = Some(catalog);
        self.catalog_import = import;
        self.covers_found = covers;
        self.search_values = search_values;

        let retagged = !crate::library::same_tags(&self.library, &fresh);
        if retagged {
            let old: HashMap<&str, &Album> = self
                .library
                .iter()
                .flat_map(|artist| &artist.albums)
                .map(|album| (album.id.as_str(), album))
                .collect();
            for album in fresh.iter_mut().flat_map(|artist| &mut artist.albums) {
                if let Some(old) = old.get(album.id.as_str()) {
                    album.copy_search_values(old);
                }
            }
            self.library_album_count = fresh.iter().map(|artist| artist.albums.len()).sum();
            self.library = fresh;
            self.show_library_in_place(cx);
        } else {
            // Only ratings and the like: every album stays where it is, even
            // when the wall is sorted by them.
            let fresh: HashMap<&str, &Album> = fresh
                .iter()
                .flat_map(|artist| &artist.albums)
                .map(|album| (album.id.as_str(), album))
                .collect();
            for album in self
                .library
                .iter_mut()
                .chain(self.artists.iter_mut())
                .flat_map(|artist| &mut artist.albums)
            {
                if let Some(fresh) = fresh.get(album.id.as_str()) {
                    album.copy_metrics(fresh);
                }
            }
        }
        self.reload_tracks(retagged, cx);
        // Ratings Music Library has not read yet still count.
        let pending: HashSet<String> = self
            .pending_ratings
            .iter()
            .map(|pending| pending.album_id.clone())
            .collect();
        for album_id in pending {
            self.project_album_from_loaded_tracks(&album_id);
        }
        cx.notify();
    }

    /// Shows the changed library where the old one was: the same search
    /// results, selection, open details, covers and scroll position.
    fn show_library_in_place(&mut self, cx: &mut Context<Self>) {
        let selected = self.selected_album_id();
        let details_were_open = self.open_album.is_some();
        // The album at the top of the wall, and which of its items is there.
        let top = self.wall_list.logical_scroll_top();
        let top_item = (self.album_count > 0 && top.item_ix < self.wall_item_count())
            .then(|| self.wall_item(top.item_ix));
        let top_is_header = matches!(top_item, Some(WallItem::Row(row))
            if matches!(self.wall_rows.get(row), Some(WallRow::Header { .. })));
        let top_album = top_item.map(|_| {
            let (artist, album) = self.wall_album(self.top_wall_album());
            self.artists[artist].albums[album].id.clone()
        });
        // Covers are kept by wall position, which may change.
        let covers: Vec<_> = std::mem::take(&mut self.covers)
            .into_iter()
            .filter(|(ix, _)| *ix < self.album_count)
            .map(|(ix, cover)| {
                let (artist, album) = self.wall_album(ix);
                let album = &self.artists[artist].albums[album];
                (album.id.clone(), album.cover.clone(), cover)
            })
            .collect();

        // A search keeps its albums until it is run again, so none disappears
        // while you look at it.
        let shown: Option<HashSet<String>> = self.filtered.then(|| {
            self.artists
                .iter()
                .flat_map(|artist| &artist.albums)
                .map(|album| album.id.clone())
                .collect()
        });
        let artists = self.matching_artists(shown.as_ref());
        self.search_outdated = self.search.is_some();
        self.set_artists(artists);
        self.update_wall_order();
        self.forget_wall();

        let positions: HashMap<&str, (usize, usize)> = self
            .artists
            .iter()
            .enumerate()
            .flat_map(|(artist_ix, artist)| {
                artist
                    .albums
                    .iter()
                    .enumerate()
                    .map(move |(album_ix, album)| (album.id.as_str(), (artist_ix, album_ix)))
            })
            .collect();
        let find = |id: &str| positions.get(id).copied();
        let mut kept = HashMap::new();
        for (id, path, cover) in covers {
            let place = find(&id)
                .filter(|&(artist, album)| self.artists[artist].albums[album].cover == path);
            match (cover, place) {
                (cover @ Cover::Ready { .. }, Some((artist, album))) => {
                    kept.insert(self.wall_index(artist, album), cover);
                }
                // A cover still loading reports to its old position, so it
                // starts over.
                (
                    Cover::Ready { image, .. }
                    | Cover::Loading {
                        previous: Some(image),
                        ..
                    },
                    _,
                ) => self.stale_images.push(image),
                _ => {}
            }
        }
        let selection = selected.as_deref().and_then(find);
        let top_place = top_album.as_deref().and_then(find);
        self.covers = kept;

        match selection {
            Some((artist, album)) => {
                self.selected_artist = Some(artist);
                self.selected_album = Some(album);
                if details_were_open {
                    self.open_album = Some(self.wall_index(artist, album));
                    self.reset_wall_items();
                }
            }
            None if !self.artists.is_empty() => self.select_artist(0, cx),
            None => {
                self.selected_artist = None;
                self.select_album(0, cx);
            }
        }

        if let Some((artist, album)) = top_place {
            let row = self.row_of(self.wall_index(artist, album));
            let item_ix = match top_item {
                Some(WallItem::Details) if self.details_row() == Some(row) => row + 1,
                _ if top_is_header
                    && row > 0
                    && matches!(self.wall_rows[row - 1], WallRow::Header { .. }) =>
                {
                    self.row_item(row - 1)
                }
                _ => self.row_item(row),
            };
            self.wall_list.scroll_to(ListOffset {
                item_ix,
                offset_in_item: top.offset_in_item,
            });
        }
    }

    /// Reads the open album's and the playing album's tracks again: their
    /// tags may have changed, and their files may have been renamed.
    fn reload_tracks(&mut self, retagged: bool, cx: &mut Context<Self>) {
        let selected = self.selected_album_id();
        let read = |id: &str| -> Option<Vec<Track>> {
            let tracks = self.catalog.as_ref()?.tracks(id).ok()?;
            (!tracks.is_empty()).then_some(tracks)
        };
        let open = selected.as_deref().and_then(read);
        let queue_id = self.queue.first().map(|track| track.album_id.clone());
        let playing = queue_id.as_deref().and_then(read);

        if let Some(mut tracks) = open {
            for old in &self.tracks {
                let id = crate::library::same_track(&tracks, old).map(|track| track.id);
                if let Some(track) = tracks.iter_mut().find(|track| Some(track.id) == id) {
                    track.popular = old.popular;
                }
            }
            self.selected_track = self
                .selected_track
                .and_then(|ix| self.tracks.get(ix))
                .and_then(|old| crate::library::same_track(&tracks, old))
                .map(|track| track.id)
                .and_then(|id| tracks.iter().position(|track| track.id == id));
            self.tracks = tracks;
            self.tracks_error = None;
            if retagged
                && let Some(artist) = self.selected_artist
                && let Some(album_id) = selected
            {
                self.load_popularity(self.artists[artist].name.clone(), album_id, cx);
            }
        }

        if let Some(tracks) = playing {
            let old_path = self.current_track().map(|track| track.path.clone());
            for queued in &mut self.queue {
                if let Some(track) = crate::library::same_track(&tracks, queued) {
                    let popular = queued.popular;
                    *queued = track.clone();
                    queued.popular = popular;
                }
            }
            let new_path = self.current_track().map(|track| track.path.clone());
            if let (Some(old_path), Some(new_path)) = (old_path, new_path)
                && old_path != new_path
            {
                // The same sound under another name.
                if let Some((path, _)) = &mut self.waveform
                    && *path == old_path
                {
                    path.clone_from(&new_path);
                }
                if let Some((path, _)) = &mut self.sound_map
                    && *path == old_path
                {
                    *path = new_path;
                }
                self.load_waveform(cx);
            }
            if let Some(album) = self
                .library
                .iter()
                .flat_map(|artist| &artist.albums)
                .find(|album| Some(&album.id) == queue_id.as_ref())
            {
                self.queue_album = album.title.clone().into();
                self.queue_genre.clone_from(&album.genre);
            }
        }
        self.show_known_values();
    }

    // ── Settings ────────────────────────────────────────────────────────

    /// Goes back to the album that was selected when the app last closed,
    /// with its details open again if they were. False if it is gone.
    fn restore_album(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.restore.album_id.as_deref() else {
            return false;
        };
        let Some((artist, album)) = self.find_album(id) else {
            return false;
        };
        self.selected_artist = Some(artist);
        self.select_album(album, cx);

        if let Some(track_id) = self.restore.track_id {
            self.selected_track = self.tracks.iter().position(|track| track.id == track_id);
            if let Some(track) = self.selected_track {
                self.track_scroll
                    .scroll_to_item(track, ScrollStrategy::Center);
            }
        }

        let ix = self.wall_index(artist, album);
        if self.cover_wall && self.restore.details_open {
            self.open_details(ix);
        }
        self.scroll_wall_to_album(ix);
        self.artist_scroll
            .scroll_to_item(artist, ScrollStrategy::Center);
        self.album_scroll
            .scroll_to_item(album, ScrollStrategy::Center);
        true
    }

    /// How the app looks right now, to open the same way next time.
    fn current_settings(&self) -> Settings {
        // Until the library has loaded, keep the album from last time.
        let (album_id, details_open, track_id) = if matches!(self.load_state, LoadState::Ready) {
            (
                self.selected_artist
                    .zip(self.selected_album)
                    .map(|(artist, album)| self.artists[artist].albums[album].id.clone()),
                self.open_album.is_some(),
                self.selected_track
                    .and_then(|ix| self.tracks.get(ix))
                    .map(|track| track.id),
            )
        } else {
            (
                self.restore.album_id.clone(),
                self.restore.details_open,
                self.restore.track_id,
            )
        };
        let window = match self.window_bounds {
            Some(bounds) => {
                let maximized = !matches!(bounds, WindowBounds::Windowed(_));
                let bounds = bounds.get_bounds();
                Some(SavedWindow {
                    x: f32::from(bounds.origin.x),
                    y: f32::from(bounds.origin.y),
                    width: f32::from(bounds.size.width),
                    height: f32::from(bounds.size.height),
                    maximized,
                })
            }
            None => self.restore.window,
        };
        Settings {
            cover_wall: self.cover_wall,
            cover_size: self.tile_size,
            album_id,
            details_open,
            track_id,
            search: match self.load_state {
                LoadState::Ready => self.search.clone().unwrap_or_default(),
                _ => self.restore.search.clone(),
            },
            search_history: self.search_history.clone(),
            shuffle_seed: Some(self.shuffle_seed),
            window,
            seek_bar_colour: self.seek_bar_colour,
        }
    }

    // ── Search ──────────────────────────────────────────────────────────

    fn on_search_event(
        &mut self,
        _: &Entity<TextInput>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Changed => {
                self.search_history_index = None;
                self.search_draft.clear();
                self.schedule_search(cx);
            }
            InputEvent::Submit => {
                self.search_help_open = false;
                self.search_history_index = None;
                self.search_draft.clear();
                let ran = self.run_search(cx);
                // Enter on a random sort that is already shown draws again.
                if !ran && self.sort == Some(search::Sort::Random) {
                    self.reshuffle(cx);
                } else if !matches!(self.search_state, SearchState::Failed(_))
                    && self.sort != Some(search::Sort::Random)
                {
                    window.focus(&self.focus_handle);
                }
            }
            // Esc clears the search; a second Esc leaves the box.
            InputEvent::Cancel => {
                if self.search_help_open {
                    self.search_help_open = false;
                } else if self.search_text(cx).is_empty() {
                    window.focus(&self.focus_handle);
                } else {
                    self.search_history_index = None;
                    self.search_draft.clear();
                    self.search_input
                        .update(cx, |input, cx| input.set_text("", cx));
                    self.run_search(cx);
                }
            }
            InputEvent::HistoryPrevious => {
                let current = self.search_text(cx);
                if let Some(next_text) = step_history_previous(
                    &self.search_history,
                    &mut self.search_history_index,
                    &mut self.search_draft,
                    &current,
                ) {
                    self.search_input
                        .update(cx, |input, cx| input.set_text(next_text, cx));
                    self.schedule_search(cx);
                }
            }
            InputEvent::HistoryNext => {
                if let Some(next_text) = step_history_next(
                    &self.search_history,
                    &mut self.search_history_index,
                    &mut self.search_draft,
                ) {
                    self.search_input
                        .update(cx, |input, cx| input.set_text(next_text, cx));
                    self.schedule_search(cx);
                }
            }
            InputEvent::Complete => {
                let current = self.search_text(cx);
                if let Some((_, completed)) =
                    search_help::suggestions(&current, &self.search_values)
                        .into_iter()
                        .next()
                    && completed != current
                {
                    self.search_history_index = None;
                    self.search_draft.clear();
                    self.search_input
                        .update(cx, |input, cx| input.set_text(completed, cx));
                    self.schedule_search(cx);
                }
            }
        }
        cx.notify();
    }

    fn schedule_search(&mut self, cx: &mut Context<Self>) {
        self.search_task = None;
        if let Some(interrupt) = self.search_interrupt.take() {
            interrupt.interrupt();
        }
        self.search_state = SearchState::Idle;
        let query = self.search_text(cx);
        if query.trim().is_empty() {
            self.run_search(cx);
        } else if let Err(error) = search_help::parse(query.trim()) {
            self.search_state = SearchState::Failed(error);
        } else {
            self.search_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SEARCH_DELAY).await;
                this.update(cx, |this, cx| this.run_search(cx)).ok();
            }));
        }
        cx.notify();
    }

    fn search_text(&self, cx: &Context<Self>) -> String {
        self.search_input.read(cx).text().to_owned()
    }

    /// Searches for what is in the box now, unless those albums are already
    /// shown. False when there was nothing new to search for.
    fn run_search(&mut self, cx: &mut Context<Self>) -> bool {
        if !matches!(self.load_state, LoadState::Ready) {
            return false;
        }
        let query = self.search_text(cx).trim().to_owned();
        match &self.search_state {
            SearchState::Searching(running) if *running == query => return false,
            SearchState::Idle
                if self.search.as_deref().unwrap_or("") == query && !self.search_outdated =>
            {
                self.search_task = None;
                return false;
            }
            _ => {}
        }
        self.search_task = None;
        if let Some(interrupt) = self.search_interrupt.take() {
            interrupt.interrupt();
        }
        cx.notify();

        let (parsed, view) = match search_help::parse(&query) {
            Ok(parsed) => parsed,
            Err(error) => {
                self.search_state = SearchState::Failed(error);
                return true;
            }
        };
        // `group:sound` reads the albums' descriptors from Aurora's file.
        let wants_sound = view
            .group
            .is_some_and(|group| group.field == search::GroupField::Sound);
        // `group:actor` / `group:director` / etc. read TMDB score credits on demand.
        let credit_group_field = view
            .group
            .map(|group| group.field)
            .filter(|field| field.is_score_credit());
        // `sort:vibe` ranks by the search's first `vibe:` description.
        let vibe = (view.sort == Some(search::Sort::Vibe))
            .then(|| parsed.vibes().first().map(|text| (*text).to_owned()))
            .flatten();
        // `sort:added..` / `sort:..added` read addition order from the catalog
        // and Aurora's `album_additions`.
        let wants_added = matches!(view.sort, Some(search::Sort::Added { .. }));
        if parsed.is_empty() && !wants_sound && credit_group_field.is_none() && !wants_added {
            // Nothing to filter, though there may be a sort or group.
            self.search_state = SearchState::Idle;
            if !query.is_empty() {
                settings::record_search_history(&mut self.search_history, &query);
            }
            self.search = (!query.is_empty()).then_some(query);
            self.sort = view.sort;
            self.group = view.group;
            self.show_matches(None, cx);
            return true;
        }
        // A connection of its own, so the search runs off the UI thread.
        let catalog = match catalog_path().and_then(|path| Catalog::open(&path)) {
            Ok(catalog) => catalog,
            Err(error) => {
                self.search_state = SearchState::Failed(error);
                return true;
            }
        };
        self.search_interrupt = Some(catalog.interrupt_handle());
        self.search_state = SearchState::Searching(query.clone());
        let job = cx.background_executor().spawn(async move {
            let ids = if parsed.is_empty() {
                None
            } else {
                Some(catalog.search_album_ids(&parsed)?)
            };
            let sound = wants_sound.then(|| catalog.sound_tops()).transpose()?;
            let vibe = vibe.map(|text| catalog.vibe_scores(&text)).transpose()?;
            let credit_group = credit_group_field
                .map(|field| catalog.score_credit_group_labels(field))
                .transpose()?;
            let added = wants_added
                .then(|| catalog.album_added_order())
                .transpose()?;
            Ok(SearchOutput {
                ids,
                sound,
                vibe,
                credit_group,
                added,
            })
        });
        self.search_task = Some(cx.spawn(async move |this, cx| {
            let result = job.await;
            this.update(cx, |this, cx| this.finish_search(query, view, result, cx))
                .ok();
        }));
        true
    }

    fn finish_search(
        &mut self,
        query: String,
        view: search::View,
        result: SearchResult,
        cx: &mut Context<Self>,
    ) {
        // Ignore a search that was replaced while it ran.
        if !matches!(&self.search_state, SearchState::Searching(running) if *running == query) {
            return;
        }
        self.search_interrupt = None;
        self.search_task = None;
        match result {
            Ok(output) => {
                for album in self
                    .library
                    .iter_mut()
                    .flat_map(|artist| artist.albums.iter_mut())
                {
                    if let Some(sound) = &output.sound {
                        album.sound = sound.get(&album.id).copied();
                    }
                    if let Some(vibe) = &output.vibe {
                        album.vibe = vibe.get(&album.id).copied();
                    }
                    if let Some(credit_group) = &output.credit_group {
                        album.credit_group = credit_group.get(&album.id).cloned();
                    }
                    if let Some(added) = &output.added {
                        album.added = added.get(&album.id).copied();
                    }
                }
                self.search_state = SearchState::Idle;
                settings::record_search_history(&mut self.search_history, &query);
                self.search = Some(query);
                self.sort = view.sort;
                self.group = view.group;
                self.show_matches(output.ids.as_ref(), cx);
            }
            Err(error) => self.search_state = SearchState::Failed(error),
        }
        cx.notify();
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_history_index = None;
        self.search_draft.clear();
        self.search_input
            .update(cx, |input, cx| input.set_text("", cx));
        self.run_search(cx);
        window.focus(&self.focus_handle);
    }

    fn focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.search_input.focus_handle(cx));
        self.search_input
            .update(cx, |input, cx| input.select_all_text(cx));
    }

    /// The library's albums with these ids, or all of them, by artist.
    fn matching_artists(&self, ids: Option<&HashSet<String>>) -> Vec<Artist> {
        match ids {
            None => self.library.clone(),
            Some(ids) => self
                .library
                .iter()
                .filter_map(|artist| {
                    let albums: Vec<Album> = artist
                        .albums
                        .iter()
                        .filter(|album| ids.contains(&album.id))
                        .cloned()
                        .collect();
                    (!albums.is_empty()).then(|| Artist {
                        name: artist.name.clone(),
                        sort_key: artist.sort_key.clone(),
                        flag: artist.flag.clone(),
                        country: artist.country.clone(),
                        albums,
                    })
                })
                .collect(),
        }
    }

    /// Shows the albums with these ids, or every album. The selected album
    /// stays selected, with its details open, when it is still shown.
    fn show_matches(&mut self, ids: Option<&HashSet<String>>, cx: &mut Context<Self>) {
        let selected_id = self.selected_album_id();
        let details_were_open = self.open_album.is_some();
        self.search_outdated = false;
        let artists = self.matching_artists(ids);
        self.filtered = ids.is_some();
        self.set_artists(artists);
        self.update_wall_order();
        self.forget_wall();

        match selected_id.and_then(|id| self.find_album(&id)) {
            Some((artist, album)) => {
                // Its tracks are already loaded.
                self.selected_artist = Some(artist);
                self.selected_album = Some(album);
                let ix = self.wall_index(artist, album);
                if details_were_open && self.cover_wall {
                    self.open_details(ix);
                }
                self.scroll_wall_to_album(ix);
                self.artist_scroll
                    .scroll_to_item(artist, ScrollStrategy::Center);
                self.album_scroll
                    .scroll_to_item(album, ScrollStrategy::Center);
            }
            None if !self.artists.is_empty() => {
                self.select_artist(0, cx);
                self.scroll_wall_to_album(0);
                self.artist_scroll.scroll_to_item(0, ScrollStrategy::Top);
            }
            None => {
                self.selected_artist = None;
                self.select_album(0, cx);
            }
        }
        cx.notify();
    }

    /// A new draw for `sort:random`, seen from the top of the wall.
    fn reshuffle(&mut self, cx: &mut Context<Self>) {
        self.shuffle_seed = search::new_seed();
        self.update_wall_order();
        self.forget_wall();
        self.scroll_wall_to_album(0);
        cx.notify();
    }

    /// Works out the wall order for the sort and group, if there are any.
    fn update_wall_order(&mut self) {
        self.wall_order = match self.sort {
            Some(sort) => search::wall_order(&self.artists, sort, self.shuffle_seed),
            None => Vec::new(),
        };
        self.wall_groups = Vec::new();
        if let Some(group) = self.group {
            let order = std::mem::take(&mut self.wall_order);
            (self.wall_order, self.wall_groups) = search::group_wall(&self.artists, order, group);
        }
        self.wall_position = vec![0; self.wall_order.len()];
        for (position, &album) in self.wall_order.iter().enumerate() {
            self.wall_position[album] = position;
        }
    }

    /// After the wall's albums moved: drops the covers, which are kept by
    /// wall position, and closes the details.
    fn forget_wall(&mut self) {
        for (_, cover) in self.covers.drain() {
            match cover {
                Cover::Ready { image, .. }
                | Cover::Loading {
                    previous: Some(image),
                    ..
                } => self.stale_images.push(image),
                _ => {}
            }
        }
        self.open_album = None;
        self.reveal_details = 0;
        self.reset_wall_items();
    }

    /// Shows these artists, and works out where their albums are on the wall.
    fn set_artists(&mut self, artists: Vec<Artist>) {
        self.album_offsets = artists
            .iter()
            .scan(0, |offset, artist| {
                let start = *offset;
                *offset += artist.albums.len();
                Some(start)
            })
            .collect();
        self.album_count = artists.iter().map(|artist| artist.albums.len()).sum();
        self.artists = artists;
    }

    /// The shown artist and album with this catalog id.
    fn find_album(&self, id: &str) -> Option<(usize, usize)> {
        self.artists.iter().enumerate().find_map(|(ix, artist)| {
            let album = artist.albums.iter().position(|album| album.id == id)?;
            Some((ix, album))
        })
    }

    fn selected_album_id(&self) -> Option<String> {
        let (artist, album) = self.selected_artist.zip(self.selected_album)?;
        Some(self.artists.get(artist)?.albums.get(album)?.id.clone())
    }

    // ── Browsing ────────────────────────────────────────────────────────

    fn select_artist(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected_artist = Some(ix);
        self.album_scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.select_album(0, cx);
    }

    fn select_album(&mut self, ix: usize, cx: &mut Context<Self>) {
        // The details always belong to the selected album.
        self.close_details();
        self.selected_album = None;
        self.selected_track = None;
        self.tracks.clear();
        self.tracks_error = None;
        self.track_scroll.scroll_to_item(0, ScrollStrategy::Top);

        let (Some(artist), Some(catalog)) = (self.selected_artist, &self.catalog) else {
            return;
        };
        let Some(album) = self.artists[artist].albums.get(ix) else {
            return;
        };
        self.selected_album = Some(ix);
        match catalog.tracks(&album.id) {
            Ok(mut tracks) => {
                self.apply_known_values(&mut tracks);
                self.tracks = tracks;
                let album_artist = self.artists[artist].name.clone();
                self.load_popularity(album_artist, album.id.clone(), cx);
            }
            Err(error) => self.tracks_error = Some(error),
        }
        cx.notify();
    }

    /// Puts a flame on the open album's three most-listened tracks: first
    /// from the counts already saved, then, when some are missing or old,
    /// from Last.fm in the background.
    fn load_popularity(&mut self, album_artist: String, album_id: String, cx: &mut Context<Self>) {
        let generation = popularity::next_generation();
        let lookups: Vec<popularity::Lookup> = self
            .tracks
            .iter()
            .map(|track| popularity::Lookup {
                title: track.title.clone(),
                artist: track.artist.clone(),
            })
            .collect();
        let paths: Vec<PathBuf> = self.tracks.iter().map(|track| track.path.clone()).collect();
        let sources = self.popularity.clone();
        let saved = cx.background_executor().spawn(async move {
            let ranks = sources.cached_ranks(&album_artist, &lookups);
            let stale = sources.needs_refresh(&album_artist, &lookups);
            (ranks, stale.then_some((sources, album_artist, lookups)))
        });
        self._popularity_task = Some(cx.spawn(async move |this, cx| {
            let (ranks, refresh) = saved.await;
            this.update(cx, |this, cx| {
                this.show_popularity(&album_id, &paths, &ranks, cx)
            })
            .ok();
            let Some((sources, album_artist, lookups)) = refresh else {
                return;
            };
            let asked = cx
                .background_executor()
                .spawn(async move { sources.refresh(&album_artist, &lookups, generation) });
            // Offline, or no key: the saved flames stay.
            if let Ok(ranks) = asked.await {
                this.update(cx, |this, cx| {
                    this.show_popularity(&album_id, &paths, &ranks, cx)
                })
                .ok();
            }
        }));
    }

    /// Sets the flames on the album's tracks, in the list and in the queue.
    fn show_popularity(
        &mut self,
        album_id: &str,
        paths: &[PathBuf],
        ranks: &[Option<u8>],
        cx: &mut Context<Self>,
    ) {
        for track in self
            .tracks
            .iter_mut()
            .chain(self.queue.iter_mut())
            .filter(|track| track.album_id == album_id)
        {
            if let Some(ix) = paths.iter().position(|path| *path == track.path) {
                track.popular = ranks.get(ix).copied().flatten();
            }
        }
        cx.notify();
    }

    fn selected_album_title(&self) -> SharedString {
        match (self.selected_artist, self.selected_album) {
            (Some(artist), Some(album)) => self.artists[artist].albums[album].title.clone().into(),
            _ => SharedString::default(),
        }
    }

    /// Jumps to the first artist whose name starts with what was typed,
    /// ignoring accents: `gu` reaches Günther.
    fn jump_to_artist(&mut self, cx: &mut Context<Self>) {
        let prefix = crate::search::fold(&self.type_ahead);
        let exact = self
            .artists
            .partition_point(|artist| artist.sort_key.as_str() < self.type_ahead.as_str());
        let found = if self
            .artists
            .get(exact)
            .is_some_and(|artist| artist.sort_key.starts_with(self.type_ahead.as_str()))
        {
            Some(exact)
        } else {
            self.artists
                .iter()
                .position(|artist| crate::search::fold(&artist.sort_key).starts_with(&prefix))
        };
        if let Some(ix) = found {
            self.select_artist(ix, cx);
            self.artist_scroll.scroll_to_item(ix, ScrollStrategy::Top);
            if self.cover_wall {
                self.scroll_wall_to_album(self.wall_index(ix, 0));
            }
        }
    }

    // ── Cover wall ──────────────────────────────────────────────────────

    fn toggle_cover_wall(&mut self, cx: &mut Context<Self>) {
        self.cover_wall = !self.cover_wall;
        // Keep the selected album in view when switching.
        if let (Some(artist), Some(album)) = (self.selected_artist, self.selected_album) {
            if self.cover_wall {
                self.scroll_wall_to_album(self.wall_index(artist, album));
            } else {
                self.artist_scroll
                    .scroll_to_item(artist, ScrollStrategy::Center);
                self.album_scroll
                    .scroll_to_item(album, ScrollStrategy::Center);
            }
        }
        cx.notify();
    }

    /// The artist and album at position `ix` on the wall.
    fn wall_album(&self, ix: usize) -> (usize, usize) {
        let album = self.wall_order.get(ix).copied().unwrap_or(ix);
        let artist = self.album_offsets.partition_point(|&start| start <= album) - 1;
        (artist, album - self.album_offsets[artist])
    }

    /// Where an artist's album is on the wall.
    fn wall_index(&self, artist: usize, album: usize) -> usize {
        let album = self.album_offsets[artist] + album;
        self.wall_position.get(album).copied().unwrap_or(album)
    }

    /// Lays the wall out in rows of covers for the current columns. With a
    /// group, each group starts on a new row under its header.
    fn build_wall_rows(&mut self) {
        let columns = self.wall_columns.max(1);
        let covers = |rows: &mut Vec<WallRow>, start: usize, end: usize| {
            rows.extend(
                (start..end)
                    .step_by(columns)
                    .map(|row_start| WallRow::Covers {
                        start: row_start,
                        end: (row_start + columns).min(end),
                    }),
            );
        };
        let mut rows = Vec::new();
        if self.wall_groups.is_empty() {
            covers(&mut rows, 0, self.album_count);
        } else {
            for (ix, group) in self.wall_groups.iter().enumerate() {
                rows.push(WallRow::Header { group: ix });
                covers(&mut rows, group.start, group.start + group.len);
            }
        }
        self.wall_rows = rows;
    }

    /// The row of covers wall position `ix` is in.
    fn row_of(&self, ix: usize) -> usize {
        // A header starts where its first row of covers does, so this finds
        // the covers.
        self.wall_rows
            .partition_point(|row| row.start(&self.wall_groups) <= ix)
            .saturating_sub(1)
    }

    /// The row the open album's details follow.
    fn details_row(&self) -> Option<usize> {
        self.open_album.map(|ix| self.row_of(ix))
    }

    fn wall_item_count(&self) -> usize {
        self.wall_rows.len() + usize::from(self.open_album.is_some())
    }

    fn wall_item(&self, item: usize) -> WallItem {
        match self.details_row() {
            Some(row) if item == row + 1 => WallItem::Details,
            Some(row) if item > row + 1 => WallItem::Row(item - 1),
            _ => WallItem::Row(item),
        }
    }

    /// The list item that shows row `row`.
    fn row_item(&self, row: usize) -> usize {
        match self.details_row() {
            Some(details) if row > details => row + 1,
            _ => row,
        }
    }

    /// The first album at the top of the wall's view.
    fn top_wall_album(&self) -> usize {
        let top = self.wall_list.logical_scroll_top();
        if top.item_ix >= self.wall_list.item_count() {
            return 0;
        }
        match self.wall_item(top.item_ix) {
            WallItem::Row(row) => self
                .wall_rows
                .get(row)
                .map_or(0, |row| row.start(&self.wall_groups)),
            WallItem::Details => self.open_album.unwrap_or(0),
        }
    }

    /// Makes the list match the rows, forgetting every measured height.
    fn reset_wall_items(&mut self) {
        self.build_wall_rows();
        let old = self.wall_list.item_count();
        self.wall_list.splice(0..old, self.wall_item_count());
    }

    /// Scrolls so the row with wall position `ix` is at the top.
    fn scroll_wall_to_album(&mut self, ix: usize) {
        let ix = ix.min(self.album_count.saturating_sub(1));
        let mut row = self.row_of(ix);
        // The first row of a group shows with its header.
        if row > 0 && matches!(self.wall_rows[row - 1], WallRow::Header { .. }) {
            row -= 1;
        }
        let item = self.row_item(row);
        self.wall_list.scroll_to(ListOffset {
            item_ix: item,
            offset_in_item: px(0.),
        });
    }

    /// Scrolls the cover wall just enough to keep `ix` visible when it is
    /// already near the viewport, or jumps to it when offscreen.
    fn ensure_wall_album_visible(&mut self, ix: usize) {
        let ix = ix.min(self.album_count.saturating_sub(1));
        let row = self.row_of(ix);
        let item = self.row_item(row);
        if let Some(bounds) = self.wall_list.bounds_for_item(item) {
            let view = self.wall_list.viewport_bounds();
            if bounds.top() < view.top() {
                self.wall_list.scroll_by(bounds.top() - view.top());
            } else if bounds.bottom() > view.bottom() {
                self.wall_list.scroll_by(bounds.bottom() - view.bottom());
            }
        } else {
            self.scroll_wall_to_album(ix);
        }
    }

    /// Jumps to the currently playing album (opening its details on the cover
    /// wall, or selecting it in the columns), clearing an active search filter
    /// if the playing album is hidden by it.
    fn jump_to_playing_album(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.load_state, LoadState::Ready) {
            return;
        }
        let Some((album_id, track_id)) = self
            .current_track()
            .map(|track| (track.album_id.clone(), track.id))
        else {
            return;
        };
        let mut location = self.find_album(&album_id);
        if location.is_none() && self.filtered {
            self.search_history_index = None;
            self.search_draft.clear();
            self.search_input
                .update(cx, |input, cx| input.set_text("", cx));
            self.search_task = None;
            if let Some(interrupt) = self.search_interrupt.take() {
                interrupt.interrupt();
            }
            self.search_state = SearchState::Idle;
            self.search = None;
            self.sort = None;
            self.group = None;
            self.show_matches(None, cx);
            location = self.find_album(&album_id);
        }
        let Some((artist, album)) = location else {
            return;
        };
        if self.selected_artist != Some(artist) || self.selected_album != Some(album) {
            self.selected_artist = Some(artist);
            self.select_album(album, cx);
        }
        self.selected_track = self.tracks.iter().position(|track| track.id == track_id);
        if let Some(track_ix) = self.selected_track {
            self.track_scroll
                .scroll_to_item(track_ix, ScrollStrategy::Center);
        }
        if self.cover_wall {
            let ix = self.wall_index(artist, album);
            if self.open_album != Some(ix) {
                self.open_details(ix);
            }
            self.scroll_wall_to_album(ix);
        } else {
            self.artist_scroll
                .scroll_to_item(artist, ScrollStrategy::Center);
            self.album_scroll
                .scroll_to_item(album, ScrollStrategy::Center);
        }
        cx.notify();
    }

    /// Whether the wall has been scrolled down from its very top.
    fn wall_scrolled(&self) -> bool {
        let top = self.wall_list.logical_scroll_top();
        top.item_ix > 0 || top.offset_in_item > px(0.)
    }

    /// Back to the first row of the wall, keeping any open details open.
    fn scroll_wall_to_top(&mut self, cx: &mut Context<Self>) {
        self.wall_list.scroll_to(ListOffset {
            item_ix: 0,
            offset_in_item: px(0.),
        });
        cx.notify();
    }

    /// Opens the details for wall position `ix` under its row, pushing the
    /// rows below down.
    fn open_details(&mut self, ix: usize) {
        self.close_details();
        self.open_album = Some(ix);
        let item = self.row_of(ix) + 1;
        self.wall_list.splice(item..item, 1);
        self.reveal_details = 4;
    }

    fn close_details(&mut self) {
        if let Some(row) = self.details_row() {
            self.wall_list.splice(row + 1..row + 2, 0);
            self.open_album = None;
            self.reveal_details = 0;
        }
    }

    /// Once the new details have been measured, scrolls just enough to show
    /// them, without pushing their row of covers off the top.
    fn reveal_open_details(&mut self, window: &mut Window) {
        if self.reveal_details == 0 {
            return;
        }
        let Some(row) = self.details_row() else {
            self.reveal_details = 0;
            return;
        };
        let row_bounds = self.wall_list.bounds_for_item(row);
        let details_bounds = self.wall_list.bounds_for_item(row + 1);
        match (row_bounds, details_bounds) {
            (Some(row_bounds), Some(details_bounds)) => {
                let view = self.wall_list.viewport_bounds();
                let hidden = details_bounds.bottom() - view.bottom();
                let room = row_bounds.top() - view.top();
                if hidden > px(0.) && room > px(0.) {
                    self.wall_list.scroll_by(hidden.min(room));
                }
                self.reveal_details = 0;
            }
            // The row is above the view, so there is nothing to keep in sight.
            (None, _) if self.wall_list.logical_scroll_top().item_ix > row => {
                self.reveal_details = 0;
            }
            _ => {
                self.reveal_details -= 1;
                window.request_animation_frame();
            }
        }
    }

    fn select_wall_album(&mut self, ix: usize, cx: &mut Context<Self>) {
        let (artist, album) = self.wall_album(ix);
        if self.selected_artist != Some(artist) || self.selected_album != Some(album) {
            self.selected_artist = Some(artist);
            self.select_album(album, cx);
        }
    }

    /// The thumbnail for wall position `ix`: `None` while it loads,
    /// `Some(None)` when the album has no cover. Starts a job if needed.
    fn cover(&mut self, ix: usize, cx: &mut Context<Self>) -> Option<Option<Arc<RenderImage>>> {
        let frame = self.wall_frame;
        let size = self.thumbnail_size;
        let previous = match self.covers.get_mut(&ix) {
            Some(Cover::Ready {
                image,
                size: ready_size,
                used,
            }) => {
                *used = frame;
                if *ready_size >= size {
                    return Some(Some(image.clone()));
                }
                // Too small for the tile now: load a bigger one, showing this meanwhile.
                Some(image.clone())
            }
            Some(Cover::Loading {
                wanted, previous, ..
            }) => {
                *wanted = frame;
                return previous.clone().map(Some);
            }
            Some(Cover::Missing) => return Some(None),
            None => None,
        };
        let (artist, album) = self.wall_album(ix);
        let Some(path) = self.artists[artist].albums[album].cover.clone() else {
            self.covers.insert(ix, Cover::Missing);
            return Some(None);
        };
        let cache = self.thumbnail_dir.clone();
        let job = cx
            .background_executor()
            .spawn(async move { covers::thumbnail(&path, size, cache.as_deref()) });
        let task = cx.spawn(async move |this, cx| {
            let result = job.await;
            this.update(cx, |this, cx| this.finish_cover(ix, size, result, cx))
                .ok();
        });
        let shown = previous.clone().map(Some);
        self.covers.insert(
            ix,
            Cover::Loading {
                _task: task,
                wanted: frame,
                previous,
            },
        );
        shown
    }

    fn finish_cover(
        &mut self,
        ix: usize,
        size: u32,
        result: Result<Arc<RenderImage>, String>,
        cx: &mut Context<Self>,
    ) {
        let cover = match result {
            Ok(image) => Cover::Ready {
                image,
                size,
                used: self.wall_frame,
            },
            Err(_) => Cover::Missing,
        };
        if let Some(Cover::Loading {
            previous: Some(image),
            ..
        }) = self.covers.insert(ix, cover)
        {
            self.stale_images.push(image);
        }

        // Over budget: drop the covers that have been off screen longest, down
        // to three quarters of the budget so this does not run for every cover.
        // Covers on screen are always kept.
        let bytes = |size: u32| size as usize * size as usize * 4;
        let mut ready: Vec<(u64, usize, usize)> = self
            .covers
            .iter()
            .filter_map(|(&ix, cover)| match cover {
                Cover::Ready { used, size, .. } => Some((*used, ix, bytes(*size))),
                _ => None,
            })
            .collect();
        let mut total: usize = ready.iter().map(|(_, _, bytes)| bytes).sum();
        if total > COVER_MEMORY_BYTES {
            ready.sort_unstable();
            for (used, ix, bytes) in ready {
                if total <= COVER_MEMORY_BYTES / 4 * 3 || used >= self.wall_frame {
                    break;
                }
                if let Some(Cover::Ready { image, .. }) = self.covers.remove(&ix) {
                    self.stale_images.push(image);
                    total -= bytes;
                }
            }
        }
        cx.notify();
    }

    /// Cancels jobs for covers that were not on screen in the last frame, and
    /// frees the GPU copies of dropped thumbnails.
    fn tidy_covers(&mut self, window: &mut Window) {
        let frame = self.wall_frame;
        let stale = &mut self.stale_images;
        self.covers.retain(|_, cover| match cover {
            Cover::Loading {
                wanted, previous, ..
            } if *wanted < frame => {
                stale.extend(previous.take());
                false
            }
            _ => true,
        });
        for image in self.stale_images.drain(..) {
            window.drop_image(image).ok();
        }
        self.wall_frame += 1;
    }

    /// Sets the cover size from a point on the size slider.
    fn drag_size_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let bounds = self.size_slider_bounds.get();
        if bounds.size.width <= px(0.) {
            return;
        }
        let fraction = ((x - bounds.origin.x) / bounds.size.width).clamp(0., 1.);
        let size = (TILE_MIN + fraction * (TILE_MAX - TILE_MIN)).round();
        if size != self.tile_size {
            self.tile_size = size;
            cx.notify();
        }
    }

    // ── Updates ─────────────────────────────────────────────────────────

    fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.update,
            UpdateState::Checking | UpdateState::Installing(_)
        ) {
            return;
        }
        self.update = UpdateState::Checking;
        cx.notify();
        let checking = cx.background_executor().spawn(async { update::check() });
        cx.spawn(async move |this, cx| {
            let result = checking.await;
            this.update(cx, |this, cx| {
                // An install may have started while the check was running.
                if matches!(this.update, UpdateState::Checking) {
                    this.update = match result {
                        Ok(Some(release)) => UpdateState::Available(release),
                        Ok(None) => UpdateState::UpToDate,
                        Err(error) => UpdateState::Failed(error),
                    };
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn install_update(&mut self, cx: &mut Context<Self>) {
        let UpdateState::Available(release) = &self.update else {
            return;
        };
        let release = release.clone();
        // The new version starts before this one quits, so save now.
        self.current_settings().save();
        self.update = UpdateState::Installing(release.clone());
        cx.notify();
        let installing = cx
            .background_executor()
            .spawn(async move { update::install(&release).and_then(|()| update::relaunch()) });
        cx.spawn(async move |this, cx| {
            let result = installing.await;
            this.update(cx, |this, cx| match result {
                Ok(()) => cx.quit(),
                Err(error) => {
                    this.update = UpdateState::Failed(error);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    // ── Playback ────────────────────────────────────────────────────────

    /// Plays the selected album, starting at track `ix`.
    fn play_from(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.queue = self.tracks.clone();
        self.queue_album = self.selected_album_title();
        self.queue_genre = match (self.selected_artist, self.selected_album) {
            (Some(artist), Some(album)) => self.artists[artist].albums[album].genre.clone(),
            _ => None,
        };
        self.start(ix, cx);
    }

    /// Starts queue entry `ix`, skipping forward past files that cannot be played.
    fn start(&mut self, ix: usize, cx: &mut Context<Self>) {
        cx.notify();
        self.end_session(Outcome::Skipped);
        let audio = match &self.audio {
            Ok(audio) => audio,
            Err(error) => {
                self.playback_error = Some(error.clone());
                return;
            }
        };
        for (offset, track) in self.queue.iter().enumerate().skip(ix) {
            match audio.play_file(&track.path) {
                Ok(()) => {
                    self.current = Some(offset);
                    self.playback_error = None;
                    self.begin_session(cx);
                    self.load_waveform(cx);
                    return;
                }
                Err(error) => self.playback_error = Some(error),
            }
        }
        audio.stop();
        self.current = None;
    }

    fn toggle_play(&mut self, cx: &mut Context<Self>) {
        match (&self.audio, self.current) {
            (Ok(audio), Some(_)) if audio.is_paused() => audio.resume(),
            (Ok(audio), Some(_)) => audio.pause(),
            _ if !self.tracks.is_empty() => self.play_from(self.selected_track.unwrap_or(0), cx),
            _ => {}
        }
        cx.notify();
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        if let Some(ix) = self.current
            && ix + 1 < self.queue.len()
        {
            self.start(ix + 1, cx);
        }
    }

    /// Restarts the track, or goes to the previous one in its first 3 seconds.
    fn previous(&mut self, cx: &mut Context<Self>) {
        let (Ok(audio), Some(ix)) = (&self.audio, self.current) else {
            return;
        };
        if ix == 0 || audio.position() > Duration::from_secs(3) {
            let position = audio.position();
            audio.seek(Duration::ZERO);
            self.after_seek(position, Duration::ZERO);
            cx.notify();
        } else {
            self.start(ix - 1, cx);
        }
    }

    fn seek_to(&mut self, x: Pixels, drag: bool, cx: &mut Context<Self>) {
        let bounds = self.seek_bar_bounds.get();
        let (Ok(audio), Some(track)) = (&self.audio, self.current_track()) else {
            return;
        };
        let Some(seconds) = track.duration_seconds else {
            return;
        };
        if bounds.size.width <= px(0.) {
            return;
        }
        let fraction = ((x - bounds.origin.x) / bounds.size.width).clamp(0., 1.);
        let position = audio.position();
        let target = Duration::from_secs_f32(fraction * seconds as f32);
        if drag && target.as_millis().abs_diff(position.as_millis()) < 150 {
            return;
        }
        audio.seek(target);
        self.after_seek(position, target);
        cx.notify();
    }

    /// Jumps to `seconds` into the playing track.
    fn seek_seconds(&mut self, seconds: usize, cx: &mut Context<Self>) {
        let Ok(audio) = &self.audio else {
            return;
        };
        let position = audio.position();
        let target = Duration::from_secs(seconds as u64);
        audio.seek(target);
        self.after_seek(position, target);
        cx.notify();
    }

    /// Reads the playing track's sound map in the background, unless it is
    /// already there.
    fn load_sound_map(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.current_track().map(|track| track.path.clone()) else {
            return;
        };
        if self
            .sound_map
            .as_ref()
            .is_some_and(|(shown, _)| *shown == path)
        {
            return;
        }
        self.sound_map = None;
        let Ok(catalog) = crate::library::catalog_path() else {
            return;
        };
        let job = cx.background_executor().spawn({
            let path = path.clone();
            async move { SoundMap::for_track(&catalog, &path) }
        });
        self._sound_map_task = Some(cx.spawn(async move |this, cx| {
            // A track without a timeline keeps the plain waveform.
            if let Some(map) = job.await {
                this.update(cx, |this, cx| {
                    if this.current_track().is_some_and(|track| track.path == path) {
                        this.sound_map = Some((path, Arc::new(map)));
                        cx.notify();
                    }
                })
                .ok();
            }
        }));
    }

    /// Reads the playing track's waveform in the background, unless it is
    /// already there (the same track again).
    fn load_waveform(&mut self, cx: &mut Context<Self>) {
        self.load_sound_map(cx);
        let Some(path) = self.current_track().map(|track| track.path.clone()) else {
            return;
        };
        if self
            .waveform
            .as_ref()
            .is_some_and(|(shown, _)| *shown == path)
        {
            return;
        }
        self.waveform = None;
        let job = cx.background_executor().spawn({
            let path = path.clone();
            async move { Waveform::analyze(&path) }
        });
        self._waveform_task = Some(cx.spawn(async move |this, cx| {
            // A file that cannot be read keeps the plain seek bar.
            if let Ok(waveform) = job.await {
                this.update(cx, |this, cx| {
                    if this.current_track().is_some_and(|track| track.path == path) {
                        this.waveform = Some((path, Arc::new(waveform)));
                        cx.notify();
                    }
                })
                .ok();
            }
        }));
    }

    fn current_track(&self) -> Option<&Track> {
        self.current.and_then(|ix| self.queue.get(ix))
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.tick_ratings(cx);
        self.tick_catalog(cx);
        let (Ok(audio), Some(ix)) = (&self.audio, self.current) else {
            return;
        };
        if audio.is_paused() {
            return;
        }
        if audio.is_finished() {
            if let Some(mut session) = self.session.take()
                && let Some(history) = &self.history
            {
                history.save(session.complete());
            }
            if ix + 1 < self.queue.len() {
                self.start(ix + 1, cx);
            } else {
                self.current = None;
            }
        } else {
            let position = audio.position().as_secs_f64();
            if let (Some(session), Some(history)) = (&mut self.session, &self.history)
                && let Some(checkpoint) = session.observe(position)
            {
                history.save(checkpoint);
            }
        }
        cx.notify();
    }

    // ── Listening history ───────────────────────────────────────────────

    /// Starts counting a listen to the track that just started, and looks up
    /// its plays so far.
    fn begin_session(&mut self, cx: &mut Context<Self>) {
        let (Some(history), Some(track)) = (&self.history, self.current_track()) else {
            return;
        };
        let session = history.start_session(TrackInfo::new(
            track,
            &self.queue_album,
            self.queue_genre.as_deref(),
        ));
        let key = session.track_key().to_owned();
        let answer = history.track_stats(key.clone(), Some(session.id().to_owned()));
        self.session = Some(session);
        self._stats_task = Some(cx.spawn(async move |this, cx| {
            if let Ok(stats) = answer.recv().await {
                this.update(cx, |this, cx| {
                    this.track_stats = Some((key, stats));
                    cx.notify();
                })
                .ok();
            }
        }));
    }

    /// Saves the listen to the track that is stopping.
    fn end_session(&mut self, outcome: Outcome) {
        if let (Some(session), Some(history)) = (self.session.take(), &self.history) {
            history.save(session.finish(outcome));
        }
    }

    /// Counts playback up to the seek, but not the distance jumped.
    fn after_seek(&mut self, from: Duration, to: Duration) {
        if let (Some(session), Some(history)) = (&mut self.session, &self.history) {
            if let Some(checkpoint) = session.observe(from.as_secs_f64()) {
                history.save(checkpoint);
            }
            session.reset_position(to.as_secs_f64());
        }
    }

    /// When the app closes: the listen so far is saved, and OneDrive gets
    /// the latest history.
    fn close_history(&mut self) {
        if let (Ok(audio), Some(session), Some(history)) =
            (&self.audio, &mut self.session, &self.history)
            && !audio.is_paused()
            && let Some(checkpoint) = session.observe(audio.position().as_secs_f64())
        {
            history.save(checkpoint);
        }
        self.end_session(Outcome::Interrupted);
        if let Some(history) = &mut self.history {
            history.shutdown(Duration::from_secs(5));
        }
    }

    /// The playing track's registered plays and listening time, this listen
    /// included; `None` while they are being looked up.
    fn listening_stats(&self) -> Option<Stats> {
        let session = self.session.as_ref()?;
        let (key, before) = self.track_stats.as_ref()?;
        if key != session.track_key() {
            return None;
        }
        Some(Stats {
            plays: before.plays + i64::from(session.registered()),
            listened_seconds: before.listened_seconds + session.listened_seconds(),
        })
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Keys typed in the search box are for the search.
        if self.search_input.focus_handle(cx).is_focused(window) {
            return;
        }
        let keystroke = &event.keystroke;
        let modifiers = &keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform || modifiers.function {
            return;
        }
        let typing =
            !self.type_ahead.is_empty() && self.type_ahead_at.elapsed() < TYPE_AHEAD_WINDOW;
        if keystroke.key == "escape" && self.open_album.is_some() {
            self.close_details();
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if keystroke.key == "home" && self.cover_wall {
            self.scroll_wall_to_top(cx);
            cx.stop_propagation();
            return;
        }
        if matches!(
            keystroke.key.as_str(),
            "left" | "right" | "up" | "down" | "enter"
        ) && self.handle_navigation_key(keystroke.key.as_str(), modifiers.shift, cx)
        {
            cx.stop_propagation();
            return;
        }
        let text = match (keystroke.key.as_str(), keystroke.key_char.as_deref()) {
            // Space plays or pauses, unless it is part of a name like "pink floyd".
            ("space", _) if !typing => {
                self.toggle_play(cx);
                cx.stop_propagation();
                return;
            }
            // Windows reports Space without a typed character.
            ("space", _) => " ",
            (_, Some(text)) => text,
            (_, None) => return,
        };
        if text.is_empty() || text.chars().any(char::is_control) {
            return;
        }
        if !typing {
            self.type_ahead.clear();
        }
        self.type_ahead.push_str(&text.to_lowercase());
        self.type_ahead_at = Instant::now();
        self.jump_to_artist(cx);
        cx.stop_propagation();
    }

    /// Arrow-key and Enter navigation for the cover wall and columns.
    fn handle_navigation_key(&mut self, key: &str, shift: bool, cx: &mut Context<Self>) -> bool {
        if !matches!(self.load_state, LoadState::Ready) || self.album_count == 0 {
            return false;
        }
        if self.cover_wall {
            let current = self
                .selected_artist
                .zip(self.selected_album)
                .map(|(artist, album)| self.wall_index(artist, album))
                .unwrap_or(0);
            if self.open_album.is_some() {
                match key {
                    "up" => {
                        self.step_selected_track(-1, cx);
                        return true;
                    }
                    "down" => {
                        self.step_selected_track(1, cx);
                        return true;
                    }
                    "enter" => {
                        if !self.tracks.is_empty() {
                            self.play_from(self.selected_track.unwrap_or(0), cx);
                        }
                        return true;
                    }
                    "left" => {
                        if current > 0 {
                            self.select_wall_album(current - 1, cx);
                            self.ensure_wall_album_visible(current - 1);
                            cx.notify();
                        }
                        return true;
                    }
                    "right" => {
                        if current + 1 < self.album_count {
                            self.select_wall_album(current + 1, cx);
                            self.ensure_wall_album_visible(current + 1);
                            cx.notify();
                        }
                        return true;
                    }
                    _ => return false,
                }
            }
            match key {
                "left" => {
                    if current > 0 {
                        self.select_wall_album(current - 1, cx);
                        self.ensure_wall_album_visible(current - 1);
                        cx.notify();
                    }
                    true
                }
                "right" => {
                    if current + 1 < self.album_count {
                        self.select_wall_album(current + 1, cx);
                        self.ensure_wall_album_visible(current + 1);
                        cx.notify();
                    }
                    true
                }
                "up" | "down" => {
                    if let Some(next) = step_wall_vertical(&self.wall_rows, current, key == "down")
                    {
                        self.select_wall_album(next, cx);
                        self.ensure_wall_album_visible(next);
                        cx.notify();
                    }
                    true
                }
                "enter" => {
                    self.select_wall_album(current, cx);
                    if shift {
                        if !self.tracks.is_empty() {
                            self.play_from(0, cx);
                        }
                    } else {
                        self.open_details(current);
                        if !self.tracks.is_empty() && self.selected_track.is_none() {
                            self.selected_track = Some(0);
                        }
                    }
                    cx.notify();
                    true
                }
                _ => false,
            }
        } else {
            match key {
                "up" => {
                    self.step_selected_track(-1, cx);
                    true
                }
                "down" => {
                    self.step_selected_track(1, cx);
                    true
                }
                "left" => {
                    self.step_column_album(-1, cx);
                    true
                }
                "right" => {
                    self.step_column_album(1, cx);
                    true
                }
                "enter" => {
                    if !self.tracks.is_empty() {
                        self.play_from(self.selected_track.unwrap_or(0), cx);
                    }
                    true
                }
                _ => false,
            }
        }
    }

    fn step_selected_track(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.tracks.is_empty() {
            return;
        }
        let next = match self.selected_track {
            None => 0,
            Some(ix) => ix
                .saturating_add_signed(delta)
                .min(self.tracks.len().saturating_sub(1)),
        };
        self.selected_track = Some(next);
        self.track_scroll
            .scroll_to_item(next, ScrollStrategy::Center);
        cx.notify();
    }

    fn step_column_album(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.artists.is_empty() {
            return;
        }
        let (artist, album) = self
            .selected_artist
            .zip(self.selected_album)
            .unwrap_or((0, 0));
        let (next_artist, next_album) = if delta > 0 {
            if album + 1 < self.artists[artist].albums.len() {
                (artist, album + 1)
            } else if artist + 1 < self.artists.len() {
                (artist + 1, 0)
            } else {
                return;
            }
        } else if album > 0 {
            (artist, album - 1)
        } else if artist > 0 {
            let prev_artist = artist - 1;
            let last_album = self.artists[prev_artist].albums.len().saturating_sub(1);
            (prev_artist, last_album)
        } else {
            return;
        };
        self.selected_artist = Some(next_artist);
        self.select_album(next_album, cx);
        self.artist_scroll
            .scroll_to_item(next_artist, ScrollStrategy::Center);
        self.album_scroll
            .scroll_to_item(next_album, ScrollStrategy::Center);
    }

    // ── Ratings ─────────────────────────────────────────────────────────
    //
    // As in Aurora: the rating goes into the MP3 first, then Music Library
    // is asked to read the file again, which updates its catalog. The new
    // rating shows at once and stays shown until the catalog has it.

    /// Rates a track with whole stars, or clears its rating with `None`.
    fn rate(&mut self, track: &Track, stars: Option<Stars>, cx: &mut Context<Self>) {
        for shown in self.tracks.iter_mut().chain(self.queue.iter_mut()) {
            if shown.path == track.path {
                shown.rating = stars.map(Stars::points);
            }
        }
        self.project_album_from_loaded_tracks(&track.album_id);
        let job = RatingJob::Save {
            path: track.path.clone(),
            album_id: track.album_id.clone(),
            title: track.title.clone(),
            change: Change::Rating(stars),
            names: self.track_names(track),
        };
        // A newer rating replaces one for the same track still waiting.
        let waiting = self.rating_jobs.iter_mut().find(|waiting| {
            matches!(waiting, RatingJob::Save { path, change: Change::Rating(_), .. } if *path == track.path)
        });
        match waiting {
            Some(waiting) => *waiting = job,
            None => self.rating_jobs.push_back(job),
        }
        self.rating_status = None;
        self.run_rating_job(cx);
        cx.notify();
    }

    /// The track's album and album artist for the rating log: from the
    /// shown albums, or the album playing when the track is in the queue.
    fn track_names(&self, track: &Track) -> TrackNames {
        let (album, album_artist) = match self.find_album(&track.album_id) {
            Some((artist, album)) => (
                Some(self.artists[artist].albums[album].title.clone()),
                Some(self.artists[artist].name.clone()),
            ),
            None if self.queue.iter().any(|queued| queued.path == track.path)
                && !self.queue_album.is_empty() =>
            {
                (Some(self.queue_album.to_string()), None)
            }
            None => (None, None),
        };
        TrackNames {
            path: track.path.clone(),
            album_id: track.album_id.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            album,
            album_artist,
        }
    }

    /// Loves a track, or takes Love away. The heart changes once the MP3 is
    /// saved: each toggle starts from what the file has, so two quick presses
    /// toggle twice.
    fn toggle_love(&mut self, track: &Track, cx: &mut Context<Self>) {
        self.rating_jobs.push_back(RatingJob::Save {
            path: track.path.clone(),
            album_id: track.album_id.clone(),
            title: track.title.clone(),
            change: Change::ToggleLove,
            names: self.track_names(track),
        });
        self.rating_status = None;
        self.run_rating_job(cx);
        cx.notify();
    }

    /// The Windows-wide shortcuts. Rating and Love go to the track that is
    /// playing, never to the one selected in the window.
    fn on_shortcut(&mut self, event: shortcuts::Event, cx: &mut Context<Self>) {
        let action = match event {
            shortcuts::Event::Pressed(action) => action,
            shortcuts::Event::Unavailable(keys) => {
                let verb = if keys.len() == 1 { "is" } else { "are" };
                self.set_rating_status(
                    format!(
                        "{} {verb} in use by another program, most likely Aurora. Close it and restart Aurora NG to use them.",
                        keys.join(", ")
                    ),
                    true,
                );
                cx.notify();
                return;
            }
        };
        match action {
            shortcuts::Action::PlayPause => self.toggle_play(cx),
            shortcuts::Action::Next => self.next(cx),
            shortcuts::Action::Rate(_) | shortcuts::Action::ToggleLove => {
                let Some(track) = self.current_track().cloned() else {
                    self.set_rating_status("Nothing is playing.".to_owned(), false);
                    cx.notify();
                    return;
                };
                match action {
                    shortcuts::Action::Rate(stars) => self.rate(&track, Stars::new(stars), cx),
                    _ => self.toggle_love(&track, cx),
                }
            }
        }
    }

    /// The rating and Love a track has that the catalog may not show yet:
    /// a rating being saved, or values saved and waiting for Music Library.
    fn known_values(&self, path: &Path) -> (Option<Option<i64>>, Option<bool>) {
        let pending = self
            .pending_ratings
            .iter()
            .find(|pending| pending.path == path);
        let rating = self
            .rating_jobs
            .iter()
            .rev()
            .chain(self.rating_running.as_ref().map(|(job, _)| job))
            .find_map(|job| job.saving_rating(path))
            .or_else(|| pending.map(|pending| pending.rating));
        (rating, pending.and_then(|pending| pending.loved))
    }

    fn apply_known_values(&self, tracks: &mut [Track]) {
        for track in tracks {
            let (rating, loved) = self.known_values(&track.path);
            if let Some(rating) = rating {
                track.rating = rating;
            }
            if let Some(loved) = loved {
                track.loved = loved;
            }
        }
    }

    /// Shows the known values on the album's tracks and on the queue.
    fn show_known_values(&mut self) {
        let mut tracks = std::mem::take(&mut self.tracks);
        let mut queue = std::mem::take(&mut self.queue);
        self.apply_known_values(&mut tracks);
        self.apply_known_values(&mut queue);
        self.tracks = tracks;
        self.queue = queue;
    }

    /// Starts the next rating job, unless one is running.
    fn run_rating_job(&mut self, cx: &mut Context<Self>) {
        if self.rating_running.is_some() {
            return;
        }
        let Some(job) = self.rating_jobs.pop_front() else {
            return;
        };
        let work = {
            let job = job.clone();
            cx.background_executor().spawn(async move {
                match job {
                    RatingJob::Save {
                        path,
                        change,
                        names,
                        ..
                    } => rating::save(&path, change).map(|saved| {
                        // The MP3 has the change either way; a log that can't be
                        // written only means this change is missing from it.
                        if let Some(log) = rating_log::default_path() {
                            let _ = rating_log::append(&log, &names, saved, rating_log::now_ms());
                        }
                        Some(saved.after)
                    }),
                    RatingJob::Sync { path, .. } => music_library::sync_file(&path).map(|()| None),
                }
            })
        };
        let task = cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| this.finish_rating_job(result, cx))
                .ok();
        });
        self.rating_running = Some((job, task));
    }

    /// `saved` is what a save left in the MP3; syncs have nothing.
    fn finish_rating_job(
        &mut self,
        result: Result<Option<Values>, String>,
        cx: &mut Context<Self>,
    ) {
        let Some((job, _)) = self.rating_running.take() else {
            return;
        };
        match (job, result) {
            (RatingJob::Save { path, album_id, .. }, Ok(saved)) => {
                if let Some(saved) = saved {
                    self.pending_ratings.retain(|pending| pending.path != path);
                    self.pending_ratings.push(PendingRating {
                        path: path.clone(),
                        album_id: album_id.clone(),
                        rating: saved.rating,
                        loved: Some(saved.love == Love::Loved),
                    });
                    rating::save_pending(&self.pending_ratings);
                    self.show_known_values();
                    self.project_album_from_loaded_tracks(&album_id);
                }
                // Music Library reads it next, before anything else.
                self.rating_jobs
                    .push_front(RatingJob::Sync { path, album_id });
            }
            (
                RatingJob::Save {
                    album_id,
                    title,
                    change,
                    ..
                },
                Err(error),
            ) => {
                let what = match change {
                    Change::Rating(_) => "rate",
                    Change::ToggleLove => "change Love for",
                };
                self.set_rating_status(format!("Could not {what} “{title}”: {error}"), true);
                // Back to what the MP3 has.
                self.refresh_album(&album_id);
            }
            (RatingJob::Sync { path, album_id }, Ok(_)) => {
                self.pending_ratings.retain(|pending| pending.path != path);
                rating::save_pending(&self.pending_ratings);
                self.refresh_album(&album_id);
                if self.rating_jobs.is_empty() {
                    self.set_rating_status("Saved".to_owned(), false);
                }
            }
            (RatingJob::Sync { path, .. }, Err(error)) => {
                // The others would most likely fail the same way; they stay
                // pending and are tried again later.
                self.rating_jobs
                    .retain(|job| !matches!(job, RatingJob::Sync { .. }));
                let temporary = music_library::is_temporary(&error);
                if let Some(log) = sync_errors::default_path() {
                    // The change stays pending either way; only the log misses it.
                    let _ =
                        sync_errors::append(&log, &path, &error, temporary, rating_log::now_ms());
                }
                self.next_rating_sync = Instant::now()
                    + if temporary {
                        RATING_SYNC_RETRY
                    } else {
                        RATING_SYNC_RETRY_AFTER_ERROR
                    };
                self.set_rating_status(
                    format!(
                        "The change is saved in the MP3; Music Library will be given it again soon. {error}"
                    ),
                    !temporary,
                );
            }
        }
        self.run_rating_job(cx);
        cx.notify();
    }

    fn set_rating_status(&mut self, text: String, error: bool) {
        self.rating_status = Some(RatingStatus {
            text,
            error,
            at: Instant::now(),
        });
    }

    /// Hands pending ratings to Music Library again when it is time, and
    /// clears a status message that has been shown long enough.
    fn tick_ratings(&mut self, cx: &mut Context<Self>) {
        if self
            .rating_status
            .as_ref()
            .is_some_and(|status| !status.error && status.at.elapsed() > RATING_STATUS_TIME)
        {
            self.rating_status = None;
            cx.notify();
        }
        let idle = self.rating_running.is_none() && self.rating_jobs.is_empty();
        if !idle || self.pending_ratings.is_empty() || Instant::now() < self.next_rating_sync {
            return;
        }
        self.next_rating_sync = Instant::now() + RATING_SYNC_RETRY;
        self.rating_jobs
            .extend(self.pending_ratings.iter().map(|pending| RatingJob::Sync {
                path: pending.path.clone(),
                album_id: pending.album_id.clone(),
            }));
        self.run_rating_job(cx);
        cx.notify();
    }

    /// Reads an album's track ratings, its rating and its Album Score from the
    /// catalog again, where they are shown.
    fn refresh_album(&mut self, album_id: &str) {
        let Some(catalog) = &self.catalog else {
            return;
        };
        let Ok(mut fresh) = catalog.tracks(album_id) else {
            return;
        };
        let album_rating = catalog.album_rating(album_id);
        self.apply_known_values(&mut fresh);
        for track in self.tracks.iter_mut().chain(self.queue.iter_mut()) {
            if let Some(fresh) = fresh.iter().find(|fresh| fresh.path == track.path) {
                track.rating = fresh.rating;
                track.loved = fresh.loved;
            }
        }
        if let Ok(fresh) = album_rating {
            for album in self
                .library
                .iter_mut()
                .chain(self.artists.iter_mut())
                .flat_map(|artist| artist.albums.iter_mut())
                .filter(|album| album.id == album_id)
            {
                album.rating = fresh.rating;
                album.score = fresh.score;
                album.total_tracks = fresh.total_tracks;
                album.rated_tracks = fresh.rated_tracks;
            }
            // A new score can move every album of the year or artist up or down.
            self.recompute_ranks();
        }
    }

    /// Recomputes year and artist ranks across the full library and copies them
    /// into the currently shown albums.
    fn recompute_ranks(&mut self) {
        crate::library::assign_ranks(&mut self.library);
        let ranks: HashMap<&str, (Option<u32>, Option<u32>)> = self
            .library
            .iter()
            .flat_map(|artist| &artist.albums)
            .map(|album| (album.id.as_str(), (album.rank, album.artist_rank)))
            .collect();
        for album in self
            .artists
            .iter_mut()
            .flat_map(|artist| &mut artist.albums)
        {
            if let Some(&(rank, artist_rank)) = ranks.get(album.id.as_str()) {
                album.rank = rank;
                album.artist_rank = artist_rank;
            }
        }
    }

    /// Updates an album's score, completeness, and ranks immediately from the
    /// loaded tracks before Music Library finishes syncing in the background.
    fn project_album_from_loaded_tracks(&mut self, album_id: &str) {
        let tracks: Vec<Track> = if !self.tracks.is_empty()
            && self.tracks.iter().all(|track| track.album_id == album_id)
        {
            self.tracks.clone()
        } else {
            self.queue
                .iter()
                .filter(|track| track.album_id == album_id)
                .cloned()
                .collect()
        };
        if tracks.is_empty() {
            return;
        }
        let mut updated = false;
        for album in self
            .library
            .iter_mut()
            .chain(self.artists.iter_mut())
            .flat_map(|artist| artist.albums.iter_mut())
            .filter(|album| album.id == album_id)
        {
            if crate::library::project_album_metrics(album, &tracks) {
                updated = true;
            }
        }
        if updated {
            self.recompute_ranks();
        }
    }

    /// Five stars to click. A star gives the track that many stars; clicking
    /// the stars it already has clears its rating. Never half stars.
    fn rating_control(
        &self,
        place: &'static str,
        track: &Track,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let size = px(13.);
        let id = track.id;
        let hovered = self
            .star_hover
            .filter(|(hover_place, track, _)| *hover_place == place && *track == id)
            .map(|(_, _, star)| star);
        let halves = match hovered {
            Some(star) => i64::from(star) * 2,
            None => star_halves(track.rating),
        };
        div()
            .id(place)
            .flex()
            .items_center()
            .children((1..=5u8).map(|star| {
                let filled = (halves - i64::from(star - 1) * 2).clamp(0, 2);
                let target = track.clone();
                div()
                    .id(star as usize)
                    .px(px(1.))
                    .py_1()
                    .cursor_pointer()
                    .child(star_slot(filled, size, color::STAR))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.star_hover = Some((place, id, star));
                        } else if this.star_hover == Some((place, id, star)) {
                            this.star_hover = None;
                        } else {
                            return;
                        }
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        // The click is for the stars, not for the row under them.
                        cx.stop_propagation();
                        let stars = if target.rating == Some(i64::from(star) * 20) {
                            None
                        } else {
                            Stars::new(star)
                        };
                        this.rate(&target, stars, cx);
                    }))
            }))
    }

    /// The heart, which loves the track or takes Love away when clicked.
    fn love_control(
        &self,
        place: &'static str,
        track: &Track,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let target = track.clone();
        div()
            .id(place)
            .p_1()
            .cursor_pointer()
            .child(heart(track.loved, px(14.)))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                // The click is for the heart, not for the row under it.
                cx.stop_propagation();
                this.toggle_love(&target, cx);
            }))
    }

    /// What ratings are doing, for the now-playing bar.
    fn rating_status_line(&self) -> Option<(String, u32)> {
        if self.rating_running.is_some() || !self.rating_jobs.is_empty() {
            let saving = self
                .rating_jobs
                .iter()
                .chain(self.rating_running.as_ref().map(|(job, _)| job))
                .any(|job| matches!(job, RatingJob::Save { .. }));
            return Some((
                if saving {
                    "Saving to the MP3…"
                } else {
                    "Updating Music Library…"
                }
                .to_owned(),
                color::MUTED,
            ));
        }
        if let Some(status) = &self.rating_status {
            let color = if status.error {
                color::ERROR
            } else {
                color::MUTED
            };
            return Some((status.text.clone(), color));
        }
        match self.pending_ratings.len() {
            0 => None,
            1 => Some((
                "1 change waiting for Music Library".to_owned(),
                color::MUTED,
            )),
            count => Some((
                format!("{count} changes waiting for Music Library"),
                color::MUTED,
            )),
        }
    }

    // ── Rendering ───────────────────────────────────────────────────────

    fn render_update(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let check_button = || {
            text_button("check-updates", "Check for updates", false)
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.check_for_updates(cx)))
        };
        let row = div().flex_none().flex().items_center().gap_2().text_xs();
        match &self.update {
            UpdateState::Idle => row.child(check_button()),
            UpdateState::Checking => row.child(muted("Checking for updates…")),
            UpdateState::UpToDate => row.child(muted("Up to date")).child(check_button()),
            UpdateState::Available(release) => row.child(
                text_button(
                    "install-update",
                    format!("Update to v{}", release.version),
                    true,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.install_update(cx))),
            ),
            UpdateState::Installing(release) => {
                row.child(muted(format!("Installing v{}…", release.version)))
            }
            UpdateState::Failed(error) => row
                .child(
                    div()
                        .max_w(px(360.))
                        .truncate()
                        .text_color(rgb(color::ERROR))
                        .child(error.clone()),
                )
                .child(check_button()),
        }
    }

    fn render_search_help(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search_input.read(cx).text();
        let completions = search_help::suggestions(query, &self.search_values);
        let recent: Vec<String> = self.search_history.iter().take(8).cloned().collect();
        div()
            .id("search-help")
            .max_h(px(260.))
            .overflow_y_scroll()
            .px_4()
            .py_2()
            .flex()
            .flex_col()
            .gap_2()
            .bg(rgb(color::PANEL))
            .border_b_1()
            .border_color(rgb(color::BORDER))
            .child("Use AND or a comma to combine, OR for alternatives, and NOT to exclude. Quotes match a full value. Enter searches now.")
            .child(muted("Use : or = after a field. Ranges use .. and include both ends. Tab completes; Up/Down recalls recent searches."))
            .when_some(match &self.search_state {
                SearchState::Failed(error) => Some(error),
                _ => None,
            }, |panel, error| panel.child(div().text_color(rgb(color::ERROR)).child(error.clone())))
            .when(!completions.is_empty(), |panel| {
                panel.child(div().flex().flex_wrap().gap_2().children(
                    completions.into_iter().enumerate().map(|(index, (label, query))| {
                        text_button(("search-completion", index), label, false)
                            .when(index == 0, |button| {
                                button.border_color(rgb(color::ACCENT))
                            })
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.search_history_index = None;
                                this.search_draft.clear();
                                this.search_input
                                    .update(cx, |input, cx| input.set_text(query.clone(), cx));
                                window.focus(&this.search_input.focus_handle(cx));
                                this.schedule_search(cx);
                            }))
                    }),
                ))
            })
            .when(!recent.is_empty(), |panel| {
                panel.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap_2()
                        .child(muted("Recent:"))
                        .children(recent.into_iter().enumerate().map(|(index, query)| {
                            let label = query.clone();
                            text_button(("search-recent", index), label, false)
                                .max_w(px(320.))
                                .truncate()
                                .on_click(cx.listener(
                                    move |this, _: &ClickEvent, window, cx| {
                                        this.search_help_open = false;
                                        this.search_history_index = None;
                                        this.search_draft.clear();
                                        this.search_input.update(cx, |input, cx| {
                                            input.set_text(query.clone(), cx)
                                        });
                                        window.focus(&this.search_input.focus_handle(cx));
                                        this.run_search(cx);
                                    },
                                ))
                        })),
                )
            })
            .child(div().flex().flex_wrap().gap_x_4().gap_y_1().children(
                search_help::fields().map(|(name, label, example)| {
                    div().w(px(310.)).text_xs().child(format!("{name}: {label}")).child(
                        div().text_color(rgb(color::MUTED)).child(example),
                    )
                }),
            ))
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let status: SharedString = match &self.load_state {
            LoadState::Loading => "Loading library…".into(),
            LoadState::Ready if self.filtered => format!(
                "{} of {} albums · {} artists",
                thousands(self.album_count),
                thousands(self.library_album_count),
                thousands(self.artists.len())
            )
            .into(),
            LoadState::Ready => match &self.covers_found {
                Ok(covers) => format!(
                    "{} artists · {} albums · {} covers",
                    thousands(self.artists.len()),
                    thousands(self.album_count),
                    thousands(*covers)
                ),
                Err(_) => format!(
                    "{} artists · {} albums",
                    thousands(self.artists.len()),
                    thousands(self.album_count)
                ),
            }
            .into(),
            LoadState::Failed(_) => "Library unavailable".into(),
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(44.))
            .px_4()
            .border_b_1()
            .border_color(rgb(color::BORDER))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child(
                        div()
                            .text_color(rgb(color::ACCENT))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Aurora NG"),
                    )
                    .child(muted(concat!("v", env!("CARGO_PKG_VERSION")))),
            )
            .child(self.render_search(cx))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .text_color(rgb(color::MUTED))
                            .child(status),
                    )
                    .when(self.cover_wall, |row| {
                        row.child(self.render_size_slider(cx))
                    })
                    .when(matches!(self.load_state, LoadState::Ready), |row| {
                        row.child(
                            text_button("cover-wall", "Cover wall", self.cover_wall)
                                .flex_none()
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.toggle_cover_wall(cx)
                                })),
                        )
                    })
                    .child(self.render_update(cx)),
            )
    }

    /// The search box, a button to clear it, and what the search is doing.
    fn render_search(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let has_text = !self.search_input.read(cx).text().is_empty();
        let state = match &self.search_state {
            SearchState::Idle if self.filtered && self.album_count == 0 => {
                Some(("No albums match".to_owned(), color::MUTED))
            }
            SearchState::Idle => None,
            SearchState::Searching(_) => Some(("Searching…".to_owned(), color::MUTED)),
            SearchState::Failed(error) => Some((error.clone(), color::ERROR)),
        };
        div()
            .flex_1()
            .mx_4()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w(px(100.))
                    .max_w(px(560.))
                    .child(self.search_input.clone()),
            )
            .child(
                text_button("search-syntax", "Syntax", self.search_help_open)
                    .flex_none()
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.search_help_open = !this.search_help_open;
                        if this.search_help_open {
                            window.focus(&this.search_input.focus_handle(cx));
                        }
                        cx.notify();
                    })),
            )
            .when(
                self.sort == Some(search::Sort::Random)
                    && matches!(self.search_state, SearchState::Idle),
                |row| {
                    row.child(
                        text_button("shuffle", "Shuffle", false)
                            .flex_none()
                            .on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| this.reshuffle(cx)),
                            ),
                    )
                },
            )
            .when(has_text, |row| {
                row.child(
                    text_button("clear-search", "Clear", false)
                        .flex_none()
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.clear_search(window, cx)
                        })),
                )
            })
            .when_some(state, |row, (text, text_color)| {
                row.child(
                    div()
                        .flex_shrink()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(rgb(text_color))
                        .child(text),
                )
            })
    }

    fn render_artists(&self, cx: &mut Context<Self>) -> impl IntoElement {
        panel("Artists", self.artists.len()).child(
            uniform_list(
                "artists",
                self.artists.len(),
                cx.processor(|this, range: Range<usize>, _, cx| {
                    range
                        .map(|ix| {
                            let artist = &this.artists[ix];
                            row(ix, this.selected_artist == Some(ix))
                                .child(truncated(artist.name.clone()))
                                .child(muted(artist.albums.len().to_string()))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.select_artist(ix, cx);
                                }))
                        })
                        .collect()
                }),
            )
            .track_scroll(self.artist_scroll.clone())
            .flex_1(),
        )
    }

    fn render_albums(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self
            .selected_artist
            .map_or(0, |ix| self.artists[ix].albums.len());
        panel("Albums", count).child(
            uniform_list(
                "albums",
                count,
                cx.processor(|this, range: Range<usize>, _, cx| {
                    let Some(artist) = this.selected_artist else {
                        return Vec::new();
                    };
                    range
                        .map(|ix| {
                            let album = &this.artists[artist].albums[ix];
                            row(ix, this.selected_album == Some(ix))
                                .child(truncated(album.title.clone()))
                                .child(muted(
                                    album.year.map(|year| year.to_string()).unwrap_or_default(),
                                ))
                                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                                    if this.selected_album != Some(ix) {
                                        this.select_album(ix, cx);
                                    }
                                    if event.click_count() >= 2 {
                                        this.play_from(0, cx);
                                    }
                                }))
                        })
                        .collect()
                }),
            )
            .track_scroll(self.album_scroll.clone())
            .flex_1(),
        )
    }

    fn render_tracks(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let list = uniform_list(
            "tracks",
            self.tracks.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let multi_disc = this.tracks.iter().any(|track| track.disc.unwrap_or(1) > 1);
                let playing_id = this.current_track().map(|track| track.id);
                let album_artist = this
                    .selected_artist
                    .map(|ix| this.artists[ix].name.as_str());
                range
                    .map(|ix| {
                        let track = &this.tracks[ix];
                        let playing = playing_id == Some(track.id);
                        let number = div().w(px(36.)).flex().justify_end().flex_none();
                        let number = if playing {
                            number.child(
                                svg()
                                    .path("icons/play.svg")
                                    .size_3()
                                    .text_color(rgb(color::ACCENT)),
                            )
                        } else {
                            number.child(muted(track.position_label(multi_disc)))
                        };
                        row(ix, this.selected_track == Some(ix))
                            .when(playing, |row| row.text_color(rgb(color::ACCENT)))
                            .child(number)
                            .child(track_title(track).flex_1().min_w_0())
                            .when(album_artist != Some(track.artist.as_str()), |row| {
                                row.child(
                                    div()
                                        .max_w(px(220.))
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(color::MUTED))
                                        .child(track.artist.clone()),
                                )
                            })
                            .child(muted(track.duration_seconds.map(clock).unwrap_or_default()))
                            .child(this.rating_control("list", track, cx))
                            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                                this.selected_track = Some(ix);
                                if event.click_count() >= 2 {
                                    this.play_from(ix, cx);
                                }
                                cx.notify();
                            }))
                    })
                    .collect()
            }),
        )
        .track_scroll(self.track_scroll.clone())
        .flex_1();

        let panel = panel("Tracks", self.tracks.len());
        match &self.tracks_error {
            Some(error) => panel.child(message(error.clone(), color::ERROR)),
            None => panel.child(list),
        }
    }

    fn render_wall(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tile = px(self.tile_size);
        let gap = px((self.tile_size * 0.1).clamp(6., 18.));
        let show_text = self.tile_size >= TILE_MIN_FOR_TEXT;
        let text_height = match (show_text, self.info_under_cover()) {
            (false, _) => px(0.),
            (true, false) => TILE_TEXT_HEIGHT,
            (true, true) => TILE_TEXT_HEIGHT + TILE_INFO_HEIGHT,
        };
        let row_height = gap + tile + text_height;
        self.thumbnail_size = covers::thumbnail_size(self.tile_size * window.scale_factor());

        let width = window.viewport_size().width;
        let columns = (((width - gap) / (tile + gap)).floor() as usize).max(1);
        let changed = columns != self.wall_columns || row_height != self.wall_row_height;
        if changed || self.wall_list.item_count() != self.wall_item_count() {
            // Rows change height or contents: keep the album at the top left
            // in view.
            let top = self.top_wall_album();
            self.wall_columns = columns;
            self.wall_row_height = row_height;
            self.reset_wall_items();
            self.scroll_wall_to_album(top);
        }
        self.reveal_open_details(window);
        // Centre the grid; the last row stays left-aligned.
        let used = tile * columns as f32 + gap * (columns as f32 - 1.);
        let inset = ((width - used) / 2.).max(gap / 2.);

        let wall = list(
            self.wall_list.clone(),
            cx.processor(move |this, item: usize, _, cx| match this.wall_item(item) {
                WallItem::Row(row) => match this.wall_rows.get(row).copied() {
                    Some(WallRow::Header { group }) => this
                        .render_group_header(group, inset, gap)
                        .into_any_element(),
                    Some(WallRow::Covers { start, end }) => {
                        let tiles: Vec<_> = (start..end)
                            .map(|ix| this.render_tile(ix, tile, show_text, cx))
                            .collect();
                        div()
                            .h(row_height)
                            .pt(gap)
                            .pl(inset)
                            .flex()
                            .gap(gap)
                            .children(tiles)
                            .into_any_element()
                    }
                    None => div().into_any_element(),
                },
                WallItem::Details => div()
                    .pt(gap)
                    .pl(inset)
                    .child(this.render_details(used, cx))
                    .into_any_element(),
            }),
        )
        .size_full();

        div()
            .size_full()
            .flex()
            .flex_col()
            .when_some(self.covers_found.as_ref().err(), |wall, error| {
                wall.child(
                    div()
                        .px_4()
                        .py_2()
                        .text_xs()
                        .text_color(rgb(color::ERROR))
                        .border_b_1()
                        .border_color(rgb(color::BORDER))
                        .child(format!(
                            "{error} Update Music Library and import your album covers."
                        )),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(wall)
                    .when(self.wall_scrolled(), |area| {
                        area.child(self.render_to_top(cx))
                    }),
            )
    }

    /// A round button in the wall's bottom right corner, shown once it has
    /// been scrolled, that goes back to the first row. Home does the same.
    fn render_to_top(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let size = px(40.);
        div()
            .id("to-top")
            .absolute()
            .right(px(20.))
            .bottom(px(20.))
            .size(size)
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .bg(rgb(color::PANEL))
            .border_1()
            .border_color(rgb(color::BORDER))
            .shadow_md()
            .group("to-top")
            .hover(|button| button.bg(rgb(color::HOVER)))
            // Clicks must not reach the cover underneath.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.scroll_wall_to_top(cx);
                cx.stop_propagation();
            }))
            .child(
                svg()
                    .path("icons/to-top.svg")
                    .size(px(18.))
                    .text_color(rgb(color::ACCENT))
                    .group_hover("to-top", |icon| icon.text_color(rgb(color::ACCENT_HOVER))),
            )
    }

    /// The name of a `group:` over its covers, with how many albums it has.
    fn render_group_header(&self, group: usize, inset: Pixels, gap: Pixels) -> Div {
        let group = &self.wall_groups[group];
        let count = match group.len {
            1 => "1 album".to_owned(),
            n => format!("{} albums", thousands(n)),
        };
        div()
            .pt(gap * 2.)
            .pl(inset)
            .pr(inset)
            .flex()
            .items_baseline()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_lg()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(group.label.clone()),
            )
            .child(muted(count))
    }

    fn render_tile(
        &mut self,
        ix: usize,
        tile: Pixels,
        show_text: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let cover = self.cover(ix, cx);
        let (artist_ix, album_ix) = self.wall_album(ix);
        let selected =
            self.selected_artist == Some(artist_ix) && self.selected_album == Some(album_ix);
        let artist = &self.artists[artist_ix];
        let album = &artist.albums[album_ix];
        let subtitle = artist_line(artist, album);
        let show_info = show_text && self.info_under_cover();

        let artwork = div()
            .relative()
            .size(tile)
            .flex_none()
            .rounded_md()
            .overflow_hidden()
            .bg(rgb(color::PANEL))
            .border_2()
            .border_color(rgb(if selected {
                color::ACCENT
            } else {
                color::BACKGROUND
            }))
            .when(!selected, |artwork| {
                artwork.group_hover("tile", |style| style.border_color(rgb(color::MUTED)))
            });
        let artwork = match cover {
            Some(Some(image)) => artwork.child(
                img(ImageSource::Render(image))
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            ),
            // No cover: show the title instead, when it fits.
            Some(None) if show_text => artwork.child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_4()
                    .text_center()
                    .text_color(rgb(color::MUTED))
                    .child(album.title.clone()),
            ),
            Some(None) | None => artwork,
        }
        .when_some(
            artist_rank_badge(album, tile < px(TILE_MIN_FOR_TEXT)),
            |artwork, badge| artwork.child(badge),
        );

        div()
            .id(("cover", ix))
            .group("tile")
            .w(tile)
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .cursor_pointer()
            .child(artwork)
            .when(show_text, |tile| {
                tile.child(
                    div()
                        .flex_none()
                        .mt_1()
                        .truncate()
                        .when(selected, |title| title.text_color(rgb(color::ACCENT)))
                        .child(album.title.clone()),
                )
                .child(subtitle.flex_none().text_xs())
                .when(show_info, |tile| {
                    tile.child(
                        div()
                            .flex_none()
                            .truncate()
                            .text_xs()
                            .text_color(rgb(color::MUTED))
                            .child(self.album_info(album)),
                    )
                    // Kept when empty, so the ratings in a row line up.
                    .child(album_charts(album).flex_none().h(px(18.)).text_xs())
                    .child(self.album_rating(album).text_xs())
                })
            })
            // A click opens or closes the album's details; a double-click plays it.
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                let double = event.click_count() >= 2;
                if this.open_album == Some(ix) && !double {
                    this.close_details();
                } else {
                    this.select_wall_album(ix, cx);
                    if this.open_album != Some(ix) {
                        this.open_details(ix);
                    }
                    if double {
                        this.play_from(0, cx);
                    }
                }
                cx.notify();
            }))
    }

    /// Big covers leave room for the open album's info under the cover.
    fn info_under_cover(&self) -> bool {
        self.tile_size >= TILE_MIN_FOR_INFO
    }

    /// "Action · Varese Sarabande · 15 tracks · 40:09", leaving out what is unknown.
    fn album_info(&self, album: &Album) -> String {
        // From the catalog's album totals: covers show this before their
        // tracks are loaded.
        let seconds = album.total_seconds.filter(|&total| total > 0);
        [
            album.genre.clone(),
            album.publisher.clone(),
            album
                .total_tracks
                .map(|tracks| format!("{tracks} {}", if tracks == 1 { "track" } else { "tracks" })),
            seconds.map(clock),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    }

    /// "★★★½ 3.60 · Album Score: 3.60 · Rank: 4".
    fn album_rating(&self, album: &Album) -> Div {
        div()
            .flex()
            .items_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .gap_2()
            .text_color(rgb(color::MUTED))
            .child(stars(album.rating, px(13.)))
            .child(match album.rating {
                Some(rating) => format!("{:.2}", rating as f32 / 20.),
                None => "Not rated".to_owned(),
            })
            .child("·")
            .child(format!(
                "Album Score: {}",
                album
                    .score
                    .map_or_else(|| "—".to_owned(), |score| format!("{score:.2}"))
            ))
            .child("·")
            .child(
                // Green once every track is rated: the Rank is final.
                div()
                    .when(album.rank.is_some() && album.is_fully_rated(), |rank| {
                        rank.text_color(rgb(color::COMPLETE))
                    })
                    .child(format!(
                        "Rank: {}",
                        album
                            .rank
                            .map_or_else(|| "—".to_owned(), |rank| rank.to_string())
                    )),
            )
    }

    /// The open album's details: what it is, then its tracks.
    fn render_details(&self, width: Pixels, cx: &mut Context<Self>) -> Div {
        let panel = div()
            .w(width)
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .rounded_md()
            .bg(rgb(color::PANEL))
            .border_1()
            .border_color(rgb(color::BORDER));
        let Some(ix) = self.open_album else {
            return panel;
        };
        let (artist_ix, album_ix) = self.wall_album(ix);
        let artist = &self.artists[artist_ix];
        let album = &artist.albums[album_ix];

        let subtitle = artist_line(artist, album);
        let thumbnail = match self.covers.get(&ix) {
            Some(Cover::Ready { image, .. }) => Some(image.clone()),
            Some(Cover::Loading { previous, .. }) => previous.clone(),
            _ => None,
        };
        let artwork = div()
            .relative()
            .size(px(112.))
            .flex_none()
            .rounded_md()
            .overflow_hidden()
            .bg(rgb(color::BACKGROUND))
            .when_some(thumbnail, |artwork, image| {
                artwork.child(
                    img(ImageSource::Render(image))
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
            })
            .when_some(artist_rank_badge(album, false), |artwork, badge| {
                artwork.child(badge)
            });
        let header = div().flex().items_center().gap_5().child(artwork).child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xl()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .truncate()
                        .child(album.title.clone()),
                )
                .child(subtitle)
                .child(
                    div()
                        .truncate()
                        .text_color(rgb(color::MUTED))
                        .child(self.album_info(album)),
                )
                .when(!album.charts.is_empty(), |header| {
                    header.child(album_charts(album))
                })
                .child(self.album_rating(album)),
        );

        // Big covers already show this under the cover.
        let panel = panel.when(!self.info_under_cover(), |panel| panel.child(header));
        if let Some(error) = &self.tracks_error {
            return panel.child(div().text_color(rgb(color::ERROR)).child(error.clone()));
        }

        // Show the artist column only when some track is by someone else.
        let other_artists = self.tracks.iter().any(|track| track.artist != artist.name);
        let multi_disc = self.tracks.iter().any(|track| track.disc.unwrap_or(1) > 1);
        let playing_id = self.current_track().map(|track| track.id);
        let columns = |row: Stateful<Div>, cells: [Div; 6]| {
            let [number, title, track_artist, time, rating, love] = cells;
            row.child(number.w(px(36.)).flex().justify_end().flex_none())
                .child(title.flex_1().min_w_0().truncate())
                .when(other_artists, |row| {
                    row.child(track_artist.w(relative(0.25)).flex_none().truncate())
                })
                .child(time.w(px(52.)).flex().justify_end().flex_none())
                .child(rating.w(px(96.)).flex().justify_center().flex_none())
                .child(love.w(px(28.)).flex().justify_center().flex_none())
        };
        let heading = |text: &'static str| div().child(text);
        let table_header = columns(
            div()
                .id("details-header")
                .h(px(26.))
                .px_3()
                .flex()
                .items_center()
                .gap_3()
                .text_xs()
                .text_color(rgb(color::MUTED))
                .border_b_1()
                .border_color(rgb(color::BORDER)),
            [
                heading("#"),
                heading("TITLE"),
                heading("ARTIST"),
                heading("TIME"),
                heading("RATING"),
                heading(""),
            ],
        );
        let rows: Vec<_> = self
            .tracks
            .iter()
            .enumerate()
            .map(|(track_ix, track)| {
                let playing = playing_id == Some(track.id);
                let number = if playing {
                    div().child(
                        svg()
                            .path("icons/play.svg")
                            .size_3()
                            .text_color(rgb(color::ACCENT)),
                    )
                } else {
                    div()
                        .text_xs()
                        .text_color(rgb(color::MUTED))
                        .child(track.position_label(multi_disc))
                };
                let track_artist = div().text_xs().text_color(rgb(color::MUTED));
                let track_artist = if track.artist != artist.name {
                    track_artist.child(track.artist.clone())
                } else {
                    track_artist
                };
                columns(
                    row(track_ix, self.selected_track == Some(track_ix))
                        .rounded_sm()
                        .when(playing, |row| row.text_color(rgb(color::ACCENT)))
                        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                            this.selected_track = Some(track_ix);
                            if event.click_count() >= 2 {
                                this.play_from(track_ix, cx);
                            }
                            cx.notify();
                        })),
                    [
                        number,
                        track_title(track),
                        track_artist,
                        div()
                            .text_xs()
                            .text_color(rgb(color::MUTED))
                            .child(track.duration_seconds.map(clock).unwrap_or_default()),
                        div().child(self.rating_control("details", track, cx)),
                        div().child(self.love_control("details-love", track, cx)),
                    ],
                )
            })
            .collect();
        panel.child(div().flex().flex_col().child(table_header).children(rows))
    }

    fn render_size_slider(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let fraction = (self.tile_size - TILE_MIN) / (TILE_MAX - TILE_MIN);
        let bounds_cell = self.size_slider_bounds.clone();
        let knob = px(12.);
        let slider = div()
            .id("cover-size")
            .w(px(90.))
            .h(px(20.))
            .flex()
            .items_center()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.dragging_size = true;
                    this.drag_size_to(event.position.x, cx);
                }),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(4.))
                    .rounded_full()
                    .bg(rgb(color::BAR))
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .h_full()
                            .w(relative(fraction))
                            .rounded_full()
                            .bg(rgb(color::ACCENT)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(-4.))
                            .left(relative(fraction))
                            .ml(-knob / 2.)
                            .size(knob)
                            .rounded_full()
                            .bg(rgb(if self.dragging_size {
                                color::ACCENT_HOVER
                            } else {
                                color::ACCENT
                            })),
                    )
                    // Remembers where the slider is on screen, to turn a mouse
                    // position into a size.
                    .child(
                        canvas(move |bounds, _, _| bounds_cell.set(bounds), |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    ),
            );
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .text_xs()
            .text_color(rgb(color::MUTED))
            .child("Size")
            .child(slider)
            .child(div().w(px(28.)).child(format!("{}", self.tile_size as u32)))
    }

    fn render_now_playing(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let track = self.current_track();
        let paused = self.audio.as_ref().map_or(true, Audio::is_paused);
        let playing = track.is_some() && !paused;
        let elapsed = match (&self.audio, track) {
            (Ok(audio), Some(_)) => audio.position().as_secs() as i64,
            _ => 0,
        };
        let total = track.and_then(|track| track.duration_seconds).unwrap_or(0);
        let fraction = match (&self.audio, track) {
            (Ok(audio), Some(_)) if total > 0 => {
                (audio.position().as_secs_f32() / total as f32).clamp(0., 1.)
            }
            _ => 0.,
        };

        let title = match (track, &self.playback_error, &self.audio) {
            (_, _, Err(error)) | (None, Some(error), _) => div()
                .text_color(rgb(color::ERROR))
                .truncate()
                .child(error.clone()),
            (Some(track), _, _) => div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(self.rating_control("playing", track, cx))
                .child(self.love_control("playing-love", track, cx))
                .child(
                    div()
                        .id("jump-to-playing")
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .group("playing-link")
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.jump_to_playing_album(cx);
                        }))
                        .child(
                            div()
                                .flex_none()
                                .max_w(relative(0.6))
                                .truncate()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .group_hover("playing-link", |style| {
                                    style.text_color(rgb(color::ACCENT))
                                })
                                .child(track.title.clone()),
                        )
                        .child(
                            truncated(format!("{} · {}", track.artist, self.queue_album))
                                .text_color(rgb(color::MUTED))
                                .group_hover("playing-link", |style| {
                                    style.text_color(rgb(color::TEXT))
                                }),
                        ),
                ),
            (None, None, _) => div()
                .text_color(rgb(color::MUTED))
                .child("Nothing playing. Double-click an album or track."),
        };

        let bounds_cell = self.seek_bar_bounds.clone();
        let waveform = self
            .waveform
            .as_ref()
            .filter(|(path, _)| track.is_some_and(|track| track.path == *path))
            .map(|(_, waveform)| waveform.clone());
        let sound_map = self
            .sound_map
            .as_ref()
            .filter(|(path, _)| track.is_some_and(|track| track.path == *path))
            .map(|(_, map)| map.clone());
        let colour = self.seek_bar_colour;
        let skip_intro = sound_map
            .as_ref()
            .and_then(|map| map.main_start)
            .filter(|start| elapsed + 2 < *start as i64);
        let seek_bar = div()
            .id("seek-bar")
            .flex_1()
            .h(px(WAVEFORM_HEIGHT))
            .when(track.is_some(), |bar| bar.cursor_pointer())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    if this.current_track().is_some() {
                        this.dragging_seek = true;
                        this.seek_to(event.position.x, false, cx);
                    }
                }),
            )
            // Remembers where the bar is on screen, so a click can be turned
            // into a position in the track, and paints the waveform there.
            .child(
                canvas(
                    move |bounds, _, _| bounds_cell.set(bounds),
                    move |bounds, _, window, _| {
                        paint_seek_bar(
                            bounds,
                            fraction,
                            waveform.as_deref(),
                            sound_map.as_deref().map(|map| (map, colour, total)),
                            window,
                        )
                    },
                )
                .size_full(),
            );

        div()
            .flex()
            .items_center()
            .gap_5()
            .h(px(80.))
            .px_4()
            .bg(rgb(color::PANEL))
            .border_t_1()
            .border_color(rgb(color::BORDER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        icon_button("previous", "icons/previous.svg", false)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.previous(cx))),
                    )
                    .child(
                        icon_button(
                            "play-pause",
                            if playing {
                                "icons/pause.svg"
                            } else {
                                "icons/play.svg"
                            },
                            true,
                        )
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_play(cx))),
                    )
                    .child(
                        icon_button("next", "icons/next.svg", false)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.next(cx))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(title)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .text_xs()
                            .text_color(rgb(color::MUTED))
                            .child(div().w(px(44.)).flex().justify_end().child(clock(elapsed)))
                            .child(seek_bar)
                            .child(div().w(px(44.)).child(clock(total)))
                            .when_some(skip_intro, |row, start| {
                                row.child(
                                    text_button(
                                        "skip-intro",
                                        format!("Skip intro · {}", clock(start as i64)),
                                        false,
                                    )
                                    .border_color(rgb(color::MAIN_PART))
                                    .text_color(rgb(color::MAIN_PART))
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _, cx| {
                                            this.seek_seconds(start, cx)
                                        },
                                    )),
                                )
                            })
                            .child(
                                text_button("seek-bar-colour", colour.name(), false).on_click(
                                    cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.seek_bar_colour = this.seek_bar_colour.next();
                                        cx.notify();
                                    }),
                                ),
                            ),
                    ),
            )
            .when(track.is_some() && self.history.is_some(), |bar| {
                let stats = self.listening_stats();
                bar.child(
                    div()
                        .flex_none()
                        .w(px(190.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .text_xs()
                        .child(stat_row(
                            "Your registered plays",
                            stats.map_or("—".to_owned(), |stats| {
                                thousands(stats.plays.max(0) as usize)
                            }),
                        ))
                        .child(stat_row(
                            "Your listening time",
                            stats.map_or("—".to_owned(), |stats| {
                                clock(stats.listened_seconds.round() as i64)
                            }),
                        )),
                )
            })
            .when_some(self.rating_status_line(), |bar, (text, text_color)| {
                bar.child(
                    div()
                        .flex_none()
                        .max_w(px(360.))
                        .text_xs()
                        .text_color(rgb(text_color))
                        .line_clamp(2)
                        .child(text),
                )
            })
    }
}

impl Render for AuroraApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.window_bounds = Some(window.window_bounds());
        self.tidy_covers(window);
        let body = match &self.load_state {
            LoadState::Loading => message("Loading your library…".to_owned(), color::MUTED),
            LoadState::Failed(error) => message(error.clone(), color::ERROR),
            LoadState::Ready if self.artists.is_empty() && self.search.is_some() => message(
                "No albums match this search. Press Esc in the search box to show everything."
                    .to_owned(),
                color::MUTED,
            ),
            LoadState::Ready if self.cover_wall => {
                div().size_full().child(self.render_wall(window, cx))
            }
            LoadState::Ready => div()
                .flex()
                .size_full()
                .child(self.render_artists(cx).into_any_element())
                .child(self.render_albums(cx).into_any_element())
                .child(div().flex_1().h_full().flex().child(self.render_tracks(cx))),
        };

        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_action(cx.listener(Self::focus_search))
            // The size slider and seek bar keep following the mouse while held.
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if this.dragging_size {
                    if event.pressed_button == Some(MouseButton::Left) {
                        this.drag_size_to(event.position.x, cx);
                    } else {
                        this.dragging_size = false;
                        cx.notify();
                    }
                }
                if this.dragging_seek {
                    if event.pressed_button == Some(MouseButton::Left) {
                        this.seek_to(event.position.x, true, cx);
                    } else {
                        this.dragging_seek = false;
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if this.dragging_size || this.dragging_seek {
                        this.dragging_size = false;
                        this.dragging_seek = false;
                        cx.notify();
                    }
                }),
            )
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(color::BACKGROUND))
            .text_color(rgb(color::TEXT))
            .font_family("Segoe UI")
            .text_sm()
            .child(self.render_header(cx))
            .when(self.search_help_open, |root| {
                root.child(self.render_search_help(cx))
            })
            .child(div().flex_1().min_h_0().child(body))
            .child(self.render_now_playing(cx))
    }
}

// ── Small building blocks ───────────────────────────────────────────────

/// A titled column. The track column grows; the others have a fixed width.
fn panel(title: &'static str, count: usize) -> Div {
    div()
        .flex()
        .flex_col()
        .h_full()
        .min_h_0()
        .when(title != "Tracks", |panel| {
            panel
                .w(px(300.))
                .flex_none()
                .border_r_1()
                .border_color(rgb(color::BORDER))
        })
        .when(title == "Tracks", |panel| panel.flex_1().min_w_0())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(34.))
                .px_3()
                .text_xs()
                .text_color(rgb(color::MUTED))
                .child(title.to_uppercase())
                .child(thousands(count)),
        )
}

fn row(ix: usize, selected: bool) -> Stateful<Div> {
    div()
        .id(ix)
        .w_full()
        .h(ROW_HEIGHT)
        .px_3()
        .flex()
        .items_center()
        .gap_3()
        .cursor_pointer()
        .when(selected, |row| row.bg(rgb(color::SELECTED)))
        .when(!selected, |row| {
            row.hover(|style| style.bg(rgb(color::HOVER)))
        })
}

fn truncated(text: impl Into<SharedString>) -> Div {
    div().flex_1().min_w_0().truncate().child(text.into())
}

fn muted(text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .text_xs()
        .text_color(rgb(color::MUTED))
        .child(text.into())
}

fn message(text: String, text_color: u32) -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p_8()
        .text_color(rgb(text_color))
        .child(text)
}

fn icon_button(id: &'static str, icon: &'static str, primary: bool) -> Stateful<Div> {
    let size = if primary { px(40.) } else { px(32.) };
    div()
        .id(id)
        .size(size)
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .when(primary, |button| {
            button
                .bg(rgb(color::ACCENT))
                .hover(|style| style.bg(rgb(color::ACCENT_HOVER)))
        })
        .when(!primary, |button| {
            button.hover(|style| style.bg(rgb(color::HOVER)))
        })
        .child(
            svg()
                .path(icon)
                .size(if primary { px(18.) } else { px(16.) })
                .text_color(rgb(if primary {
                    color::BACKGROUND
                } else {
                    color::TEXT
                })),
        )
}

fn text_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    primary: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .px_3()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .text_xs()
        .when(primary, |button| {
            button
                .bg(rgb(color::ACCENT))
                .text_color(rgb(color::BACKGROUND))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .hover(|style| style.bg(rgb(color::ACCENT_HOVER)))
        })
        .when(!primary, |button| {
            button
                .border_1()
                .border_color(rgb(color::BORDER))
                .text_color(rgb(color::TEXT))
                .hover(|style| style.bg(rgb(color::HOVER)))
        })
        .child(label.into())
}

/// A label and its value on one line, like Aurora's inspector.
fn stat_row(label: &'static str, value: String) -> Div {
    div()
        .flex()
        .justify_between()
        .gap_3()
        .child(div().text_color(rgb(color::MUTED)).child(label))
        .child(div().text_color(rgb(color::TEXT)).child(value))
}

/// Whole and half stars filled in for a 0–100 rating (20 per star); all
/// five are empty when there is no rating.
fn stars(rating: Option<i64>, size: Pixels) -> Div {
    let halves = star_halves(rating);
    div()
        .flex()
        .items_center()
        .gap(px(2.))
        .children((0..5).map(|star| star_slot((halves - star * 2).clamp(0, 2), size, color::STAR)))
}

/// One star with 0, 1 or 2 of its halves filled in. Ratings set in other
/// programs can have half stars, so they are shown; they are never set here.
fn star_slot(filled: i64, size: Pixels, fill: u32) -> Div {
    let icon = move |color: u32| {
        svg()
            .path("icons/star.svg")
            .size(size)
            .text_color(rgb(color))
    };
    div()
        .relative()
        .size(size)
        .flex_none()
        .child(icon(color::UNSET))
        .when(filled > 0, |slot| {
            // A half star is a full one, clipped to its left half.
            slot.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .h(size)
                    .w(if filled == 2 { size } else { size / 2. })
                    .overflow_hidden()
                    .child(icon(fill)),
            )
        })
}

/// 0–100 → half stars, 0 to 10.
fn star_halves(rating: Option<i64>) -> i64 {
    rating.map_or(0, |rating| (rating.clamp(0, 100) + 5) / 10)
}

/// A track's title, then its chart peaks ("BB #2  UK #1"), a flame when it is
/// one of the album's three most listened on Last.fm, and a disc when it was
/// released as a single. The title gives way first when space runs out.
fn track_title(track: &Track) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().min_w_0().truncate().child(track.title.clone()))
        .children(track.charts.iter().map(|peak| {
            div()
                .flex_none()
                .flex()
                .gap(px(3.))
                .text_xs()
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(color::CHART))
                        .child(peak.chart.short_label()),
                )
                .child(
                    div()
                        .text_color(rgb(color::MUTED))
                        .child(format!("#{}", peak.rank)),
                )
        }))
        .when(track.popular.is_some(), |title| {
            title.child(
                svg()
                    .path("icons/flame.svg")
                    .flex_none()
                    .size(px(13.))
                    .text_color(rgb(color::FLAME)),
            )
        })
        .when(track.single, |title| {
            title.child(
                svg()
                    .path("icons/disc.svg")
                    .flex_none()
                    .size(px(13.))
                    .text_color(rgb(color::TEXT)),
            )
        })
}

/// How tall the waveform in the seek bar is.
const WAVEFORM_HEIGHT: f32 = 30.;

/// Paints the seek bar: the track's waveform once it has been read, bright up
/// to where playback is and dim after, or a thin bar until then.
fn paint_seek_bar(
    bounds: Bounds<Pixels>,
    fraction: f32,
    waveform: Option<&Waveform>,
    // The sound map, its colour, and the track's length in seconds.
    map: Option<(&SoundMap, SeekBarColour, i64)>,
    window: &mut Window,
) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if width <= 0. {
        return;
    }
    let played_x = width * fraction;
    let Some(waveform) = waveform.filter(|waveform| !waveform.is_empty()) else {
        let bar = |w: f32, color: u32| {
            fill(
                Bounds::new(
                    point(bounds.left(), bounds.top() + px((height - 4.) / 2.)),
                    size(px(w), px(4.)),
                ),
                rgb(color),
            )
            .corner_radii(px(2.))
        };
        window.paint_quad(bar(width, color::BAR));
        if played_x > 0. {
            window.paint_quad(bar(played_x, color::ACCENT));
        }
        return;
    };

    const BAR_WIDTH: f32 = 2.;
    const STEP: f32 = 3.;
    let count = (width / STEP).floor() as usize;
    for (ix, level) in waveform.bars(count).into_iter().enumerate() {
        let x = ix as f32 * STEP;
        // Mirrored around the middle, never thinner than a hairline so
        // silence still shows where the track is.
        let bar_height = (level * height).max(1.);
        let along = x / width;
        let played = x + BAR_WIDTH / 2. <= played_x;
        let lane = map.and_then(|(map, colour, _)| match colour {
            SeekBarColour::Brightness => Some((&map.brightness, color::BRIGHTNESS)),
            SeekBarColour::Width => Some((&map.width, color::WIDTH)),
            SeekBarColour::Plain => None,
        });
        let color = match lane.filter(|(values, _)| !values.is_empty()) {
            Some((values, stops)) => {
                let bin = ((along * values.len() as f32) as usize).min(values.len() - 1);
                let full = values[bin].map_or(color::SILENT, |value| ramp(stops, value));
                // What is still to come is the same colour, dimmed.
                if played {
                    full
                } else {
                    mix(full, color::PANEL, 0.62)
                }
            }
            None if played => mix(color::WAVE_PLAYED_START, color::WAVE_PLAYED_END, along),
            None => mix(color::WAVE_START, color::WAVE_END, along),
        };
        window.paint_quad(fill(
            Bounds::new(
                point(
                    bounds.left() + px(x),
                    bounds.top() + px((height - bar_height) / 2.),
                ),
                size(px(BAR_WIDTH), px(bar_height)),
            ),
            rgb(color),
        ));
    }
    if let Some((map, _, total)) = map.filter(|(_, _, total)| *total > 0) {
        // Faint ticks where the sound changes, and a dot where the main
        // part starts.
        let at = |second: usize| (second as f32 / total as f32).min(1.) * width;
        for second in &map.sections {
            for top in [0., height - 4.] {
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.left() + px(at(*second)), bounds.top() + px(top)),
                        size(px(1.), px(4.)),
                    ),
                    rgb(color::SECTION),
                ));
            }
        }
        if let Some(start) = map.main_start {
            window.paint_quad(
                fill(
                    Bounds::new(
                        point(bounds.left() + px(at(start) - 3.), bounds.top()),
                        size(px(6.), px(6.)),
                    ),
                    rgb(color::MAIN_PART),
                )
                .corner_radii(px(3.)),
            );
        }
    }
    if fraction > 0. {
        window.paint_quad(fill(
            Bounds::new(
                point(bounds.left() + px(played_x.min(width - 1.)), bounds.top()),
                size(px(1.), px(height)),
            ),
            rgb(color::TEXT),
        ));
    }
}

/// The colour `value` (0 to 1) of the way along three colour stops.
fn ramp(stops: [u32; 3], value: f32) -> u32 {
    let value = value.clamp(0., 1.);
    if value <= 0.5 {
        mix(stops[0], stops[1], value * 2.)
    } else {
        mix(stops[1], stops[2], value * 2. - 1.)
    }
}

/// The color `amount` of the way from `from` to `to`.
fn mix(from: u32, to: u32, amount: f32) -> u32 {
    let amount = amount.clamp(0., 1.);
    [16, 8, 0].into_iter().fold(0, |color, shift| {
        let a = ((from >> shift) & 0xff) as f32;
        let b = ((to >> shift) & 0xff) as f32;
        color | (((a + (b - a) * amount).round() as u32) << shift)
    })
}

/// Circled artist rank in the top-left corner of an album cover: white while
/// the album is still being rated, green once every track is rated, hidden when
/// no track is rated yet.
fn artist_rank_badge(album: &Album, compact: bool) -> Option<Div> {
    let rank = album.artist_rank?;
    let complete = album.is_fully_rated();
    let badge_size = if compact { px(18.) } else { px(24.) };
    let inset = if compact { px(4.) } else { px(7.) };
    let text_color = if complete { color::COMPLETE } else { 0xffffff };
    let border_color = if complete { 0x78d5a1cc } else { 0xffffffaa };
    Some(
        div()
            .absolute()
            .top(inset)
            .left(inset)
            .min_w(badge_size)
            .h(badge_size)
            .px_1()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x080c14d4))
            .border_1()
            .border_color(rgba(border_color))
            .text_color(rgb(text_color))
            .font_weight(gpui::FontWeight::BOLD)
            .when(compact, |badge| badge.text_size(px(10.)))
            .when(!compact, |badge| badge.text_xs())
            .child(rank.to_string()),
    )
}

/// "🇬🇧 Chateaux · 1983": where the artist is from, their name and the year.
fn artist_line(artist: &Artist, album: &Album) -> Div {
    let text = match album.year {
        Some(year) => format!("{} · {year}", artist.name),
        None => artist.name.clone(),
    };
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .min_w_0()
        .text_color(rgb(color::MUTED))
        .when_some(artist.flag.clone(), |line, flag| {
            line.child(
                img(ImageSource::Resource(Resource::Embedded(flag.into())))
                    .w(px(16.))
                    .h(px(12.))
                    .flex_none()
                    .rounded_xs(),
            )
        })
        .child(div().min_w_0().truncate().child(text))
}

/// An album's chart peaks, each a flag and its position: "🇺🇸 #1 🇬🇧 #1 🇳🇴 #3".
fn album_charts(album: &Album) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .text_color(rgb(color::TEXT))
        .children(album.charts.iter().map(|peak| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    img(ImageSource::Resource(Resource::Embedded(
                        peak.chart.flag().into(),
                    )))
                    .w(px(16.))
                    .h(px(12.))
                    .flex_none()
                    .rounded_xs(),
                )
                .child(format!("#{}", peak.rank))
        }))
}

fn heart(loved: bool, size: Pixels) -> impl IntoElement {
    let (path, color) = if loved {
        ("icons/heart.svg", color::LOVE)
    } else {
        ("icons/heart-outline.svg", color::UNSET)
    };
    svg().path(path).size(size).text_color(rgb(color))
}

/// 245 → "4:05", 3725 → "1:02:05".
fn clock(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// 20802 → "20,802".
fn thousands(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (ix, digit) in digits.chars().enumerate() {
        if ix > 0 && (digits.len() - ix).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Steps backward (older) through `history`, saving `current` as the draft on
/// the first step. If the newest entry already matches `current`, skips to the
/// next older one so pressing Up immediately changes the box.
fn step_history_previous(
    history: &[String],
    index: &mut Option<usize>,
    draft: &mut String,
    current: &str,
) -> Option<String> {
    if history.is_empty() {
        return None;
    }
    let next = match *index {
        None => {
            *draft = current.to_owned();
            if history[0] == current.trim() && history.len() > 1 {
                1
            } else {
                0
            }
        }
        Some(ix) => {
            let next = (ix + 1).min(history.len() - 1);
            if next == ix {
                return None;
            }
            next
        }
    };
    *index = Some(next);
    Some(history[next].clone())
}

/// Steps forward (newer) through `history`, restoring `draft` past the newest
/// entry.
fn step_history_next(
    history: &[String],
    index: &mut Option<usize>,
    draft: &mut String,
) -> Option<String> {
    let ix = (*index)?;
    if ix > 0 {
        let next = ix - 1;
        *index = Some(next);
        Some(history[next].clone())
    } else {
        *index = None;
        Some(std::mem::take(draft))
    }
}

/// Moves up or down one cover row on the cover wall, skipping group headers
/// and keeping the same column (clamped to the target row's width).
fn step_wall_vertical(rows: &[WallRow], current: usize, down: bool) -> Option<usize> {
    let (row_ix, col) = rows.iter().enumerate().find_map(|(ix, row)| match *row {
        WallRow::Covers { start, end } if current >= start && current < end => {
            Some((ix, current - start))
        }
        _ => None,
    })?;
    let target = if down {
        rows.iter().skip(row_ix + 1).find_map(|row| match *row {
            WallRow::Covers { start, end } if end > start => Some((start, end)),
            _ => None,
        })
    } else {
        rows.iter().take(row_ix).rev().find_map(|row| match *row {
            WallRow::Covers { start, end } if end > start => Some((start, end)),
            _ => None,
        })
    }?;
    Some((target.0 + col).min(target.1 - 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_vertically_across_grouped_cover_rows() {
        let rows = [
            WallRow::Header { group: 0 },
            WallRow::Covers { start: 0, end: 4 },
            WallRow::Covers { start: 4, end: 6 },
            WallRow::Header { group: 1 },
            WallRow::Covers { start: 6, end: 10 },
        ];
        // Column 3 drops onto the shorter row's last cover (5).
        assert_eq!(step_wall_vertical(&rows, 3, true), Some(5));
        // Stepping down across a group header lands in the next group's covers.
        assert_eq!(step_wall_vertical(&rows, 5, true), Some(7));
        // Stepping up from the first row or down from the last does nothing.
        assert_eq!(step_wall_vertical(&rows, 1, false), None);
        assert_eq!(step_wall_vertical(&rows, 8, true), None);
        // Stepping up across a group header clamps to the shorter row above.
        assert_eq!(step_wall_vertical(&rows, 9, false), Some(5));
    }

    #[test]
    fn steps_through_search_history_and_restores_draft() {
        let history = vec![
            "genre:scores".to_owned(),
            "year:1985".to_owned(),
            "sound:synth".to_owned(),
        ];
        let mut index = None;
        let mut draft = String::new();

        // Starting from a typed draft visits index 0 first.
        assert_eq!(
            step_history_previous(&history, &mut index, &mut draft, "aartist:bo").as_deref(),
            Some("genre:scores")
        );
        assert_eq!(index, Some(0));
        assert_eq!(
            step_history_previous(&history, &mut index, &mut draft, "genre:scores").as_deref(),
            Some("year:1985")
        );
        assert_eq!(
            step_history_previous(&history, &mut index, &mut draft, "year:1985").as_deref(),
            Some("sound:synth")
        );
        // At the oldest entry, Up is a no-op.
        assert_eq!(
            step_history_previous(&history, &mut index, &mut draft, "sound:synth"),
            None
        );

        // Down walks back toward newer entries and restores the draft.
        assert_eq!(
            step_history_next(&history, &mut index, &mut draft).as_deref(),
            Some("year:1985")
        );
        assert_eq!(
            step_history_next(&history, &mut index, &mut draft).as_deref(),
            Some("genre:scores")
        );
        assert_eq!(
            step_history_next(&history, &mut index, &mut draft).as_deref(),
            Some("aartist:bo")
        );
        assert_eq!(index, None);
        assert_eq!(step_history_next(&history, &mut index, &mut draft), None);

        // When the current box already holds history[0], Up jumps straight to history[1].
        assert_eq!(
            step_history_previous(&history, &mut index, &mut draft, "genre:scores").as_deref(),
            Some("year:1985")
        );
        assert_eq!(index, Some(1));
    }

    #[test]
    fn ramps_through_three_colours_like_aurora() {
        assert_eq!(ramp(color::BRIGHTNESS, 0.), 0x3b4cc0);
        assert_eq!(ramp(color::BRIGHTNESS, 0.5), 0xc056d6);
        assert_eq!(ramp(color::BRIGHTNESS, 1.), 0xffd166);
        assert_eq!(ramp(color::WIDTH, 2.), 0x22d3ee);
    }

    #[test]
    fn formats_clock_times() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(245), "4:05");
        assert_eq!(clock(3725), "1:02:05");
    }

    #[test]
    fn rounds_ratings_to_half_stars() {
        assert_eq!(star_halves(None), 0);
        assert_eq!(star_halves(Some(20)), 2);
        assert_eq!(star_halves(Some(70)), 7);
        assert_eq!(star_halves(Some(86)), 9);
        assert_eq!(star_halves(Some(100)), 10);
    }

    #[test]
    fn formats_thousands() {
        assert_eq!(thousands(7), "7");
        assert_eq!(thousands(20802), "20,802");
        assert_eq!(thousands(1122668), "1,122,668");
    }
}
