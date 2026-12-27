use rust_glass::headless::Headless;
use rust_glass::input::Event;

use super::*;

#[test]
fn stale_search_seq_is_dropped() {
    // Latest submitted seq wins; any older response is stale even if
    // it arrives after the newer one (out-of-order task completion).
    assert!(search_response_is_current(3, 3));
    assert!(!search_response_is_current(2, 3));
    assert!(!search_response_is_current(1, 3));
    assert!(!search_response_is_current(3, 4));
}

#[test]
fn headless_row_click_plays_track() {
    let lib_path =
        std::env::temp_dir().join(format!("oopylo-test-library-{}.json", std::process::id()));
    let set_path =
        std::env::temp_dir().join(format!("oopylo-test-settings-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&lib_path);
    let _ = std::fs::remove_file(&set_path);
    let mut app = OopyloApp::with_paths(lib_path.clone(), set_path.clone());
    app.library = Library::default();
    app.library_path = lib_path;
    // No session restore in tests: they drive the app from a known state.
    app.settings.system.remember_page = false;
    app.settings.playback.resume_last_song = false;
    app.results = vec![TrackItem {
        video_id: "hpSrLjc5SMs".to_string(),
        title: "Wonderwall".to_string(),
        artist: "Oasis".to_string(),
        album: None,
        album_id: None,
        artist_id: None,
        duration: Some("4:19".to_string()),
        duration_secs: Some(259),
        artwork: None,
    }];
    let mut h = Headless::new(1100, 720, 1.0).expect("headless GPU context");
    app.setup(&mut h.ctx);
    h.settle(&mut app, 1.0);
    h.step(
        &mut app,
        1.0 / 60.0,
        &[Event::PointerMoved(vec2(360.0, 166.0))],
    );
    h.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
    h.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
    h.settle(&mut app, 0.5);
    assert!(app.current_track.is_some(), "row click should select track");
    assert!(
        app.loading
            || matches!(
                app.transport.state,
                Transport::Loading | Transport::Buffering | Transport::Playing
            ),
        "row click should start loading (loading={}, state={:?})",
        app.loading,
        app.transport.state
    );
    // Provider thread resolves/downloads in the background (real
    // network + wall-clock); step frames until playback starts.
    for _ in 0..300 {
        h.step(&mut app, 1.0 / 60.0, &[]);
        if app.transport.state == Transport::Playing {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        app.transport.state,
        Transport::Playing,
        "track should reach Playing (status: {})",
        app.status
    );
    assert_eq!(
        app.library.queue.len(),
        1,
        "clicked track joins the queue exactly once (results are not auto-queued)"
    );
    assert_eq!(app.library.history.len(), 1, "play should record history");
    std::thread::sleep(Duration::from_millis(600));
    h.step(&mut app, 1.0 / 60.0, &[]);
    assert!(
        app.audio.position() > Duration::ZERO,
        "playback position should advance"
    );
    // Queue view: drag the first Up next row down past the others.
    app.library.queue = ["a", "b", "c"]
        .iter()
        .map(|id| TrackItem {
            video_id: id.to_string(),
            title: format!("Track {id}"),
            artist: "Queue Tester".to_string(),
            album: None,
            album_id: None,
            artist_id: None,
            duration: Some("3:00".to_string()),
            duration_secs: Some(180),
            artwork: None,
        })
        .collect();
    app.queue_pos = None;
    app.folder = F_QUEUE;
    h.settle(&mut app, 0.5);
    {
        let pixels = h.pixels();
        if let Some(buf) =
            image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(1100, 720, pixels)
        {
            let img = image::DynamicImage::ImageRgba8(buf);
            let mut cursor = std::io::Cursor::new(Vec::new());
            if img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() {
                let _ = std::fs::write(
                    std::env::temp_dir().join("oopylo-test-queue.png"),
                    cursor.into_inner(),
                );
            }
        }
    }
    // Drag by the handle (left strip of the first Up next row).
    h.step(
        &mut app,
        1.0 / 60.0,
        &[Event::PointerMoved(vec2(258.0, 238.0))],
    );
    h.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
    for dy in (20..=160).step_by(20) {
        h.step(
            &mut app,
            1.0 / 60.0,
            &[Event::PointerMoved(vec2(258.0, 238.0 + dy as f32))],
        );
    }
    h.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
    h.settle(&mut app, 0.5);
    assert_ne!(
        app.library.queue[0].video_id, "a",
        "dragging first Up next row down should reorder the queue"
    );

    // Sidebar collapse: settle the spring open->closed, capture, restore.
    app.sidebar_open = false;
    h.settle(&mut app, 1.5);
    {
        let pixels = h.pixels();
        if let Some(buf) =
            image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(1100, 720, pixels)
        {
            let img = image::DynamicImage::ImageRgba8(buf);
            let mut cursor = std::io::Cursor::new(Vec::new());
            if img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() {
                let _ = std::fs::write(
                    std::env::temp_dir().join("oopylo-test-collapsed.png"),
                    cursor.into_inner(),
                );
            }
        }
    }
    app.sidebar_open = true;
    h.settle(&mut app, 1.0);

    // Lyrics: requested automatically on playback start; poll until done.
    for _ in 0..300 {
        h.step(&mut app, 1.0 / 60.0, &[]);
        if !app.lyrics_loading {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!app.lyrics_loading, "lyrics request should complete");
    assert!(
        app.lyrics_data.is_some(),
        "Wonderwall should have LRCLIB lyrics"
    );
    // Render the lyrics view headlessly and save a screenshot for
    // manual inspection (layout/word-highlight check).
    app.folder = F_LYRICS;
    h.settle(&mut app, 0.5);
    let pixels = h.pixels();
    if let Some(buf) = image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(1100, 720, pixels) {
        let img = image::DynamicImage::ImageRgba8(buf);
        let mut cursor = std::io::Cursor::new(Vec::new());
        if img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() {
            let _ = std::fs::write(
                std::env::temp_dir().join("oopylo-test-lyrics.png"),
                cursor.into_inner(),
            );
        }
    }
    // Seek mid-song and capture again: current line at 30pt with
    // sung/upcoming word colors should be visible.
    let _ = app.audio.seek(Duration::from_secs(60));
    std::thread::sleep(Duration::from_millis(800));
    h.settle(&mut app, 0.5);
    let pixels2 = h.pixels();
    if let Some(buf) = image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(1100, 720, pixels2)
    {
        let img = image::DynamicImage::ImageRgba8(buf);
        let mut cursor = std::io::Cursor::new(Vec::new());
        if img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() {
            let _ = std::fs::write(
                std::env::temp_dir().join("oopylo-test-lyrics2.png"),
                cursor.into_inner(),
            );
        }
    }
    let _ = std::fs::remove_file(&app.library_path);
}

#[test]
fn headless_ellipsis_remove_and_undo() {
    fn click(h: &mut Headless, app: &mut OopyloApp, x: f32, y: f32) {
        h.step(app, 1.0 / 60.0, &[Event::PointerMoved(vec2(x, y))]);
        h.step(app, 1.0 / 60.0, &[Event::PointerDown]);
        h.step(app, 1.0 / 60.0, &[Event::PointerUp]);
    }
    let mut app = OopyloApp::with_paths(
        std::env::temp_dir().join(format!("oopylo-test-undo-lib-{}.json", std::process::id())),
        std::env::temp_dir().join(format!("oopylo-test-undo-set-{}.json", std::process::id())),
    );
    app.library = Library::default();
    app.library_path =
        std::env::temp_dir().join(format!("oopylo-test-undo-{}.json", std::process::id()));
    app.settings.system.remember_page = false;
    app.settings.playback.resume_last_song = false;
    app.library.queue = ["a", "b", "c"]
        .iter()
        .map(|id| TrackItem {
            video_id: id.to_string(),
            title: format!("Track {id}"),
            artist: "Queue Tester".to_string(),
            album: None,
            album_id: None,
            artist_id: None,
            duration: Some("3:00".to_string()),
            duration_secs: Some(180),
            artwork: None,
        })
        .collect();
    app.queue_pos = None;
    app.folder = F_QUEUE;
    let mut h = Headless::new(1100, 720, 1.0).expect("headless GPU context");
    app.setup(&mut h.ctx);
    h.settle(&mut app, 0.5);
    // Hover the first Up next row, then click its ellipsis button.
    h.step(
        &mut app,
        1.0 / 60.0,
        &[Event::PointerMoved(vec2(400.0, 140.0))],
    );
    h.settle(&mut app, 0.4);
    click(&mut h, &mut app, 1078.0, 140.0);
    h.settle(&mut app, 0.8);
    {
        let pixels = h.pixels();
        if let Some(buf) =
            image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(1100, 720, pixels)
        {
            let img = image::DynamicImage::ImageRgba8(buf);
            let mut cursor = std::io::Cursor::new(Vec::new());
            if img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() {
                let _ = std::fs::write(
                    std::env::temp_dir().join("oopylo-test-menu.png"),
                    cursor.into_inner(),
                );
            }
        }
    }
    // Menu "Remove from queue" item (below the ellipsis anchor).
    click(&mut h, &mut app, 960.0, 258.0);
    h.settle(&mut app, 0.6);
    assert_eq!(
        app.library.queue.len(),
        2,
        "ellipsis Remove should shrink queue"
    );
    assert!(app.undo.is_some(), "remove should offer undo");
    // Undo banner button (bar sits above the taller player).
    click(&mut h, &mut app, 912.0, 526.0);
    h.settle(&mut app, 0.6);
    assert_eq!(app.library.queue.len(), 3, "undo should restore the queue");
    let _ = std::fs::remove_file(&app.library_path);
}

/// Tier B1: Tab focuses the page's track list, arrows/Home/End move the
/// focus ring, Esc leaves. No network: the rows are never activated.
#[test]
fn headless_keyboard_list_navigation() {
    let mut app = OopyloApp::with_paths(
        std::env::temp_dir().join(format!("oopylo-test-kb-lib-{}.json", std::process::id())),
        std::env::temp_dir().join(format!("oopylo-test-kb-set-{}.json", std::process::id())),
    );
    app.library = Library::default();
    app.settings.system.remember_page = false;
    app.settings.playback.resume_last_song = false;
    let mk = |id: &str| TrackItem {
        video_id: id.to_string(),
        title: format!("Song {id}"),
        artist: "Keyboard Tester".to_string(),
        album: None,
        album_id: None,
        artist_id: None,
        duration: Some("3:00".to_string()),
        duration_secs: Some(180),
        artwork: None,
    };
    app.library.favorites = vec![mk("one"), mk("two"), mk("three")];
    app.folder = F_FAVORITES;
    let mut h = Headless::new(1100, 720, 1.0).expect("headless GPU context");
    app.setup(&mut h.ctx);
    h.settle(&mut app, 0.5);
    let key = |h: &mut Headless, app: &mut OopyloApp, k: rust_glass::input::Key| {
        h.step(app, 1.0 / 60.0, &[Event::Key(k)]);
    };
    use rust_glass::input::Key;
    assert_eq!(app.list_focus, None, "no focus before an arrow key");
    key(&mut h, &mut app, Key::Down);
    assert_eq!(app.list_focus, Some(0), "Down focuses the first row");
    key(&mut h, &mut app, Key::Down);
    assert_eq!(app.list_focus, Some(1));
    key(&mut h, &mut app, Key::Down);
    key(&mut h, &mut app, Key::Down);
    assert_eq!(app.list_focus, Some(2), "clamped at the last row");
    key(&mut h, &mut app, Key::Up);
    assert_eq!(app.list_focus, Some(1));
    key(&mut h, &mut app, Key::Home);
    assert_eq!(app.list_focus, Some(0));
    key(&mut h, &mut app, Key::End);
    assert_eq!(app.list_focus, Some(2));
    h.settle(&mut app, 0.2);
    let px = h.pixels();
    save_png(&px, 1100, 720, "oopylo-test-focus-ring.png");
    key(&mut h, &mut app, Key::Escape);
    assert_eq!(app.list_focus, None, "Esc leaves the list");
    // Up from nothing focuses the last row (mirror of Down).
    key(&mut h, &mut app, Key::Up);
    assert_eq!(app.list_focus, Some(2));
    key(&mut h, &mut app, Key::Escape);
    assert_eq!(app.list_focus, None);
    // Queue rows are navigable too (the accessibility audit asked for
    // focus rings beyond the main list pages).
    app.library.queue = vec![mk("q1"), mk("q2"), mk("q3")];
    app.folder = F_QUEUE;
    h.settle(&mut app, 0.3);
    key(&mut h, &mut app, Key::Down);
    assert_eq!(app.list_focus, Some(0), "queue rows take keyboard focus");
    key(&mut h, &mut app, Key::End);
    assert_eq!(app.list_focus, Some(2));
    h.settle(&mut app, 0.2);
    save_png(&h.pixels(), 1100, 720, "oopylo-test-queue-focus.png");
    key(&mut h, &mut app, Key::Escape);
    assert_eq!(app.list_focus, None, "Esc leaves the queue list");
    let _ = std::fs::remove_file(&app.library_path);
}

/// Tier A1 live browse flow (real provider thread + network, like
/// headless_row_click_plays_track): Albums/Artists category search ->
/// open page -> loaded tracks -> Esc back. Also proves a bogus album
/// id clears the page spinner instead of loading forever.
#[test]
fn headless_album_artist_browse() {
    let mut app = OopyloApp::with_paths(
        std::env::temp_dir().join(format!(
            "oopylo-test-browse-lib-{}.json",
            std::process::id()
        )),
        std::env::temp_dir().join(format!(
            "oopylo-test-browse-set-{}.json",
            std::process::id()
        )),
    );
    app.library = Library::default();
    app.settings.system.remember_page = false;
    app.settings.playback.resume_last_song = false;
    app.query = "Oasis".to_string();
    let mut h = Headless::new(1100, 720, 1.0).expect("headless GPU context");
    app.setup(&mut h.ctx);
    h.settle(&mut app, 0.5);

    // Albums category search.
    app.search_cat = SearchCat::Albums;
    app.submit_search();
    for _ in 0..300 {
        h.step(&mut app, 1.0 / 60.0, &[]);
        if !app.loading && !app.album_results.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        !app.album_results.is_empty(),
        "Albums search should return results (status: {})",
        app.status
    );
    let album_id = app.album_results[0].browse_id.clone();
    assert!(!album_id.is_empty(), "album result needs a browse id");

    // Open the album page and wait for its tracklist.
    app.open_album_page(&album_id);
    assert_eq!(app.folder, F_ALBUM);
    assert_eq!(app.browse_from, F_SEARCH);
    for _ in 0..300 {
        h.step(&mut app, 1.0 / 60.0, &[]);
        if app.album_page.as_ref().map(|p| !p.loading).unwrap_or(false) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        app.album_page.as_ref().map(|p| !p.loading).unwrap_or(false),
        "album page should finish loading (status: {})",
        app.status
    );
    let page = app.album_page.as_ref().unwrap();
    assert!(!page.title.is_empty(), "album page should carry a title");
    assert!(
        !page.tracks.is_empty(),
        "album page should carry tracks (title: {})",
        page.title
    );
    h.settle(&mut app, 0.5);
    let px = h.pixels();
    save_png(&px, 1100, 720, "oopylo-test-album.png");

    // Esc returns to Search and drops the browse page.
    h.step(
        &mut app,
        1.0 / 60.0,
        &[Event::Key(rust_glass::input::Key::Escape)],
    );
    h.settle(&mut app, 0.3);
    assert_eq!(app.folder, F_SEARCH, "Esc should leave the album page");
    assert!(app.album_page.is_none(), "Esc should drop the album page");

    // Artists category search + page.
    app.search_cat = SearchCat::Artists;
    app.submit_search();
    for _ in 0..300 {
        h.step(&mut app, 1.0 / 60.0, &[]);
        if !app.loading && !app.artist_results.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        !app.artist_results.is_empty(),
        "Artists search should return results (status: {})",
        app.status
    );
    let artist_id = app.artist_results[0].browse_id.clone();
    assert!(!artist_id.is_empty(), "artist result needs a browse id");
    app.open_artist_page(&artist_id);
    assert_eq!(app.folder, F_ARTIST);
    for _ in 0..300 {
        h.step(&mut app, 1.0 / 60.0, &[]);
        if app
            .artist_page
            .as_ref()
            .map(|p| !p.loading)
            .unwrap_or(false)
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        app.artist_page
            .as_ref()
            .map(|p| !p.loading)
            .unwrap_or(false),
        "artist page should finish loading (status: {})",
        app.status
    );
    let page = app.artist_page.as_ref().unwrap();
    assert!(!page.name.is_empty(), "artist page should carry a name");
    assert!(
        !page.top.is_empty(),
        "artist page should carry top songs (name: {})",
        page.name
    );
    h.settle(&mut app, 0.5);
    let px = h.pixels();
    save_png(&px, 1100, 720, "oopylo-test-artist.png");
    h.step(
        &mut app,
        1.0 / 60.0,
        &[Event::Key(rust_glass::input::Key::Escape)],
    );
    h.settle(&mut app, 0.3);
    assert_eq!(app.folder, F_SEARCH, "Esc should leave the artist page");
    assert!(app.artist_page.is_none(), "Esc should drop the artist page");

    // Bogus album id: the load must terminate (error/empty state),
    // never spin forever.
    app.open_album_page("MPREb_invalid0invalid0xx");
    for _ in 0..300 {
        h.step(&mut app, 1.0 / 60.0, &[]);
        if app.album_page.as_ref().map(|p| !p.loading).unwrap_or(true) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        app.album_page.as_ref().map(|p| !p.loading).unwrap_or(true),
        "bogus album load should clear loading (status: {})",
        app.status
    );
    let _ = std::fs::remove_file(&app.library_path);
}

/// Tier A2 live UI roundtrip: the playlist page ... menu -> "Export
/// .m3u8" writes the file into the downloads dir; import_library (the
/// Settings "Import library" button action) merges it back into the
/// same-name playlist and creates it when absent.
#[test]
fn headless_m3u8_export_import_roundtrip() {
    fn click(h: &mut Headless, app: &mut OopyloApp, x: f32, y: f32) {
        h.step(app, 1.0 / 60.0, &[Event::PointerMoved(vec2(x, y))]);
        h.step(app, 1.0 / 60.0, &[Event::PointerDown]);
        h.step(app, 1.0 / 60.0, &[Event::PointerUp]);
    }
    let dir = std::env::temp_dir().join(format!("oopylo-test-m3u-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let lib_path = dir.join("library.json");
    let set_path = dir.join("settings.json");
    let mut app = OopyloApp::with_paths(lib_path.clone(), set_path);
    app.library = Library::default();
    app.library_path = lib_path;
    app.downloads_dir = dir.clone();
    app.settings.system.remember_page = false;
    app.settings.playback.resume_last_song = false;
    let mk = |id: &str, title: &str, artist: &str, secs: Option<u32>| TrackItem {
        video_id: id.to_string(),
        title: title.to_string(),
        artist: artist.to_string(),
        album: None,
        album_id: None,
        artist_id: None,
        duration: None,
        duration_secs: secs,
        artwork: None,
    };
    app.library.playlists = vec![crate::library::Playlist {
        name: "Roadtrip".to_string(),
        tracks: vec![
            mk("abc123", "Song One", "Artist A", Some(180)),
            mk("def456", "No Duration", "Artist B", None),
        ],
    }];
    app.folder = F_PLAYLIST_BASE;
    let mut h = Headless::new(1100, 720, 1.0).expect("headless GPU context");
    app.setup(&mut h.ctx);
    h.settle(&mut app, 0.5);
    // Playlist page header: ... menu button at the top-right of the page.
    click(&mut h, &mut app, 1064.0, 24.0);
    h.settle(&mut app, 0.6);
    // Popup items: Download all / Remove all downloads / Export .m3u8.
    click(&mut h, &mut app, 968.0, 112.0);
    h.settle(&mut app, 0.4);
    let exported = dir.join("Roadtrip.m3u8");
    assert!(
        exported.exists(),
        "Export .m3u8 should write {} (status: {})",
        exported.display(),
        app.status
    );
    let text = std::fs::read_to_string(&exported).unwrap();
    assert!(text.starts_with("#EXTM3U\n#PLAYLIST:Roadtrip\n"));
    assert!(text.contains("watch?v=abc123") && text.contains("watch?v=def456"));

    // Import merges into the same-name playlist (tracks were emptied).
    app.library.playlists[0].tracks.clear();
    app.import_path_edit = exported.to_string_lossy().to_string();
    let msg = app.import_library().expect("import should succeed");
    assert!(
        msg.contains("Roadtrip") && msg.contains("2 tracks"),
        "unexpected import message: {msg}"
    );
    assert_eq!(app.library.playlists.len(), 1);
    assert_eq!(app.library.playlists[0].tracks.len(), 2);
    assert_eq!(app.library.playlists[0].tracks[0].video_id, "abc123");
    assert_eq!(app.library.playlists[0].tracks[0].title, "Song One");
    assert_eq!(app.library.playlists[0].tracks[0].artist, "Artist A");
    assert_eq!(app.library.playlists[0].tracks[0].duration_secs, Some(180));
    assert_eq!(app.library.playlists[0].tracks[1].video_id, "def456");
    assert_eq!(app.library.playlists[0].tracks[1].duration_secs, None);

    // Re-importing the same file does not duplicate tracks.
    let _ = app.import_library().expect("second import");
    assert_eq!(app.library.playlists[0].tracks.len(), 2);

    // With no playlist of that name, import creates it.
    app.library.playlists.clear();
    let msg = app.import_library().expect("import should create playlist");
    assert!(msg.contains("Roadtrip"), "unexpected message: {msg}");
    assert_eq!(app.library.playlists.len(), 1);
    assert_eq!(app.library.playlists[0].name, "Roadtrip");
    assert_eq!(app.library.playlists[0].tracks.len(), 2);

    let _ = std::fs::remove_dir_all(&dir);
}

fn sweep_track(id: &str, title: &str) -> TrackItem {
    TrackItem {
        video_id: id.to_string(),
        title: title.to_string(),
        artist: "Sweep Artist".to_string(),
        album: Some("Sweep Album".to_string()),
        album_id: None,
        artist_id: None,
        duration: Some("3:20".to_string()),
        duration_secs: Some(200),
        artwork: None,
    }
}

fn save_png(pixels: &[u8], w: u32, h: u32, name: &str) {
    if let Some(buf) =
        image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(w, h, pixels.to_vec())
    {
        let img = image::DynamicImage::ImageRgba8(buf);
        let mut cursor = std::io::Cursor::new(Vec::new());
        if img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() {
            let _ = std::fs::write(std::env::temp_dir().join(name), cursor.into_inner());
        }
    }
}

/// Render every page at the minimum window size in both themes and save
/// screenshots for inspection. Proves nothing panics or clips to black
/// at 900x560; the images are the visual evidence.
#[test]
fn headless_screen_sweep() {
    use crate::settings::ThemeMode;
    let lib = std::env::temp_dir().join(format!("oopylo-sweep-lib-{}.json", std::process::id()));
    let set = std::env::temp_dir().join(format!("oopylo-sweep-set-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&lib);
    let _ = std::fs::remove_file(&set);
    let mut app = OopyloApp::with_paths(lib.clone(), set.clone());
    app.library = Library::default();
    app.settings.system.remember_page = false;
    app.settings.playback.resume_last_song = false;
    app.results = vec![sweep_track("a", "Alpha"), sweep_track("b", "Beta")];
    app.library.queue = vec![
        sweep_track("a", "Alpha"),
        sweep_track("b", "Beta"),
        sweep_track("c", "Gamma"),
        sweep_track("d", "Delta"),
    ];
    app.library.favorites = vec![sweep_track("a", "Alpha")];
    app.library.history = vec![crate::library::HistoryEntry {
        track: sweep_track("a", "Alpha"),
        played_at: 1_700_000_000,
    }];
    app.library.playlists = vec![crate::library::Playlist {
        name: "Road trip".to_string(),
        tracks: Vec::new(),
    }];
    app.current_track = Some(sweep_track("a", "Alpha"));
    app.queue_pos = Some(0);
    app.lyrics_data = Some(std::rc::Rc::new(LyricsData::Timed(
        (0..40)
            .map(|i| crate::track::LyricLine {
                start: i as f64 * 5.0,
                text: format!("Line {i} of a long song with words that vary in length"),
                words: Vec::new(),
                ..Default::default()
            })
            .collect(),
    )));
    app.lyrics_for_id = Some("a".to_string());
    app.seek_secs = 42.0;
    // Pretend we are 100 s into the song so the active line is mid-list
    // (audio position is 0 in tests; the offset stands in for it).
    app.library.lyrics_offset = 100.0;
    let mut h = Headless::new(900, 560, 1.0).expect("headless GPU context");
    app.setup(&mut h.ctx);
    // A synthetic artwork so the blurred backdrop path is exercised
    // (the sweep used to run with no images at all).
    {
        let n = 64u32;
        let mut rgba = Vec::with_capacity((n * n * 4) as usize);
        for y in 0..n {
            for x in 0..n {
                rgba.extend_from_slice(&[(x * 4) as u8, (y * 4) as u8, 160, 255]);
            }
        }
        let img = h.ctx.add_image(n, n, rgba);
        app.artwork.insert("a".to_string(), img);
    }
    let pages: &[(&str, usize)] = &[
        ("home", F_HOME),
        ("search", F_SEARCH),
        ("queue", F_QUEUE),
        ("lyrics", F_LYRICS),
        ("nowplaying", F_NOWPLAYING),
        ("favorites", F_FAVORITES),
        ("history", F_HISTORY),
        ("downloads", F_DOWNLOADS),
        ("settings", F_SETTINGS),
        ("playlist", F_PLAYLIST_BASE),
    ];
    for (mode_name, mode) in [("light", ThemeMode::Light), ("dark", ThemeMode::Dark)] {
        app.settings.appearance.theme = mode;
        for (name, folder) in pages {
            app.folder = *folder;
            h.settle(&mut app, 0.35);
            if *name == "home" {
                // Focus ring capture: set after the page change (which
                // clears focus) so the keyboard affordance actually paints.
                app.home_focus = Some(1);
                h.settle(&mut app, 0.1);
            }
            let pixels = h.pixels();
            assert!(
                pixels.iter().any(|&b| b != 0),
                "{mode_name}/{name}: frame is entirely black"
            );
            save_png(
                &pixels,
                900,
                560,
                &format!("oopylo-sweep-{mode_name}-{name}.png"),
            );
        }
    }
    app.settings.appearance.theme = ThemeMode::Light;
    // Every Settings tab is captured (5-tab layout, grouped cards).
    app.folder = F_SETTINGS;
    for tab in 0..crate::settings_page::SETTINGS_TABS.len() {
        app.settings_tab = tab;
        h.settle(&mut app, 0.25);
        save_png(
            &h.pixels(),
            900,
            560,
            &format!("oopylo-sweep-light-settings-tab{tab}.png"),
        );
    }
    app.settings_tab = 0;
    // Live search: local matches shown immediately while remote loads.
    app.folder = F_SEARCH;
    app.query = "Alpha".to_string();
    app.local_matches = app.library.local_matches("Alpha");
    app.search_loading = true;
    h.settle(&mut app, 0.25);
    save_png(&h.pixels(), 900, 560, "oopylo-sweep-light-search-live.png");
    app.query.clear();
    app.search_loading = false;
    app.local_matches.clear();
    // Lyrics special cases: centered alignment and immersive mode.
    app.folder = F_LYRICS;
    app.settings.lyrics.align = crate::settings::LyricsAlign::Center;
    h.settle(&mut app, 0.35);
    save_png(
        &h.pixels(),
        900,
        560,
        "oopylo-sweep-light-lyrics-center.png",
    );
    // Wide layout: the artwork column should sit centered in its
    // column, not pinned to the top.
    let mut h2 = Headless::new(1400, 800, 1.0).expect("headless GPU context");
    app.setup(&mut h2.ctx);
    // Home at the wide size: quick tiles go 3 columns, shelves show more
    // cards. Captured before returning to Lyrics.
    app.folder = F_HOME;
    h2.settle(&mut app, 0.6);
    save_png(&h2.pixels(), 1400, 800, "oopylo-sweep-light-home-wide.png");
    app.folder = F_SETTINGS;
    h2.settle(&mut app, 0.6);
    save_png(
        &h2.pixels(),
        1400,
        800,
        "oopylo-sweep-light-settings-wide.png",
    );
    app.folder = F_LYRICS;
    h2.settle(&mut app, 0.6);
    save_png(
        &h2.pixels(),
        1400,
        800,
        "oopylo-sweep-light-lyrics-wide.png",
    );
    // Immersive wide: the hidden player's controls should appear under
    // the artwork.
    app.lyrics_immersive = true;
    h2.settle(&mut app, 0.9);
    save_png(
        &h2.pixels(),
        1400,
        800,
        "oopylo-sweep-light-lyrics-wide-immersive.png",
    );
    // Queue drawer open under the controls.
    app.lyrics_queue_open = true;
    h2.settle(&mut app, 0.9);
    save_png(
        &h2.pixels(),
        1400,
        800,
        "oopylo-sweep-light-lyrics-wide-queue.png",
    );
    // Drag the first Up next row down past the second one; the queue
    // order must change (handle rects from the layout: 30px rows).
    let before = app.library.queue[1].video_id.clone();
    h2.step(
        &mut app,
        1.0 / 60.0,
        &[Event::PointerMoved(vec2(39.0, 686.0))],
    );
    h2.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
    for dy in (10..=60).step_by(10) {
        h2.step(
            &mut app,
            1.0 / 60.0,
            &[Event::PointerMoved(vec2(39.0, 686.0 + dy as f32))],
        );
    }
    h2.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
    h2.settle(&mut app, 0.5);
    assert_ne!(
        app.library.queue[1].video_id, before,
        "drawer drag should reorder the queue"
    );
    // The same helper the right-click menu uses keeps `queue_pos` on the
    // same track after a move.
    let current = app.library.queue[0].video_id.clone();
    app.queue_move(0, 2);
    assert_eq!(app.library.queue[2].video_id, current);
    assert_eq!(app.queue_pos, Some(2), "queue_pos follows the moved track");
    app.lyrics_queue_open = false;
    app.lyrics_immersive = false;
    h2.settle(&mut app, 0.5);
    app.lyrics_immersive = true;
    h.settle(&mut app, 0.9);
    save_png(
        &h.pixels(),
        900,
        560,
        "oopylo-sweep-light-lyrics-immersive.png",
    );
    app.lyrics_immersive = false;
    app.settings.lyrics.align = crate::settings::LyricsAlign::Left;
    // Mid-collapse: sidebar content should morph with the panel, not
    // vanish at the end. Restore the sidebar first (the immersive shot
    // left it collapsed), settle it open, then capture partway through
    // the closing spring.
    app.sidebar_open = true;
    h.settle(&mut app, 1.2);
    app.folder = F_HOME;
    h.settle(&mut app, 0.5);
    app.sidebar_open = false;
    for _ in 0..15 {
        h.step(&mut app, 1.0 / 60.0, &[]);
    }
    save_png(&h.pixels(), 900, 560, "oopylo-sweep-light-sidebar-mid.png");
    app.sidebar_open = true;
    h.settle(&mut app, 0.8);
    // Drag the sidebar's right edge to resize it (persisted width).
    h.step(
        &mut app,
        1.0 / 60.0,
        &[Event::PointerMoved(vec2(190.0, 300.0))],
    );
    h.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
    for dx in (20..=70).step_by(10) {
        h.step(
            &mut app,
            1.0 / 60.0,
            &[Event::PointerMoved(vec2(190.0 + dx as f32, 300.0))],
        );
    }
    h.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
    h.settle(&mut app, 0.5);
    assert_eq!(
        app.settings.appearance.sidebar_width,
        Some(252.0),
        "dragging the sidebar edge should set and persist its width"
    );
    // Double-click resets to automatic and must survive the drag.
    for _ in 0..2 {
        h.step(
            &mut app,
            1.0 / 60.0,
            &[Event::PointerMoved(vec2(262.0, 300.0))],
        );
        h.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
        h.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
    }
    h.settle(&mut app, 0.5);
    assert_eq!(
        app.settings.appearance.sidebar_width, None,
        "double-click resets the sidebar width"
    );
    // Pulling below the full width snaps to the compact rail...
    h.step(
        &mut app,
        1.0 / 60.0,
        &[Event::PointerMoved(vec2(191.0, 300.0))],
    );
    h.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
    h.step(
        &mut app,
        1.0 / 60.0,
        &[Event::PointerMoved(vec2(108.0, 300.0))],
    );
    h.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
    h.settle(&mut app, 0.5);
    assert_eq!(
        app.settings.appearance.sidebar_width,
        Some(RAIL_W),
        "compact drag lands on the icon rail"
    );
    // Settled rail keeps the full-width horizontal player.
    h.settle(&mut app, 0.8);
    assert!(app.compact_player, "settled compact rail state is active");
    let bar = app.last_player_rect.expect("horizontal player drawn");
    assert!((bar.min.x - 8.0).abs() < 0.01);
    assert!((bar.width() - 884.0).abs() < 0.01);
    save_png(
        &h.pixels(),
        900,
        560,
        "oopylo-sweep-light-compact-sidebar-player.png",
    );
    // ...and pulling further hides it entirely.
    h.step(
        &mut app,
        1.0 / 60.0,
        &[Event::PointerMoved(vec2(83.0, 300.0))],
    );
    h.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
    h.step(
        &mut app,
        1.0 / 60.0,
        &[Event::PointerMoved(vec2(30.0, 300.0))],
    );
    h.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
    h.settle(&mut app, 0.5);
    assert!(
        !app.sidebar_open,
        "dragging past the rail hides the sidebar"
    );
    let _ = std::fs::remove_file(&lib);
    let _ = std::fs::remove_file(&set);
}

/// Player geometry invariants: the centered transport overlay keeps
/// Play dead-center, the sleep badge never reaches transport or
/// title, the content fade stays out of the sidebar, and the Retry
/// row always lands inside the (expanded) bar.
#[test]
fn headless_player_geometry_invariants() {
    let lib =
        std::env::temp_dir().join(format!("oopylo-test-geom-lib-{}.json", std::process::id()));
    let set =
        std::env::temp_dir().join(format!("oopylo-test-geom-set-{}.json", std::process::id()));
    let mut app = OopyloApp::with_paths(lib.clone(), set.clone());
    app.library = Library::default();
    app.settings.system.remember_page = false;
    app.settings.playback.resume_last_song = false;
    let mk = |id: &str| TrackItem {
        video_id: id.to_string(),
        title: "Alpha".to_string(),
        artist: "Sweep Artist".to_string(),
        album: None,
        album_id: None,
        artist_id: None,
        duration: Some("3:20".to_string()),
        duration_secs: Some(200),
        artwork: None,
    };
    app.library.queue = vec![mk("a"), mk("b")];
    app.current_track = Some(mk("a"));
    app.queue_pos = Some(0);
    app.seek_secs = 42.0;
    app.sleep_at = Some(900.0);
    app.folder = F_HOME;
    let mut h = Headless::new(1400, 800, 1.0).expect("headless GPU context");
    app.setup(&mut h.ctx);
    h.settle(&mut app, 0.8);
    let bar = app.last_player_rect.expect("bar drawn");
    let play = app.last_play_rect.expect("play drawn");
    let sleep = app.last_sleep_rect.expect("sleep badge drawn");
    let title = app.last_title_rect.expect("title stack drawn");
    // The bar spans the window at the full sidebar width.
    let side = app.last_side_rect.expect("sidebar drawn");
    assert!(
        (bar.width() - 1384.0).abs() < 0.01,
        "bar width {} != full window width",
        bar.width()
    );
    assert!(
        (bar.min.x - 8.0).abs() < 0.01,
        "bar should start at the window margin"
    );
    assert!(!bar.intersects(&side), "bar overlaps sidebar");
    let off = (play.center().x - bar.center().x).abs();
    assert!(off <= 2.0, "play center off by {off}pt");
    assert!(!sleep.intersects(&play), "sleep badge overlaps transport");
    assert!(!sleep.intersects(&title), "sleep badge overlaps title");
    let fade = app.last_fade_rect.expect("fade drawn");
    assert!(
        fade.min.x >= side.max.x,
        "fade starts at {} inside sidebar ending {}",
        fade.min.x,
        side.max.x
    );

    // Retry: the bar grows and the Retry button stays inside it.
    app.failed_track = app.current_track.clone();
    h.settle(&mut app, 1.5);
    let bar = app.last_player_rect.expect("bar drawn");
    let retry = app.last_retry_rect.expect("retry drawn");
    assert!(
        bar.height() >= 165.0,
        "expanded bar height {}",
        bar.height()
    );
    assert!(
        retry.max.y <= bar.max.y + 0.01,
        "retry at {} below bar bottom {}",
        retry.max.y,
        bar.max.y
    );
    let _ = std::fs::remove_file(&lib);
    let _ = std::fs::remove_file(&set);
}

/// Row-menu flows not covered by the remove/undo test: "Open album" and
/// "Open artist" navigate to the browse pages, and "Other versions"
/// opens the sibling picker whose choice persists as an override.
/// Menu geometry mirrors `headless_ellipsis_remove_and_undo` (Remove
/// item center y=258; each following item ~38pt lower); screenshots are
/// saved to %TEMP% for recalibration if layout drifts.
#[test]
fn headless_row_menu_browse_and_sibling() {
    fn click(h: &mut Headless, app: &mut OopyloApp, x: f32, y: f32) {
        h.step(app, 1.0 / 60.0, &[Event::PointerMoved(vec2(x, y))]);
        h.step(app, 1.0 / 60.0, &[Event::PointerDown]);
        h.step(app, 1.0 / 60.0, &[Event::PointerUp]);
    }
    fn save_shot(h: &Headless, name: &str) {
        let pixels = h.pixels();
        if let Some(buf) =
            image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(1100, 720, pixels)
        {
            let img = image::DynamicImage::ImageRgba8(buf);
            let mut cursor = std::io::Cursor::new(Vec::new());
            if img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() {
                let _ = std::fs::write(std::env::temp_dir().join(name), cursor.into_inner());
            }
        }
    }
    let mut app = OopyloApp::with_paths(
        std::env::temp_dir().join(format!("oopylo-test-menu-lib-{}.json", std::process::id())),
        std::env::temp_dir().join(format!("oopylo-test-menu-set-{}.json", std::process::id())),
    );
    app.library = Library::default();
    app.settings.system.remember_page = false;
    app.settings.playback.resume_last_song = false;
    let mk = |id: &str, title: &str| TrackItem {
        video_id: id.to_string(),
        title: title.to_string(),
        artist: "Menu Tester".to_string(),
        album: None,
        album_id: Some("album123".to_string()),
        artist_id: Some("artist456".to_string()),
        duration: Some("3:00".to_string()),
        duration_secs: Some(180),
        artwork: None,
    };
    app.library.queue = vec![mk("a", "Track a"), mk("b", "Track b")];
    // Same song as "a" under a different upload id: the sibling candidate.
    app.library.favorites = vec![mk("a2", "Track a")];
    app.queue_pos = None;
    app.folder = F_QUEUE;
    let mut h = Headless::new(1100, 720, 1.0).expect("headless GPU context");
    app.setup(&mut h.ctx);
    h.settle(&mut app, 0.5);
    // Hover the first row and open its ellipsis menu.
    let open_menu = |h: &mut Headless, app: &mut OopyloApp| {
        h.step(app, 1.0 / 60.0, &[Event::PointerMoved(vec2(400.0, 140.0))]);
        h.settle(app, 0.4);
        click(h, app, 1078.0, 140.0);
        h.settle(app, 0.8);
    };

    // Open album (menu item below "Other versions").
    open_menu(&mut h, &mut app);
    save_shot(&h, "oopylo-test-menu-open.png");
    click(&mut h, &mut app, 960.0, 334.0);
    h.settle(&mut app, 0.6);
    assert_eq!(app.folder, F_ALBUM, "Open album should open the album page");

    // Open artist.
    app.folder = F_QUEUE;
    open_menu(&mut h, &mut app);
    click(&mut h, &mut app, 960.0, 372.0);
    h.settle(&mut app, 0.6);
    assert_eq!(
        app.folder, F_ARTIST,
        "Open artist should open the artist page"
    );

    // Other versions: modal candidate becomes the persisted override.
    app.folder = F_QUEUE;
    open_menu(&mut h, &mut app);
    click(&mut h, &mut app, 960.0, 296.0);
    h.settle(&mut app, 0.8);
    save_shot(&h, "oopylo-test-sibling.png");
    assert!(
        app.sibling_target.is_some(),
        "Other versions should open the picker"
    );
    assert_eq!(app.sibling_picks.len(), 1, "one sibling candidate expected");
    // Candidate button in the centered 560pt modal (left-aligned pill;
    // center measured from oopylo-test-sibling.png).
    click(&mut h, &mut app, 375.0, 374.0);
    h.settle(&mut app, 0.6);
    assert!(
        app.library
            .overrides
            .iter()
            .any(|o| o.from_id == "a" && o.to.video_id == "a2"),
        "choosing a sibling should persist an override for a -> a2 (got {:?})",
        app.library.overrides
    );
    assert!(
        app.sibling_target.is_none(),
        "picker should close after choosing"
    );
    let _ = std::fs::remove_file(&app.library_path);
}

/// Deleting a playlist is undoable: the entry comes back at its original
/// index with the same name, order and tracks.
#[test]
fn playlist_delete_is_undoable() {
    let lib =
        std::env::temp_dir().join(format!("oopylo-test-pdel-lib-{}.json", std::process::id()));
    let set =
        std::env::temp_dir().join(format!("oopylo-test-pdel-set-{}.json", std::process::id()));
    let mut app = OopyloApp::with_paths(lib.clone(), set.clone());
    fn mk_pl(name: &str, ids: &[&str]) -> crate::library::Playlist {
        crate::library::Playlist {
            name: name.to_string(),
            tracks: ids
                .iter()
                .map(|id| TrackItem {
                    video_id: id.to_string(),
                    title: format!("Song {id}"),
                    artist: "Undo Tester".to_string(),
                    album: None,
                    album_id: None,
                    artist_id: None,
                    duration: None,
                    duration_secs: Some(180),
                    artwork: None,
                })
                .collect(),
        }
    }
    app.library.playlists = vec![
        mk_pl("First", &["a"]),
        mk_pl("Middle", &["b", "c"]),
        mk_pl("Last", &["d"]),
    ];
    let before = app.library.playlists.clone();
    app.delete_playlist(1, 0.0);
    assert_eq!(app.library.playlists.len(), 2);
    assert!(app.undo.is_some(), "delete should offer undo");
    app.apply_undo();
    assert_eq!(app.library.playlists.len(), 3);
    assert_eq!(app.library.playlists[1].name, "Middle");
    assert_eq!(
        app.library
            .playlists
            .iter()
            .map(|p| p.name.clone())
            .collect::<Vec<_>>(),
        before.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
        "same order"
    );
    assert_eq!(
        app.library.playlists[1]
            .tracks
            .iter()
            .map(|t| t.video_id.clone())
            .collect::<Vec<_>>(),
        vec!["b", "c"],
        "same tracks"
    );
    let _ = std::fs::remove_file(&lib);
    let _ = std::fs::remove_file(&set);
}

/// Enter only searches while the search field is focused, and Esc steps
/// back through navigation instead of jumping to Search.
#[test]
fn enter_and_esc_respect_focus_and_history() {
    use rust_glass::input::Key;
    let lib =
        std::env::temp_dir().join(format!("oopylo-test-keys-lib-{}.json", std::process::id()));
    let set =
        std::env::temp_dir().join(format!("oopylo-test-keys-set-{}.json", std::process::id()));
    let mut app = OopyloApp::with_paths(lib.clone(), set.clone());
    app.library = Library::default();
    app.settings.system.remember_page = false;
    app.settings.playback.resume_last_song = false;
    app.query = "leftover text".to_string();
    app.folder = F_HOME;
    let mut h = Headless::new(1100, 720, 1.0).expect("headless GPU context");
    app.setup(&mut h.ctx);
    h.settle(&mut app, 0.5);
    // No search focus: Enter must not jump to Search.
    h.step(&mut app, 1.0 / 60.0, &[Event::Key(Key::Enter)]);
    h.settle(&mut app, 0.3);
    assert_eq!(app.folder, F_HOME, "Enter without search focus");
    // Navigate Home -> Queue, then Esc returns to Home (not Search).
    app.folder = F_QUEUE;
    h.settle(&mut app, 0.3);
    h.step(&mut app, 1.0 / 60.0, &[Event::Key(Key::Escape)]);
    h.settle(&mut app, 0.3);
    assert_eq!(app.folder, F_HOME, "Esc steps back one page");
    // With no history left, Esc does nothing (does not go to Search).
    app.back_stack.clear();
    h.step(&mut app, 1.0 / 60.0, &[Event::Key(Key::Escape)]);
    h.settle(&mut app, 0.3);
    assert_eq!(app.folder, F_HOME, "Esc with empty history is a no-op");
    let _ = std::fs::remove_file(&lib);
    let _ = std::fs::remove_file(&set);
}

/// Truncation is by measured width, not char count: CJK titles stay inside
/// the column (a char-count guess at ~6pt/char overflows ~2x for CJK).
#[test]
fn headless_truncation_fits_cjk_titles() {
    let mut h = Headless::new(200, 200, 1.0).expect("headless GPU context");
    let style = TextStyle::new(crate::theme::TYPE_13);
    let samples = [
        "日本語のとても長い曲名です",
        "这是一首非常长的中文歌曲名字",
        "아주 긴 한국어 노래 제목입니다",
    ];
    region(
        &mut h.ctx,
        "cjk",
        Rect::from_min_size(vec2(0.0, 0.0), vec2(200.0, 200.0)),
        |ui| {
            for s in samples {
                let max_w = 60.0;
                let fitted = crate::rows::fit_text(ui, s, &style, max_w);
                let w = ui.layout_text(&fitted, &style).size.x;
                assert!(
                    w <= max_w + 0.01,
                    "{s}: fitted {fitted:?} is {w}pt, over {max_w}pt"
                );
                assert!(
                    fitted.ends_with('…'),
                    "{s}: expected ellipsis, got {fitted:?}"
                );
                // The old char-count guess (6pt/char) would overflow.
                let guessed = crate::rows::truncate(s, (max_w / 6.0) as usize);
                assert!(
                    ui.layout_text(&guessed, &style).size.x > max_w,
                    "{s}: char-count truncation unexpectedly fits"
                );
            }
        },
    );
}

/// Repeat-all keeps Next enabled on the last queue track, and Next
/// really wraps to index 0 (shuffle off).
#[test]
fn next_wraps_with_repeat_all() {
    let lib =
        std::env::temp_dir().join(format!("oopylo-test-wrap-lib-{}.json", std::process::id()));
    let set =
        std::env::temp_dir().join(format!("oopylo-test-wrap-set-{}.json", std::process::id()));
    let mut app = OopyloApp::with_paths(lib.clone(), set.clone());
    app.library = Library::default();
    app.settings.system.remember_page = false;
    app.settings.playback.resume_last_song = false;
    let mk = |id: &str| TrackItem {
        video_id: id.to_string(),
        title: format!("Track {id}"),
        artist: "Wrap Tester".to_string(),
        album: None,
        album_id: None,
        artist_id: None,
        duration: Some("3:00".to_string()),
        duration_secs: Some(180),
        artwork: None,
    };
    app.library.queue = vec![mk("a"), mk("b")];
    app.current_track = Some(mk("b"));
    app.queue_pos = Some(1);
    app.library.shuffle = false;
    app.library.repeat = false;
    app.library.repeat_all = true;
    assert!(
        app.can_go_next(),
        "repeat-all keeps Next enabled on the last track"
    );
    app.next_track(true);
    assert_eq!(app.queue_pos, Some(0), "Next wraps to the first track");
    // Without repeat-all the last track has nowhere to go.
    app.library.repeat_all = false;
    app.queue_pos = Some(1);
    assert!(!app.can_go_next());
    let _ = std::fs::remove_file(&lib);
    let _ = std::fs::remove_file(&set);
}

/// Lyrics page for a track whose source carried no thumbnail URL: the
/// provider's video-id fallback must still load row + hero art, the
/// scratch subtitle keeps elapsed/total visible beside a long artist,
/// and the scrub tooltip floats above the bar (not on the title).
/// Needs network (real thumbnail fetch), like the browse tests.
#[test]
fn headless_lyrics_art_fallback_and_scrub_tooltip() {
    let lib = std::env::temp_dir().join(format!("oopylo-repro-lib-{}.json", std::process::id()));
    let set = std::env::temp_dir().join(format!("oopylo-repro-set-{}.json", std::process::id()));
    let mut app = OopyloApp::with_paths(lib.clone(), set.clone());
    app.library = Library::default();
    app.settings.system.remember_page = false;
    app.settings.playback.resume_last_song = false;
    let t = TrackItem {
        // A real YouTube id (Luis Fonsi - Despacito): the artwork fallback
        // fetches its canonical thumbnail over the live network.
        video_id: "kJQP7kiw5Fk".to_string(),
        title: "Money Trees (feat. Jay Rock)".to_string(),
        artist: "Kendrick Lamar".to_string(),
        album: Some("good kid, m.A.A.d city".to_string()),
        album_id: None,
        artist_id: None,
        duration: Some("6:26".to_string()),
        duration_secs: Some(386),
        artwork: None,
    };
    app.library.queue = vec![t.clone()];
    app.current_track = Some(t.clone());
    app.queue_pos = Some(0);
    app.seek_secs = 42.0;
    app.transport.state = Transport::Idle;
    app.lyrics_data = Some(std::rc::Rc::new(LyricsData::Timed(
        (0..60)
            .map(|i| crate::track::LyricLine {
                start: i as f64 * 5.0,
                text: "Uh, me and my niggas tryna get it, ya bish (ya bish, ya bish)".to_string(),
                words: Vec::new(),
                ..Default::default()
            })
            .collect(),
    )));
    app.lyrics_for_id = Some(t.video_id.clone());
    app.folder = F_LYRICS;
    app.settings.appearance.theme = crate::settings::ThemeMode::Dark;
    let mut h = Headless::new(1440, 938, 1.0).expect("headless GPU context");
    app.setup(&mut h.ctx);
    h.settle(&mut app, 0.8);
    // Real time for the provider's network fetches (settle is simulated;
    // up to 20s so a slow or rate-limited network under parallel test
    // load does not flake it).
    for _ in 0..200 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        h.step(&mut app, 1.0 / 60.0, &[]);
        if app.artwork.contains_key(&t.video_id) {
            break;
        }
    }
    assert!(
        app.artwork.contains_key(&t.video_id),
        "fallback thumbnail should load for a real video id"
    );
    h.settle(&mut app, 0.8);
    save_png(&h.pixels(), 1440, 938, "oopylo-repro-lyrics-noart.png");
    // Hover the player scrub near its middle.
    h.step(
        &mut app,
        1.0 / 60.0,
        &[Event::PointerMoved(vec2(711.0, 880.0))],
    );
    h.settle(&mut app, 0.5);
    save_png(&h.pixels(), 1440, 938, "oopylo-repro-lyrics-hover.png");
    let _ = std::fs::remove_file(&lib);
    let _ = std::fs::remove_file(&set);
}

/// Visual QA for the Material seek bar suite: every style on the real
/// floating bar (Reconnecting holds `seek_secs` without audio sync and
/// counts as buffering for the wave), the paused-flattened wave, the
/// buffering shimmer, and the Settings seek card in light + dark.
/// Screenshots land in %TEMP% (oopylo-seek-*.png) for inspection.
#[test]
fn headless_seek_bar_styles() {
    let lib =
        std::env::temp_dir().join(format!("oopylo-test-seek-lib-{}.json", std::process::id()));
    let set =
        std::env::temp_dir().join(format!("oopylo-test-seek-set-{}.json", std::process::id()));
    let mut app = OopyloApp::with_paths(lib.clone(), set.clone());
    app.library = Library::default();
    app.settings.system.remember_page = false;
    app.settings.playback.resume_last_song = false;
    let mk = |id: &str| TrackItem {
        video_id: id.to_string(),
        title: "Alpha".to_string(),
        artist: "Sweep Artist".to_string(),
        album: None,
        album_id: None,
        artist_id: None,
        duration: Some("3:20".to_string()),
        duration_secs: Some(200),
        artwork: None,
    };
    app.library.queue = vec![mk("a"), mk("b")];
    app.current_track = Some(mk("a"));
    app.queue_pos = Some(0);
    app.seek_secs = 84.0;
    app.folder = F_HOME;
    // Reconnecting: no audio-position sync overwrites seek_secs, and
    // the wave treats it as active (buffering). Shimmer off for the
    // clean style shots.
    app.transport.state = Transport::Reconnecting;
    app.settings.appearance.seek_bar.buffering_animation = false;
    let mut h = Headless::new(1400, 800, 1.0).expect("headless GPU context");
    app.setup(&mut h.ctx);
    for (name, style) in [
        ("classic", crate::settings::SeekBarStyle::Classic),
        ("m3", crate::settings::SeekBarStyle::M3),
        ("m3wavy", crate::settings::SeekBarStyle::M3Wavy),
        ("m3expressive", crate::settings::SeekBarStyle::M3Expressive),
        ("m3dotted", crate::settings::SeekBarStyle::M3Dotted),
    ] {
        app.settings.appearance.seek_bar.style = style;
        h.settle(&mut app, 0.6);
        let pixels = h.pixels();
        assert!(
            pixels.iter().any(|&b| b != 0),
            "{name}: frame is entirely black"
        );
        save_png(&pixels, 1400, 800, &format!("oopylo-seek-{name}.png"));
    }
    // Paused: the wavy style flattens (Idle keeps seek_secs too).
    app.settings.appearance.seek_bar.style = crate::settings::SeekBarStyle::M3Wavy;
    app.transport.state = Transport::Idle;
    h.settle(&mut app, 0.8);
    save_png(&h.pixels(), 1400, 800, "oopylo-seek-m3wavy-paused.png");
    // Buffering shimmer on.
    app.settings.appearance.seek_bar.style = crate::settings::SeekBarStyle::M3Expressive;
    app.settings.appearance.seek_bar.buffering_animation = true;
    app.transport.state = Transport::Buffering;
    h.settle(&mut app, 0.5);
    save_png(&h.pixels(), 1400, 800, "oopylo-seek-buffering.png");
    // Settings card, light + dark.
    app.folder = F_SETTINGS;
    app.settings_tab = 0;
    app.settings.appearance.theme = crate::settings::ThemeMode::Light;
    h.settle(&mut app, 0.6);
    save_png(&h.pixels(), 1400, 800, "oopylo-seek-settings-light.png");
    app.settings.appearance.theme = crate::settings::ThemeMode::Dark;
    h.settle(&mut app, 0.6);
    save_png(&h.pixels(), 1400, 800, "oopylo-seek-settings-dark.png");
    let _ = std::fs::remove_file(&lib);
    let _ = std::fs::remove_file(&set);
}
