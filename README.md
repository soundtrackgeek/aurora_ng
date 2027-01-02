# Aurora NG

<img src="assets/app-icon/aurora_ng.png" alt="Aurora NG icon" width="128">

Aurora NG is [Aurora](https://github.com/soundtrackgeek/aurora) rebuilt as a native Rust app with [GPUI](https://gpui.rs), the GPU-accelerated UI framework behind the Zed editor.

Version **0.36.2** browses and searches your library, shows a wall of album covers with their artist rank, chart positions, singles and most popular tracks, plays music, rates and loves tracks (also with Windows-wide shortcuts), counts your plays together with Aurora and Music Library, and keeps itself up to date.

## What it does

- **Browse**: three columns, **Artists → Albums → Tracks**. Click an artist to see their albums (oldest first), and click an album to see its tracks. Long lists scroll smoothly, even with tens of thousands of artists.
- **Cover wall**: click **Cover wall** in the header to swap the columns for a grid of every album's cover, in artist order. From 300 pixels up, every cover also shows three more lines under its title: genre · label · track count · length, the album's chart positions (see **Charts and singles**), then the average rating in stars, the Album Score and the album's Rank (see **Rank**). Click a cover to open the album's details right below its row, pushing the covers underneath down: a header with the same info (only on smaller covers, where it isn't already under the cover), then every track with its number, title (with its chart positions and single disc), artist (when it differs from the album artist), time, star rating and a heart for loved tracks. Click the cover again or press Esc to close the details. Double-click a cover to play the album, or double-click a track in the details to play from there. Typing an artist's name jumps to their albums. Once you've scrolled down, a round arrow button in the bottom right corner takes you back to the top of the wall; **Home** does the same. Drag the **Size** slider in the header to make the covers anywhere from 50 to 500 pixels wide; the wall updates as you drag. Below 100 pixels, the titles are hidden so more covers fit. Click **Cover wall** again to go back to the columns, with the same album selected.
- **Rank**: after the Album Score, every album shows its year Rank, like `Rank: 27`: its place by Album Score alone (the rating does not count) among the fully rated albums (every track rated) of its year, the original year rather than a reissue's. An album still being rated is placed among those finished albums, so its Rank moves as you rate it without pushing them down; the Rank turns green once every track is rated. Albums in a `genre:scores` genre (Action, Animation, Comedy, Documentary, Drama, Fantasy, Horror, Sci-Fi, Thriller, TV, Video Game, Western, Anime) are ranked only against other scores, Soundtrack albums only against other soundtracks, and all other albums against each other, leaving scores and soundtracks out. Albums with the same score share a rank. Albums without an Album Score or a year show `Rank: —`. When a rating changes the album's Album Score, the ranks of that year are worked out again, as Aurora does.
- **Artist Rank**: the top-left corner of each album cover shows a circled number for the album's place by Album Score among the same artist's albums from every year. Scores are ranked only against the artist's other scores, soundtracks only against their other soundtracks, and all other albums against each other. It stays hidden until at least one track is rated, updates in real time as you rate or love tracks, and uses white while the album is still being rated and green once every track is rated. Like year Rank, partially rated albums are placed among the artist's fully rated albums without pushing finished albums down.
- **Picks up where you left off**: closing the app remembers the view (cover wall or columns), the cover size, the search, the selected album and track, whether its details were open, and the window's position and size. The next start opens the same way, with that album in view. The first start opens on the cover wall with 500-pixel covers. The settings are kept in `%LOCALAPPDATA%\aurora_ng\settings.json`; delete it to start fresh.
- **Search**: the box in the header filters the albums, on the cover wall and in the columns, with the same search language as Aurora ([Aurora's search guide](https://github.com/soundtrackgeek/aurora/blob/master/docs/search.md)). Click it or press **Ctrl+K** (or **Ctrl+F**) and type; valid searches start after a 450 ms pause, or right away with **Enter**. Press **Tab** to accept the first completion, and **Up** / **Down** to cycle through your recent searches (the last 20 are remembered in `settings.json`). Open **Syntax** for search fields, examples, recent searches, and clickable completions for fields, genres, countries and sound descriptors. Syntax errors appear as you type. **Esc** or **Clear** empties the box and shows everything again; a second **Esc** leaves the box. The header then shows how many albums matched, like "1,756 of 73,931 albums · 412 artists". The selected album stays selected (with its details open) when it is among the results, and the search is remembered for the next start. Some examples:

  | Query | Finds |
  | --- | --- |
  | `aartist:"bon jovi"` | Albums whose album artist is exactly Bon Jovi |
  | `aartist:bon jovi` | Album artists with words starting with "bon" and "jovi": Bon Jovi and Jon Bon Jovi |
  | `year:2000..2009 AND genre:scores AND cr:..99` | Score albums from 2000 through 2009 that are 0–99% rated |
  | `year:1990 AND sti:5..10` | 1990 albums with a track that peaked between 5th and 10th place on Ti i skuddet |
  | `year:1980..1985 AND cr:..99 AND love:1.. NOT genre:scores OR soundtrack` | 1980–1985 albums, not fully rated, with at least one loved track, that are neither scores nor soundtracks |

  Fields: `artist:` (track artist), `aartist:` (album artist), `album:`, `title:`, `genre:`, `publisher:`, `country:`, `year:` (original year), `ryear:` (release year), `cr:` (rating completeness %), `love:` (loved tracks), `single:` (official singles), `minutes:`, `ar:` (album rating, 0–5), `rank:` (the Rank on the album card, provisional or final), `frank:` (final Rank only, once every track is rated, like `frank:1 AND genre:scores`), `arank:` (the circled Artist Rank on the cover, provisional or final, once at least one track is rated), `afrank:` (final Artist Rank only, once every track is rated, like `afrank:1`, `afrank:3..5`, `afrank:..3`), `actor:`, `director:`, `writer:`, `screenplay:`, `creator:` (movie and TV score credits from Music Library's TMDB sync, like `actor:sylvester stallone`, `director:scott`, `writer:"george lucas"`, `screenplay:akiva goldsman`, `creator:greg berlanti`), `book:` (`book:yes` / `book:no` for scores based on a book), `bb:`, `uk:`, `vg:` (album chart ranks), `hot:` (albums with a track whose best week on the Billboard Hot 100 is in the range, so `hot:1` finds every weekly US number one), `sbb:`, `suk:`, `svg:`, `sti:`, `snt:` (albums with a track that charted as a single on Billboard's annual list, where 1 is the song of the year, the Official UK chart, VG-lista, Ti i skuddet or Norsktoppen, like `year:1990 AND sti:5..10`), `born:`, `dead:`, `founded:`, `dissolved:`. Unquoted words match word beginnings; quotes match the whole value exactly. Case and accents never count, so `aartist:gunther` and `aartist:"gunther"` both find Günther. Combine with `AND` or a comma, `OR` (the value after it keeps the field: `year:1985 OR 1987`) and `NOT` or a leading `-`; operators must be uppercase. Ranges use `..` and include both ends: `year:1985..`, `cr:50..80`, `cr:..85`, `love:..3`. A single `cr:` value is exact (`cr:100` means 100% rated; use `cr:..85` or `cr:0..85` for 0–85%). `genre:scores` stands for the film, TV and game score genres (Action, Animation, Comedy, Documentary, Drama, Fantasy, Horror, Sci-Fi, Thriller, TV, Video Game, Western, Anime). `sound:` finds albums by what they sound like: `orchestral`, `choir`, `strings`, `piano`, `guitar`, `synth`, `hybrid`, `ambient`, `percussion`, `chiptune`, `jazz` or `vocals` (also `choral`, `synthesizer`, `drums`, `chip`, `voice`), like `genre:scores AND sound:synth AND year:1980..1989`. An album carries a sound when at least a third of its tracks do. The sounds come from Aurora 0.65.0 or newer, which works them out from Music Library's audio analysis and keeps them in `%APPDATA%\com.soundtrackgeek.aurora\aurora-sound-descriptors.sqlite3`; Aurora NG only reads that file, so without Aurora `sound:` finds nothing. `vibe:` goes further: describe the sound in your own words, like `vibe:"dark ambient drone" AND year:1990..1999 AND cr:..50`, and it keeps the best-fitting 2% of albums, which combine with every other field. It needs Aurora 0.66.0 or newer, which averages each album's CLAP embedding in the same file; a description Aurora has not searched for yet goes to Music Library's `music-clap-worker.exe` (Music Library 0.216.0 or newer), which takes about a second. `sonic:` is not available, since it needs Aurora's audio analysis. A query that is not valid shows what is wrong next to the box.

  **Sorting the cover wall**: add one `sort:` anywhere in the query, on its own or with a search, separated by a space, comma or `AND`, like `genre:scores sort:random` or `year:1980..1989, sort:..year`. It changes the order of the cover wall; the columns keep their artist order. Aurora has the same `sort:` in Songs and Albums.

  | Sort | Order |
  | --- | --- |
  | `sort:random` | Shuffled. Press **Enter** in the search box or click **Shuffle** for a new draw |
  | `sort:year..` / `sort:..year` | Oldest first / newest first; albums without a year go last |
  | `sort:added..` / `sort:..added` | Order added to the library, oldest / most recently added first (uses Aurora's recorded album additions when present, falling back to Music Library track order) |
  | `sort:score` / `sort:..score` | Album Score, highest / lowest first (`sort:score..` is the same as `sort:score`); albums without a score go last |
  | `sort:fscore` / `sort:..fscore` | Final Album Score only (100%-rated albums), highest / lowest first (`sort:fscore..` is the same as `sort:fscore`, for example `aartist:Hans Zimmer AND sort:fscore..`); albums still being rated and unrated albums go last |
  | `sort:album az` / `sort:album za` | Album title A–Z / Z–A (`sort:albums` works too) |
  | `sort:aartist az` / `sort:aartist za` | Album artist A–Z / Z–A |
  | `sort:az` / `sort:za` | Short for `sort:album az` / `sort:album za` |
  | `sort:rank` / `sort:..rank` | Rank as the album card shows it, best / worst first: every year's #1 albums first (one per pool: scores, soundtracks and everything else), then the #2s, with the higher Album Score first among equal ranks; albums without a Rank go last |
  | `sort:frank` / `sort:..frank` | The same with final ranks only; albums still being rated go last |
  | `sort:arank` / `sort:..arank` | Artist Rank as the cover badge shows it, best / worst first (equal ranks by Album Score, highest first); albums with no rated tracks go last |
  | `sort:afrank` / `sort:..afrank` | Final Artist Rank only, best / worst first (for example `aartist:Hans Zimmer AND sort:afrank`); albums still being rated go last |
  | `sort:vibe` | Best fit to the query's first `vibe:` description first; needs a `vibe:` in the query |

  Without `az` or `za`, `sort:album` and `sort:aartist` sort A–Z. Albums in the same year are ordered by artist, then title; albums with the same title by artist, then year. The shuffled order is remembered, so the app opens with the same draw after a restart.

  **Grouping the cover wall**: add one `group:` the same way, like `group:genre`, `year:1980..1989 group:country` or `group:decade sort:random`. The wall then shows each group under a header with its name and album count, and each group starts on a new row. Within a group the albums keep the `sort:` order, or artist order without one. Albums with no value (no genre, no year, not rated) come last, under "No genre", "No year" and so on. Aurora has the same `group:`.

  | Group | Groups by | Order |
  | --- | --- | --- |
  | `group:genre` | Genre | A–Z |
  | `group:aartist` | Album artist | A–Z |
  | `group:publisher` | Publisher or label | A–Z |
  | `group:country` | The country the album artist is from, as Music Library found it on MusicBrainz | A–Z |
  | `group:year` | Original year | Oldest first |
  | `group:decade` | Decade of the original year, like "1980s" | Oldest first |
  | `group:love` | Number of loved tracks | Most loved first |
  | `group:ar` | Album rating, in half stars, like "4.5 stars" | Highest first |
  | `group:sound` | The album's most common sound, like "Synth" or "Choir" (see `sound:`); "No sound descriptor" without one | A–Z |
  | `group:actor` | Top-billed movie or TV actor (TMDB score credits); "No actor" without one | A–Z |
  | `group:director` | Top-billed movie or TV director (TMDB score credits); "No director" without one | A–Z |
  | `group:writer` | Top-billed movie or TV writer (TMDB score credits); "No writer" without one | A–Z |
  | `group:screenplay` | Top-billed screenplay writer (TMDB score credits); "No screenplay" without one | A–Z |
  | `group:creator` | Top-billed TV series creator (TMDB score credits); "No creator" without one | A–Z |
  | `group:book` | Whether the score is based on a book ("Based on a book" / "Not based on a book") | A–Z |

  Add `za` (or `az`) after a text group to reverse it, like `group:genre za`. Numeric groups use the `..` of `sort:year..`: `group:year..` / `group:..year` for oldest / newest first, and `group:love..` or `group:ar..` for lowest first.
- **Country flags**: the flag of the country an artist is from is shown before their name, as in Aurora, under each cover and in the album details header, like "🇬🇧 Chateaux · 1983". The country comes from Music Library's MusicBrainz lookups; artists without one show no flag.
- **Charts and singles**, as in Aurora, from what Music Library knows (nothing is looked up online):
  - Albums show their best position on the album charts, each with its country's flag: 🇺🇸 Billboard, 🇬🇧 Official UK and 🇳🇴 VG Lista, like "🇺🇸 #1 🇬🇧 #1 🇳🇴 #3" for Thriller. They are under big covers and in the album details header.
  - Tracks show their best position on the singles charts after the title, in the album details and the **Tracks** column: **HOT** (Billboard Hot 100), **UK** (Official UK), **VG** (VG Lista), **TI** (Ti i Skuddet) and **NT** (Norsktoppen), like "Billie Jean HOT #1 UK #1 VG #5 TI #3".
  - A disc after a track's title means it was released as an official single, as confirmed by MusicBrainz. Singles Music Library only marks as possible are left out, as in Aurora. Single discs need Music Library 0.210.0 or newer.
- **Popular tracks**: an orange flame after a track's title marks the album's three most-listened tracks on Last.fm, as in Aurora, in the album details and the **Tracks** column. Listener counts come first from Music Library's catalog and Aurora's Last.fm cache, so most albums show their flames right away. Tracks neither knows (or only knew more than a week ago) are looked up on Last.fm in the background when you open the album, and saved in `%LOCALAPPDATA%urora_ngurora-lastfm-cache.sqlite3`. The lookups need a Last.fm API key. Aurora NG uses the one Aurora or Music Library saved in Windows Credential Manager, the `LAST_FM` environment variable, or, in development builds, `LAST_FM` in `.env.local` in the source folder. Without a key, only the saved counts are used.
- **Rate tracks**: click a star next to a track to give it one to five stars: in the album's details on the cover wall, in the **Tracks** column, or next to the playing track in the now-playing bar. Hovering shows the rating a click will give. Clicking the stars a track already has clears its rating. The playing track can also be rated from anywhere with the shortcuts below. Ratings are always whole stars; half stars set in other programs are still shown. Rating works the way it does in Aurora:
  1. The rating is written into the MP3 itself, as the `POPM` frame MusicBee and Aurora use (owner `MusicBee`; 1★ = 1, 2★ = 64, 3★ = 128, 4★ = 196, 5★ = 255). An old Windows-style `Default` rating frame is replaced; other players' rating frames and every other tag are kept. The new tag goes into a hidden working copy next to the MP3, which is checked (the rating reads back, every other tag and the audio itself are unchanged) and then swapped in with one atomic replace, so the MP3 is never left half written.
  2. Music Library is then asked to read that one file again, through the same bridge Aurora uses (`music-library.exe --aurora-bridge`). It updates its catalog: the track's rating, and the album's rating and Album Score, which the app then shows. Aurora NG still never writes the catalog itself.

  The new rating shows right away. When Music Library can't be reached or is busy, the rating stays in the MP3 and in `%LOCALAPPDATA%\aurora_ng\pending-ratings.json`, keeps showing, and is handed to Music Library again every 30 seconds, also after a restart; the now-playing bar says how many are waiting. If Music Library turns the file down for another reason, the next try is after 10 minutes. Every failed try is added to `%LOCALAPPDATA%\aurora_ng\sync-errors.jsonl` with the time, the file, the error and whether it was seen as temporary; the oldest entries are dropped when the file grows past 256 KB. Only MP3s can be rated. Music Library must be installed in `%LOCALAPPDATA%\Music Library` (or set `AURORA_MUSIC_LIBRARY_EXE` to its `music-library.exe`, as for Aurora).
- **Love tracks**: click the heart next to a track to love it, and click a filled heart to take Love away again: in the album's details on the cover wall, or next to the playing track in the now-playing bar. Love is saved the same way as a rating (into the MP3 first, then into Music Library). A banned track becomes loved.
- **Shortcuts that work everywhere**: the same keys as Aurora, working even while another program has focus. Rating and Love always go to the track that is **playing**, never to the one selected in the window.

  | Keys | Does |
  | --- | --- |
  | **Ctrl+Alt+P** | Play or pause |
  | **Ctrl+Alt+N** | Next track |
  | **Ctrl+Alt+Num 1** … **Num 5** | Rate the playing track 1 to 5 stars |
  | **Ctrl+Alt+Num 0** | Clear its rating |
  | **Ctrl+Alt+L** | Toggle Love: loved becomes neutral, anything else becomes loved |

  The rating keys are on the numeric keypad, with Num Lock on. Love is saved like a rating, into the MP3 first (MusicBee's `LOVE RATING` tag, `L`) and then into Music Library; the now-playing bar shows a heart for the playing track, which can also be clicked. Windows lets only one program own a shortcut, so **don't run Aurora and Aurora NG at the same time**: whichever starts second can't use the keys, and Aurora NG then names the ones it couldn't get in the now-playing bar. Close the other program and restart Aurora NG to get them back.
- **Rating log**: every rating and Love change Aurora NG saves is added to `%LOCALAPPDATA%\aurora_ng\rating-log.sqlite3`, so other programs (like Watchme) can see what you rated, when, and from what to what; Music Library only keeps each album's totals. There is one row per saved change in the `rating_changes` table, written right after the MP3 is saved and checked. Each row has `changed_at_ms` (Unix time in milliseconds), the track (`track_key` as in the listening history, `path`, `title`, `artist`), its album (`album_id` from Music Library's catalog, plus `album` and `album_artist` when the album is known), `rating_before` and `rating_after` (0–100, 20 per star, empty for no rating) and `love_before` and `love_after` (`neutral`, `loved` or `banned`). Rows are only ever added. A change that could not be saved, or a click that changed nothing, is not logged.
- **Find an artist**: start typing a name anywhere in the window ("pink f") to jump to the first matching artist (not while typing in the search box). Accents are optional: `tie` reaches Tiësto.
- **Play**: double-click an album to play it from the start, or double-click a track to play the album from that track. You can also navigate entirely from the keyboard: pressing **Enter** after a search returns focus to the library (except with `sort:random`, where **Enter** reshuffles), **Arrow** keys move across covers, albums and tracks, **Enter** opens an album's details or plays the selected track (**Shift+Enter** plays a cover immediately), and **Esc** closes details. The album plays through to the end.
- **Now playing bar**: previous, play/pause and next buttons, plus elapsed and total time. Click the playing track's title, artist or album to jump straight back to that album and open its details (clearing an active search filter if needed). The seek bar shows the track's waveform, read from the file as it starts playing, as in Aurora: the quiet and the loud parts are easy to see, bright up to where you are and dim after. Click or drag along it to scrub to any point in the track. Since 0.23.0 the waveform is coloured by sound, as in Aurora 0.71.0: the button after the total time switches between **Brightness** (blue dull, gold bright), **Stereo width** (orange narrow, cyan wide) and **Plain**, and the choice is remembered. Faint ticks mark where the sound changes. A track that opens with a long quiet stretch gets **Skip intro · 0:39**, which jumps to the main part, marked with a cyan dot. This reads Music Library's per-second timelines (Music Library 0.208.0 or newer); a track without one keeps the plain waveform. **Previous** restarts the track, or goes back one track during its first 3 seconds. On the right, **Your registered plays** and **Your listening time** show how often you have played the track and for how long, as in Aurora.
- **Listening history, shared with Aurora and Music Library**: a play registers once you have listened to 30 seconds of a track (or all of it, when it is shorter), the same rule as Aurora. Only listening counts: pausing stops the clock, and seeking ahead adds nothing. The plays and listening time shown add up every history:
  - Aurora NG's own, in `%LOCALAPPDATA%\aurora_ng\aurora-history.sqlite3`. It uses Aurora's history format, under its own device name (`aurora-ng-<computer>`), and is never mixed into Aurora's file.
  - Aurora's on this computer (`%APPDATA%\com.soundtrackgeek.aurora\aurora-history.sqlite3`) and Music Library's player (Tonehavn), read live but never written.
  - Every other computer's history in `%USERPROFILE%\OneDrive\_musicbackup` (`aurora-history-*.sqlite3`, and `tonehavn-history`).

  Aurora NG publishes its own history there as `aurora-history-aurora-ng-<computer>.sqlite3`, at most once a minute while playing and when it closes, so Aurora counts Aurora NG's plays in its inspector, reports and history too. If the local file is lost, the next start restores it from that copy. Registered plays also go to Music Library's listening history through its bridge (`recordPlays`, every 2 minutes, retried later when Music Library can't be reached); Music Library ignores plays it already has from Aurora, so nothing is counted twice. Which plays have been sent is kept in `%LOCALAPPDATA%\aurora_ng\library-plays.json`. Aurora's played-threshold setting is per device; Aurora NG always uses 30 seconds.
- **Space** plays or pauses.
- **Updates**: the app checks for a new release when it starts and every 30 minutes after that. Click **Check for updates** in the header to check right away. When a new version is out, click **Update to vX.Y.Z** to download it, replace the app and restart.

## Download

Get `aurora_ng-windows-x64.exe` from the [latest release](https://github.com/soundtrackgeek/aurora_ng/releases/latest) and run it. The download is its own installer: the first time it runs, it

- copies itself to `%LOCALAPPDATA%\Programs\Aurora NG\Aurora NG.exe` (no admin rights needed),
- adds **Aurora NG** to the Start Menu,
- starts the installed copy and closes.

Open it from the Start Menu from then on; right-click it there to **Pin to Start** or **Pin to taskbar**. The downloaded file can be deleted. Running the download again installs it over the old copy (close the app first). The app updates itself in place, so the Start Menu entry and pins keep working after updates.

To uninstall, delete the `%LOCALAPPDATA%\Programs\Aurora NG` folder and the Start Menu shortcut (`%APPDATA%\Microsoft\Windows\Start Menu\Programs\Aurora NG.lnk`).

## Your library

Aurora NG reads the same catalog as Aurora: Music Library's database at

```
%APPDATA%\com.local.musiclibrary\music-library.sqlite3
```

Names, years and genres come from the tags in the catalog, never from folder or file names. When Music Library picks up a change, such as an album retagged or renamed in Aurora, Aurora NG shows it within a few seconds. An active search keeps its albums until you press Enter in the search box.

It opens the catalog read-only and never changes it; when you rate a track, Music Library updates the catalog (see **Rate tracks**). Music Library must have imported your music first. To use a catalog somewhere else, set the `AURORA_NG_CATALOG` environment variable to its full path before starting the app.

## Album covers

The cover wall shows the image Music Library lists for each album in the catalog's `album_covers` table, the same one Aurora shows. The images are in

```
C:\_code\music_backup_v5\AlbumCovers
```

Covers are matched by album, not by file name, so an image named differently from the album's folder is still found: the folder `Black Eyed Peas - Elephunk (2003)` gets `The Black Eyed Peas - Elephunk (2003).jpg`. Albums without a cover show their title instead. The header shows how many albums have a cover.

The original images are never changed. Square copies are made as you scroll, in four sizes (128, 256, 512 and 1024 pixels) so covers stay sharp at every size on the slider. They are saved in `%LOCALAPPDATA%\aurora_ng\thumbnails`, so covers load instantly the next time. That folder can be deleted at any time; the copies are made again when needed.

Audio files are played from the folders the catalog records (for example `D:\MUSIC\...`). MP3, FLAC, M4A/AAC, Ogg Vorbis and WAV are supported.

## Building and running

You need Rust **1.95.0** (pinned in `rust-toolchain.toml`; rustup installs it automatically) and, on Windows, the MSVC build tools.

```powershell
cargo run --release
```

The first build compiles GPUI and takes several minutes. Run the tests with `cargo test`.

## App icon

The icon (aurora curtains over a night sky, with a pair of music notes) is built into the exe, so Explorer, the Start Menu, the taskbar and the window all show it, as does the Start Menu shortcut the app makes when it installs itself. `build.rs` embeds `assets/app-icon/aurora_ng.ico` together with the app's name and version, which Windows shows in the file's Properties and in Task Manager.

The icon is drawn by a script. To change it, edit `assets/app-icon/generate.py` and run it from the repository root (needs Python with Pillow and numpy):

```powershell
python assets/app-icon/generate.py
```

It writes the `.ico` (10 sizes, 16 to 256 pixels; the smallest ones are simplified so they stay sharp), a 1024-pixel `aurora_ng.png`, and `preview.png` with every size side by side for checking by eye.

## Releasing

Every push to `master` is built and tested by GitHub Actions (`.github/workflows/ci.yml`), which also keeps the build cache warm. Releases are built by `.github/workflows/release.yml`:

1. Bump `version` in `Cargo.toml` and add the matching section to `CHANGELOG.md`.
2. Commit, then tag and push: `git tag v0.4.0 && git push origin v0.4.0`. Wait for the CI run on `master` to finish first, so the release can reuse its cache.

The workflow checks that the tag matches `Cargo.toml`, runs the tests, builds the release exe and publishes it with that version's changelog notes. Running apps pick it up within 30 minutes.
