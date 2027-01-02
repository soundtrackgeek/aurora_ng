# Changelog

All notable changes to Aurora NG are documented here. The project follows [Semantic Versioning](https://semver.org).

## [0.36.2] - 2027-01-02

### Fixed

- **Changes made in Aurora or Music Library show without a restart**: Aurora NG read the library only when it started, so an album retagged later kept its old album artist, title, year, genre, publisher and cover. It now reads the library again within a few seconds of Music Library picking up a change, and adds new albums and removes deleted ones too. The open album, its details and the scroll position stay as they are.
- **Renamed files keep playing**: after **Rename to match tags** in Aurora, the open and the playing album use the new file names.

### Changed

- While a search is shown, its albums stay until the search is run again, so a retagged album does not disappear while you look at it. Press Enter in the search box to search the changed library.

## [0.36.1] - 2026-12-28

### Fixed

- **Artist Rank no longer mixes in soundtracks and scores**: the circled number on album covers, `arank:`, `afrank:`, `sort:arank` and `sort:afrank` counted every album by the artist, so an Elvis Presley studio album was pushed down by his film soundtracks. Scores are ranked only against the artist's other scores, soundtracks only against their other soundtracks, and all other albums against each other, as year Rank already does.

## [0.36.0] - 2026-12-28

### Added

- `hot:` in the search finds albums by the weekly Billboard Hot 100, as in Aurora 0.89.0: `hot:1` finds albums with a song that was number one in any week, as `suk:1` does for the Official UK chart. `sbb:` still reads Billboard's annual list, where 1 is the song of the year. Each side of a double A-side such as "Come Together / Something" counts.

### Changed

- Tracks show their weekly Hot 100 peak as **HOT** instead of the annual Billboard rank as **BB**, so it compares with **UK**, **VG**, **TI** and **NT**. Songs that are only on Billboard's annual list, such as those from before the Hot 100 began in 1958, no longer have a US label.

## [0.35.3] - 2026-12-26

### Added

- **Sync error log**: every time Music Library fails to pick up a rating or Love change, the time, file, error and whether it was seen as temporary are added to `%LOCALAPPDATA%\aurora_ng\sync-errors.jsonl`, so the cause can be found afterwards. The oldest entries are dropped past 256 KB.

### Fixed

- **Ratings reach Music Library sooner after a temporary failure**: a sync that gave way to other work in Music Library, could not be watched, or found Music Library missing while it was being updated is now tried again after 30 seconds instead of 10 minutes, matching Aurora. Until the sync succeeds, Aurora shows the old rating.

## [0.35.2] - 2026-12-20

### Fixed

- **Faster, accent-accurate quoted exact searches (e.g. `album:"animal"`, `album:"drommesang"`)**: `push_album_predicates` in `src/search.rs` now evaluates exact quoted text searches directly against `track_search_fts` content columns using exact folded tokens instead of prefix wildcards (`"animal"*`) followed by random primary-key lookups into `tracks` — eliminating multi-second stalls on common words like `title:"love"`. Folded tokens are also expanded back to the non-decomposing Latin characters that SQLite FTS5's `unicode61` tokenizer does not fold (`æ`, `œ`, `ß`, `þ`, `ø`, `ð`, `đ`, `ł`, `ı`), fixing missed exact matches such as `album:"drommesang"`, `album:"agaetis byrjun"`, `album:"strasse"`, and `title:"saeglopur"`. Punctuation-only values safely fall back to `track_predicate`.

## [0.35.1] - 2026-12-10

### Changed

- **Best-first direction for `sort:score..` and `sort:fscore..`**: `sort:score..` and `sort:fscore..` now sort highest Album Score first (matching `sort:score` / `sort:fscore` and the best-first convention of `sort:rank..`, `sort:frank..`, `sort:arank..`, and `sort:afrank..`), while `sort:..score` and `sort:..fscore` sort lowest Album Score first, matching Aurora 0.86.1.

## [0.35.0] - 2026-12-10

### Added

- **Sort the cover wall by Album Score**: `sort:score` / `sort:..score` (highest first) and `sort:score..` (lowest first), plus `sort:fscore` / `sort:..fscore` / `sort:fscore..` for 100%-rated albums only (placing albums still being rated and unrated albums last), matching Aurora 0.86.0. Lets you rank an artist's solo releases and collaborations head-to-head (for example `aartist:Hans Zimmer AND sort:fscore`).

### Changed

- **Aligned artist grouping with Aurora's `artist_identity_key`**: `arank:`, `afrank:`, cover Artist Rank badges, artist wall grouping, and MusicBrainz artist lookups (`country:`, `born:`, `dead:`, `founded:`, `dissolved:`, and origin flags) now group by Music Library's `albums.artist_identity_key` when published and normalize Unicode dashes on fallback, keeping disambiguated same-name artists separate.

## [0.34.0] - 2026-12-08

### Added

- **Circled Artist Rank on album covers**: the top-left corner of each cover now shows the album's place by Album Score among all albums from the same artist (across all years and genres), matching Aurora 0.85.0. It stays hidden until at least one track is rated, appears in white while the album is still being rated (placed among the artist's fully rated albums without pushing finished albums down) and in green once every track is rated, and updates in real time as you rate or love tracks.
- **Search and sort by Artist Rank**: filter by `arank:` (provisional or final artist rank) and `afrank:` (final 100%-rated artist rank only), with full range support such as `arank:1`, `afrank:3..5`, or `afrank:..3`. Sort the cover wall with `sort:arank`, `sort:..arank`, `sort:afrank`, and `sort:..afrank` (for example `aartist:Hans Zimmer AND sort:afrank`).

## [0.33.0] - 2026-12-06

### Added

- **Sort the cover wall by recently added**: `sort:..added` puts the most recently added albums first and `sort:added..` puts the oldest added first, matching Aurora (using Aurora's recorded `album_additions` when present and falling back to Music Library track order).

## [0.32.1] - 2026-12-05

### Fixed

- The header's album count no longer overlaps the **Clear** button when a search with `sort:random` is active: the cover **Size** slider is slightly more compact, header spacing is tighter, and the search box and status count adapt cleanly to narrower windows.

## [0.32.0] - 2026-12-01

### Added

- **Search by TMDB score credits**, as in Aurora 0.84.0: filter albums by `actor:`, `director:`, `writer:`, `screenplay:`, `creator:`, and `book:yes` / `book:no` using Music Library's imported TMDB movie and TV score credits (for example `actor:sylvester stallone`, `director:scott`, `writer:"george lucas"`, `screenplay:akiva goldsman`, `creator:greg berlanti`, `book:yes`). Unquoted names use accent- and case-insensitive word-prefix matching; quoted names match the full name.
- **Group the cover wall by TMDB score credits**: `group:actor`, `group:director`, `group:writer`, `group:screenplay`, `group:creator`, and `group:book` group albums by their top-billed credit or book-adaptation status, with unmatched albums last.

## [0.31.1] - 2026-11-30

### Changed

- `cr:` with a single percentage now matches that exact rating completeness (`cr:100` matches only 100% rated albums, `cr:85` only 85%). Use `cr:..85` or `cr:0..85` for 0–85%.

## [0.31.0] - 2026-11-27

### Added

- **Search and sort by Rank**, as in Aurora 0.81.0: `rank:` finds the Rank on the album card, provisional ranks included, and `frank:` final ranks only, once every track is rated, such as `frank:1`, `rank:..3` or `frank:1 AND genre:scores`. `sort:rank` and `sort:frank` put every year's #1 albums first, from every pool, then the #2s, with the higher Album Score first among equal ranks; `sort:..rank` and `sort:..frank` reverse it. Albums without a Rank go last.

### Fixed

- The **Syntax** panel shows "Album artist’s origin", "varèse" and "0–5" instead of garbled characters.

## [0.30.0] - 2026-11-25

### Added

- **Keyboard-first navigation from search to playback**: pressing **Enter** in the search box moves focus to the library (except with `sort:random`, where **Enter** still reshuffles). Use **Arrow** keys to move across covers (including across group headers), albums and tracks; press **Enter** to open an album's details or play the selected track, or **Shift+Enter** to play a cover right away.
- **Jump to playing album**: click the playing track's title, artist or album in the now-playing bar to scroll straight back to that album and open its details, clearing an active search filter if the album is hidden by it.
- **Drag-to-scrub seek bar**: hold and drag along the waveform seek bar to scrub smoothly through the playing track.

## [0.29.0] - 2026-11-25

### Added

- **Search history**: the last 20 searches are remembered in `settings.json`. Press **Up** and **Down** in the search box to cycle through recent queries (restoring any draft you were typing when you return to the bottom), or click a recent query in the **Syntax** panel to run it right away.
- **Tab completion**: press **Tab** in the search box to accept the first completion for the current field or value, highlighted in the **Syntax** panel.

## [0.28.3] - 2026-11-24

### Fixed

- **Covers are found by album, as in Aurora**: the cover wall takes each album's image from Music Library's `album_covers` table instead of looking for a file named after the album's folder. Albums whose image has another name now show it, like L'Amour Toujours (folder 2001, image 1999) and Elephunk (image "The Black Eyed Peas - …"). The app also starts faster, because it no longer reads the whole covers folder.

### Removed

- The `AURORA_NG_COVERS` environment variable. The catalog says where each cover is.

## [0.28.2] - 2026-11-23

### Added

- The search bar's **Syntax** panel shows field examples and offers clickable completions as you type. Syntax errors appear before a catalog search runs.

### Changed

- Album search starts after a 450 ms pause. Enter still searches immediately.

## [0.28.1] - 2026-11-23

### Fixed

- **Accents no longer get in the way of finding artists**: exact searches in quotes ignore accents, so `aartist:"gunther"` finds Günther and `aartist:"tiesto"` finds Tiësto, as unquoted searches like `aartist:gunther` already did. Typing an artist's name to jump to them works without accents too: `gu` reaches Günther.

## [0.28.0] - 2026-11-23

### Added

- **Clickable hearts**: click the heart next to a track, in the album details or in the now-playing bar, to love it or take Love away again. Until now the heart only showed Love, so Ctrl+Alt+L on the playing track was the only way to change it.

## [0.27.1] - 2026-11-23

### Changed

- **Rank** counts only fully rated albums (every track rated), matching Aurora and the Album Score chart. An album still being rated is placed among the finished albums of its year, so its Rank moves as you rate it, but it never pushes a finished album down. Rank turns green once every track of the album is rated.

## [0.27.0] - 2026-11-22

### Added

- **Rating log**: every rating and Love change is added to `%LOCALAPPDATA%\aurora_ng\rating-log.sqlite3` (table `rating_changes`) with the time, the track, its album, and the rating and Love before and after, so other programs can see what was rated. Music Library only keeps each album's totals.

## [0.26.0] - 2026-11-22

### Added

- **Rank** after the Album Score, on the cover wall and in the album details, as in Aurora 0.78.0: the album's place by Album Score among the albums of its year, like `Rank: 27`. Only the Album Score counts, not the rating. Scores (the `genre:scores` genres) are ranked only against scores, Soundtrack albums only against soundtracks, and everything else against everything else. It is worked out again when a rating changes an album's Album Score.

## [0.25.0] - 2026-11-18

### Added

- `svg:` finds albums with a track that charted as a single on VG-lista in the range, as in Aurora 0.76.0, like `year:1985 AND svg:..10`. `vg:` still searches the album chart.

## [0.24.0] - 2026-11-17

### Added

- `sbb:`, `suk:`, `sti:` and `snt:` in the search find albums by their singles, as in Aurora 0.72.0: an album matches when one of its tracks charted as a single on Billboard, the Official UK chart, Ti i skuddet or Norsktoppen in the range. `year:1990 AND sti:5..10` finds 1990 albums with a track that peaked between 5th and 10th place on Ti i skuddet. `yes` finds albums with any charting single, `no` albums with none.

## [0.23.0] - 2026-11-17

### Added

- The seek bar's waveform is coloured by sound, as in Aurora 0.71.0: by brightness (blue dull, gold bright, the default) or stereo width (orange narrow, cyan wide), from Music Library's per-second timelines. The button after the total time switches between them and the plain colours, and the choice is saved with the other settings. Tracks without a current timeline keep the plain waveform.
- Faint ticks on the waveform mark where the sound changes.
- **Skip intro** jumps past a long quiet opening (at least 30 seconds, 6 dB or more below the track's median level) to where the main part starts, marked with a cyan dot. It uses the same rules as Aurora, so both apps show the same sections and intros.

## [0.22.0] - 2026-11-16

### Added

- `vibe:` in the search finds albums that sound like a description in your own words, like `vibe:"dark ambient drone" AND year:1990..1999 AND cr:..50`. It keeps the best-fitting 2% of albums and combines with every other field. The album sounds come from Aurora 0.66.0 or newer; a new description goes to Music Library's CLAP worker (Music Library 0.216.0 or newer).
- `sort:vibe` puts the best fit to the query's first `vibe:` description first on the cover wall.

## [0.21.0] - 2026-11-16

### Added

- `sound:` in the search finds albums by what they sound like: orchestral, choir, strings, piano, guitar, synth, hybrid, ambient, percussion, chiptune, jazz or vocals, like `genre:scores AND sound:synth AND year:1980..1989`. `group:sound` puts the cover wall's albums under their most common sound. The sounds come from Aurora 0.65.0 or newer, whose descriptor file Aurora NG reads; without it `sound:` finds nothing.

## [0.20.0] - 2026-11-16

### Added

- A "back to top" button on the cover wall: once you scroll down, a round arrow shows in the bottom right corner, and clicking it goes back to the first row. **Home** does the same. Open album details stay open.

## [0.19.0] - 2026-11-14

### Added

- `group:` in the search box groups the cover wall under headers that show each group's name and album count: `group:genre`, `group:aartist`, `group:publisher`, `group:country`, `group:year`, `group:decade`, `group:love` (loved-track count) and `group:ar` (album rating in half stars). Each group starts on a new row, keeps the `sort:` order inside it, and albums without a value come last. Text groups take `az`/`za`; numeric groups take `..` like `group:..year`. It combines with any search and with `sort:`. Aurora gets the same `group:` and `sort:`.
- Albums now carry their loved-track count and artists their country's name, read from Music Library's catalog. Older catalogs without these columns still load.

## [0.18.0] - 2026-11-14

### Added

- The flag of the artist's country before their name, as in Aurora, under each cover on the cover wall and in the album details header, like "🇬🇧 Chateaux · 1983". The country is the one Music Library looked up on MusicBrainz (`musicbrainz_artist_origin_countries`). Artists without a known country, or from countries with no flag of their own (such as the Soviet Union), show no flag. All 271 flags from flag-icons (MIT) are compiled into the app.

## [0.17.0] - 2026-11-12

### Added

- A flame after the title of each album's three most-listened tracks on Last.fm, as in Aurora, in the album details and the Tracks column. Tracks are ranked by Last.fm listeners, then plays. Counts are read from Music Library's catalog and Aurora's Last.fm cache first. Missing or week-old ones are looked up in the background (at most five requests a second) with the Last.fm key Aurora or Music Library saved in Windows Credential Manager, or `LAST_FM` from the environment or `.env.local`, and saved in Aurora NG's own cache.

## [0.16.0] - 2026-11-12

### Added

- The seek bar shows the playing track's waveform, as in Aurora, so you can see the quiet and the loud parts. It is read from the audio file in the background when the track starts (a few tenths of a second), drawn bright up to where playback is and dim after, with a line at the current position. Until it is ready, or for a file that cannot be read, the plain bar is shown.

### Changed

- The now-playing bar is a little taller, to fit the waveform, and the seek bar moves smoothly instead of a second at a time.

## [0.15.0] - 2026-11-11

### Added

- Album chart positions, as in Aurora: every album that charted shows its best position on Billboard, Official UK and VG Lista, each with its country's flag, under big covers and in the album details header.
- Single chart positions after each track's title, in the album details and the Tracks column: BB (Billboard), UK (Official UK), VG (VG Lista), TI (Ti i Skuddet) and NT (Norsktoppen), read from the ranks Music Library stores for each track.
- A disc after the title of tracks released as official singles, from Music Library's MusicBrainz-confirmed singles (`track_singles`, Music Library 0.210.0 or newer). Possible singles are left out, as in Aurora.

### Changed

- Big covers on the cover wall are one line taller, to fit the chart positions. The line is kept for albums that never charted, so the ratings in a row line up.

## [0.14.0] - 2026-11-11

### Added

- **Your registered plays** and **Your listening time** for the playing track in the now-playing bar, as in Aurora's inspector. They count every play: Aurora NG's own, Aurora's on this computer, Music Library's player (Tonehavn), and other computers' histories in `OneDrive\_musicbackup`, and they update live while the track plays.
- Aurora NG keeps a listening history the way Aurora does: a play registers after 30 seconds of listening (or the whole track, when it is shorter), and only forward playback counts, so seeking ahead adds nothing. It uses Aurora's history format in `%LOCALAPPDATA%\aurora_ng\aurora-history.sqlite3`, under its own device (`aurora-ng-<computer>`).
- The history is published as `aurora-history-aurora-ng-<computer>.sqlite3` in `OneDrive\_musicbackup` (at most once a minute while playing, and on close), so Aurora shows Aurora NG's plays too. A new install on the same computer starts from that copy.
- Registered plays are sent to Music Library's listening history through its `recordPlays` bridge operation, as Aurora sends them; plays Music Library already has from Aurora are ignored, so nothing is counted twice.

## [0.13.0] - 2026-11-11

### Added

- Windows-wide shortcuts with the same keys as Aurora, working while another program has focus: Ctrl+Alt+P plays or pauses, Ctrl+Alt+N skips to the next track, Ctrl+Alt+Num 1 to Num 5 rate the playing track, Ctrl+Alt+Num 0 clears its rating, and Ctrl+Alt+L toggles its Love. If another program (such as Aurora) already has some of the keys, the now-playing bar says which.
- Toggle Love works as in Aurora: it writes MusicBee's `LOVE RATING` tag (`L`) into the MP3 with the same verified, atomic save as ratings, or removes it; a banned track becomes loved. Music Library then re-reads the file. The now-playing bar shows a heart for the playing track.

### Changed

- Rating and Love from the keyboard always go to the track that is playing, never to the one selected in the window. Ctrl+0 to Ctrl+5 no longer rate the selected track; clicking stars still rates any track.

## [0.12.0] - 2026-11-11

### Added

- Rate tracks with one to five whole stars by clicking the stars in the album details, the Tracks column or the now-playing bar; hovering previews the rating, and clicking a track's current rating clears it. Ctrl+1 to Ctrl+5 rate the selected (or playing) track and Ctrl+0 clears it. Half stars cannot be set.
- As in Aurora, the rating is written into the MP3 as MusicBee's `POPM` frame, through a verified working copy and an atomic replace that keep every other tag and the audio unchanged. Music Library is then asked through its bridge to re-read the file, which updates the track's rating and the album's rating and Album Score in its catalog.
- Ratings Music Library has not picked up yet keep showing, are saved in `%LOCALAPPDATA%\aurora_ng\pending-ratings.json`, and are handed to it again every 30 seconds and after a restart. The now-playing bar shows what ratings are doing.

## [0.11.0] - 2026-11-11

### Added

- `sort:` in the search box orders the cover wall: `sort:random`, `sort:year..` (oldest first), `sort:..year` (newest first), `sort:album az` / `za` (album title), `sort:aartist az` / `za` (album artist), and `sort:az` / `sort:za` as short forms for album title. It can go anywhere in a query, alone or with a search, like `genre:scores sort:random`. Aurora does not have it.
- With `sort:random`, Enter in the search box or the new **Shuffle** button gives a new draw. The draw is remembered between runs.

## [0.10.0] - 2026-11-11

### Added

- A search box in the header that filters the albums on the cover wall and in the columns, using Aurora's search language: fields such as `aartist:`, `genre:`, `year:`, `cr:` and `love:`, exact values in quotes, ranges with `..`, and `AND`, `OR`, `NOT`. `genre:scores` covers every film, TV and game score genre. For example, `year:2000..2009 AND genre:scores AND cr:..99` finds score albums from the 2000s that are not fully rated, and `aartist:"bon jovi"` finds Bon Jovi but not Jon Bon Jovi.
- The search starts 2 seconds after you stop typing, so it does not run for every letter; Enter searches right away. Esc or **Clear** shows everything again. Ctrl+K or Ctrl+F jumps to the box.
- The header shows how many albums and artists matched, and explains a query it cannot read. The selected album stays selected when it is among the results.
- The search is remembered and runs again at the next start.

## [0.9.0] - 2026-11-11

### Added

- The app remembers how it looked when it was closed and opens the same way: cover wall or columns, the cover size, the selected album and track, whether the album's details were open, and the window's position, size and maximized state. The album is scrolled into view, and if it is no longer in the library the app starts at the first artist. Settings are saved in `%LOCALAPPDATA%\aurora_ng\settings.json`, also just before an update restarts the app.

### Changed

- The first time it starts, the app opens on the cover wall with 500-pixel covers, instead of the columns with 180-pixel covers.

## [0.8.0] - 2026-11-11

### Added

- The app installs itself: the first time the downloaded `aurora_ng-windows-x64.exe` runs, it copies itself to `%LOCALAPPDATA%\Programs\Aurora NG\Aurora NG.exe`, adds an **Aurora NG** shortcut to the Start Menu, and starts from there. It now shows as "Aurora NG" in Start Menu search and can be pinned to Start and the taskbar. If the shortcut is removed, the installed app puts it back the next time it starts.

## [0.7.0] - 2026-11-11

### Added

- An app icon: aurora curtains in the app's teal, violet and pink over a night sky, with a pair of music notes. It is built into the exe, so the Start Menu, taskbar, Explorer and the window's title bar show it. Small sizes use a simpler drawing so they stay sharp.
- The exe now carries its name and version ("Aurora NG", 0.7.0), shown in its Properties and in Task Manager instead of "aurora_ng.exe".

## [0.6.0] - 2026-11-11

### Added

- Covers 300 pixels or wider show two more lines under the title and artist, without clicking: genre · label · track count · length (like "Action · Varese Sarabande · 15 tracks · 40:09"), then the average rating in stars and the Album Score (like "★★★½ 3.60 · Album Score: 3.60"). The details panel then leaves this info out.

### Changed

- On smaller covers, the details panel header is laid out like Aurora's album detail: a small cover next to the title, artist and year, the info line and the rating line, instead of labeled columns.
- Average rating and Album Score show two decimals, as in Aurora.

## [0.5.0] - 2026-11-11

### Added

- Album details on the cover wall: clicking a cover opens a panel right below its row, pushing the covers underneath down. It shows the album's title, artist and year, its track count, total length, label, average rating in stars and Album Score, and a table of tracks with number, title, artist (only when it differs from the album artist), time, star rating and Love. Click the cover again or press Esc to close it; double-click a track to play the album from there.
- When the details open near the bottom of the window, the wall scrolls just enough to show them, keeping the album's row in view.

### Changed

- The year under a cover is always the album's original year. It no longer falls back to the release year when the year is missing.

## [0.4.0] - 2026-11-11

### Added

- A **Size** slider in the header while the cover wall is shown sets the cover size from 50 to 500 pixels, updating the wall as you drag. The album at the top left stays in view. Below 100 pixels, titles are hidden so more covers fit.

### Changed

- The header says **Aurora NG** (Next Generation) instead of Aurora.
- Cover thumbnails come in four sizes (128, 256, 512 and 1024 pixels). The wall uses the smallest one that is sharp at the current cover size and screen scaling, and keeps showing the smaller one until a bigger one is ready.
- Thumbnail memory is limited to 192 MB instead of 300 thumbnails, since sizes now vary. Covers on screen are never dropped.

## [0.3.0] - 2026-11-11

### Added

- Cover wall: a **Cover wall** button in the header shows every album as a grid of covers. Click a cover to select the album, double-click to play it, and type an artist's name to jump to their albums. Switching back to the columns keeps the album selected.
- Album covers are matched to albums by folder name from `C:\_code\music_backup_v5\AlbumCovers`, or the folder in `AURORA_NG_COVERS`.
- Covers are shrunk to 320 × 320 thumbnails in the background and saved in `%LOCALAPPDATA%\aurora_ng\thumbnails`. Only covers on screen are loaded, and memory use stays bounded however far you scroll.
- The header shows how many albums have a cover.

## [0.2.1] - 2026-11-11

### Changed

- Faster release builds: tests run in release mode so they share compiled dependencies with the build, and a new CI workflow builds and tests every push to `master`, keeping a cache that the release workflow reuses.

## [0.2.0] - 2026-11-11

### Added

- In-app updates: Aurora NG checks GitHub for a newer release when it starts and every 30 minutes after that. The header has a **Check for updates** button, and when an update is found, an **Update to vX.Y.Z** button downloads it, replaces the app and restarts it.
- The header shows the app version.
- A GitHub Actions release workflow: pushing a `vX.Y.Z` tag tests and builds the Windows app and publishes `aurora_ng-windows-x64.exe` as a GitHub Release, with notes taken from this changelog.

## [0.1.0] - 2026-11-11

### Added

- A native Rust + GPUI app that reads Aurora's Music Library catalog read-only (`%APPDATA%\com.local.musiclibrary\music-library.sqlite3`, or the path in `AURORA_NG_CATALOG`).
- Library browser with Artists → Albums → Tracks columns, using virtualized lists for large libraries.
- Type an artist's name anywhere in the window to jump to it.
- Playback with rodio: double-click an album or track to play the album from there, with automatic advance to the next track.
- Now playing bar with previous, play/pause and next, elapsed and total time, and a clickable progress bar for seeking. Space plays or pauses.
