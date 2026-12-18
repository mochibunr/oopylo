use std::io::Cursor;

use innertube_rs::{FormatFilter, FormatType, Innertube, MusicSearchFilter, QualityPreference};

/// Phase 0 Spike C: can a Rust-native InnerTube client do the oopylo v1
/// provider operations anonymously (no account credentials)?
/// Checks: music search (songs/albums/artists/playlists), lyrics,
/// audio-only mp4 stream URL resolution, and a small ranged fetch.
/// Run: cargo run --release   (prints PASS/FAIL per check; lyrics text and
/// stream URLs themselves are never printed)
fn report(ok: bool, label: &str, failures: &mut u32) {
    println!("{} {label}", if ok { "PASS" } else { "FAIL" });
    if !ok {
        *failures += 1;
    }
}

fn host_of(url: &str) -> &str {
    url.split("://")
        .nth(1)
        .unwrap_or("")
        .split('/')
        .next()
        .unwrap_or("")
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut failures = 0u32;

    let yt = match Innertube::new().await {
        Ok(c) => c,
        Err(e) => {
            println!("FAIL Innertube::new (anonymous session bootstrap): {e}");
            std::process::exit(1);
        }
    };
    report(true, "Innertube::new anonymous session", &mut failures);

    let query = "Oasis Wonderwall";
    let songs = yt.search_music(query, Some(MusicSearchFilter::Songs)).await;
    let first = match &songs {
        Ok(r) if !r.songs.is_empty() => {
            let s = &r.songs[0];
            let artists: Vec<&str> = s.artists.iter().map(|a| a.name.as_str()).collect();
            println!(
                "info songs={} first='{} — {}' duration={:?} video_id={}",
                r.songs.len(),
                s.title,
                artists.join(", "),
                s.duration,
                s.video_id
            );
            Some(s.clone())
        }
        other => {
            println!("FAIL search_music(Songs): {other:?}");
            None
        }
    };
    report(
        first.is_some(),
        "search_music Songs returns a song",
        &mut failures,
    );

    match yt
        .search_music(query, Some(MusicSearchFilter::Albums))
        .await
    {
        Ok(r) => report(
            !r.albums.is_empty(),
            &format!("search_music Albums (n={})", r.albums.len()),
            &mut failures,
        ),
        Err(e) => report(false, &format!("search_music Albums: {e}"), &mut failures),
    }
    match yt
        .search_music(query, Some(MusicSearchFilter::Artists))
        .await
    {
        Ok(r) => report(
            !r.artists.is_empty(),
            &format!("search_music Artists (n={})", r.artists.len()),
            &mut failures,
        ),
        Err(e) => report(false, &format!("search_music Artists: {e}"), &mut failures),
    }
    match yt
        .search_music(query, Some(MusicSearchFilter::Playlists))
        .await
    {
        Ok(r) => report(
            !r.playlists.is_empty(),
            &format!("search_music Playlists (n={})", r.playlists.len()),
            &mut failures,
        ),
        Err(e) => report(
            false,
            &format!("search_music Playlists: {e}"),
            &mut failures,
        ),
    }

    if let Some(song) = &first {
        match yt.get_music_lyrics(&song.video_id).await {
            Ok(l) => report(
                !l.lyrics_text.is_empty(),
                &format!(
                    "get_music_lyrics title={:?} lines={}",
                    l.title,
                    l.lyrics_text.lines().count()
                ),
                &mut failures,
            ),
            Err(e) => report(false, &format!("get_music_lyrics: {e}"), &mut failures),
        }

        let filter = FormatFilter {
            format_type: FormatType::AudioOnly,
            quality: QualityPreference::Highest,
            container: Some("mp4".to_string()),
        };
        match yt.get_music_stream_url(&song.video_id, &filter).await {
            Ok(url) => {
                println!("info stream host={} url_len={}", host_of(&url), url.len());
                report(true, "get_music_stream_url (audio-only mp4)", &mut failures);
                match yt
                    .session
                    .http_client
                    .get(&url)
                    .header("Range", "bytes=0-2047")
                    .send()
                    .await
                {
                    Ok(resp) => {
                        let status = resp.status();
                        match resp.bytes().await {
                            Ok(bytes) => {
                                let is_mp4 = bytes.len() >= 8 && &bytes[4..8] == b"ftyp";
                                report(
                                    status.is_success() && is_mp4,
                                    &format!(
                                        "ranged fetch status={status} bytes={} ftyp={is_mp4}",
                                        bytes.len()
                                    ),
                                    &mut failures,
                                );
                            }
                            Err(e) => {
                                report(false, &format!("ranged fetch body: {e}"), &mut failures)
                            }
                        }
                    }
                    Err(e) => report(false, &format!("ranged fetch send: {e}"), &mut failures),
                }
            }
            Err(e) => report(false, &format!("get_music_stream_url: {e}"), &mut failures),
        }

        // Integration with Spike B: download the full mp4 in 1 MiB ranges
        // (pattern from innertube-rs's download_audio example) and decode
        // every sample with rodio/symphonia. Uses the generic player URL:
        // observed 2026-12-17, the YTMUSIC-client URL from
        // get_music_stream_url returns 403 for ranges beyond the first
        // 1 MiB, while get_stream_url ranges succeed (see spikes/README).
        let filter = FormatFilter {
            format_type: FormatType::AudioOnly,
            quality: QualityPreference::Highest,
            container: Some("mp4".to_string()),
        };
        if let Ok(url) = yt.get_stream_url(&song.video_id, &filter).await {
            let mut data: Vec<u8> = Vec::new();
            let mut offset: u64 = 0;
            let chunk: u64 = 1 << 20;
            let mut download_ok = true;
            loop {
                let end = offset + chunk - 1;
                match yt
                    .session
                    .http_client
                    .get(&url)
                    .header("Range", format!("bytes={offset}-{end}"))
                    .send()
                    .await
                {
                    Ok(resp) => {
                        let status = resp.status();
                        println!("info chunk offset={offset} status={status}");
                        if !status.is_success() && status.as_u16() != 206 {
                            println!("FAIL chunk status at {offset}: {status}");
                            download_ok = false;
                            break;
                        }
                        match resp.bytes().await {
                            Ok(bytes) if !bytes.is_empty() => {
                                offset += bytes.len() as u64;
                                data.extend_from_slice(&bytes);
                                if (bytes.len() as u64) < chunk {
                                    break;
                                }
                            }
                            Ok(_) => break,
                            Err(e) => {
                                println!("FAIL chunk body at {offset}: {e}");
                                download_ok = false;
                                break;
                            }
                        }
                    }
                    Err(e) => {
                        println!("FAIL chunk send at {offset}: {e}");
                        download_ok = false;
                        break;
                    }
                }
            }
            report(
                download_ok && !data.is_empty(),
                &format!("full mp4 ranged download bytes={}", data.len()),
                &mut failures,
            );
            match rodio::Decoder::try_from(Cursor::new(data)) {
                Ok(decoder) => {
                    let samples = decoder.count();
                    report(
                        samples > 1_000_000,
                        &format!("rodio/symphonia decoded mp4 samples={samples}"),
                        &mut failures,
                    );
                }
                Err(e) => report(false, &format!("rodio decode mp4: {e}"), &mut failures),
            }
        }

        // Variant 1: generic player URL — does ITS second range work?
        match yt.get_stream_url(&song.video_id, &filter).await {
            Ok(url) => match yt
                .session
                .http_client
                .get(&url)
                .header("Range", "bytes=1048576-2097151")
                .send()
                .await
            {
                Ok(resp) => {
                    let status = resp.status();
                    let len = resp.bytes().await.map(|b| b.len()).unwrap_or(0);
                    report(
                        status.is_success() || status.as_u16() == 206,
                        &format!("generic get_stream_url range@1MiB status={status} bytes={len}"),
                        &mut failures,
                    );
                }
                Err(e) => report(false, &format!("generic range send: {e}"), &mut failures),
            },
            Err(e) => report(
                false,
                &format!("generic get_stream_url: {e}"),
                &mut failures,
            ),
        }

        // Variant 2: whole-stream download() (sequential, no Range), then decode all.
        match yt.download(&song.video_id, &filter).await {
            Ok(resp) => {
                let status = resp.status();
                match resp.bytes().await {
                    Ok(bytes) => {
                        println!("info download() status={status} bytes={}", bytes.len());
                        report(
                            status.is_success(),
                            "download() whole stream succeeds",
                            &mut failures,
                        );
                        match rodio::Decoder::try_from(Cursor::new(bytes)) {
                            Ok(decoder) => {
                                let samples = decoder.count();
                                report(
                                    samples > 1_000_000,
                                    &format!("rodio decoded download() samples={samples}"),
                                    &mut failures,
                                );
                            }
                            Err(e) => report(
                                false,
                                &format!("rodio decode download(): {e}"),
                                &mut failures,
                            ),
                        }
                    }
                    Err(e) => report(false, &format!("download() body: {e}"), &mut failures),
                }
            }
            Err(e) => report(false, &format!("download(): {e}"), &mut failures),
        }

        // What does the default (container=None) choice return? First 4 bytes only.
        let any_filter = FormatFilter {
            format_type: FormatType::AudioOnly,
            quality: QualityPreference::Highest,
            container: None,
        };
        match yt.get_music_stream_url(&song.video_id, &any_filter).await {
            Ok(url) => match yt
                .session
                .http_client
                .get(&url)
                .header("Range", "bytes=0-15")
                .send()
                .await
            {
                Ok(resp) => match resp.bytes().await {
                    Ok(b) if b.len() >= 8 => {
                        let kind = if &b[4..8] == b"ftyp" {
                            "mp4/ftyp"
                        } else if b[0] == 0x1A && b[1] == 0x45 {
                            "webm/ebml"
                        } else {
                            "unknown"
                        };
                        report(
                            true,
                            &format!("default container first-bytes kind={kind}"),
                            &mut failures,
                        );
                    }
                    other => report(
                        false,
                        &format!("default container fetch: {other:?}"),
                        &mut failures,
                    ),
                },
                Err(e) => report(
                    false,
                    &format!("default container send: {e}"),
                    &mut failures,
                ),
            },
            Err(e) => report(
                false,
                &format!("get_music_stream_url(None): {e}"),
                &mut failures,
            ),
        }
    }

    println!("failures={failures}");
    if failures > 0 {
        std::process::exit(1);
    }
    Ok(())
}
