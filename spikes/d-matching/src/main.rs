use std::collections::HashSet;

// Phase 0 Spike D (synthetic fixtures): does the PLAN section 7 scoring rules
// (normalize, title/artist overlap, duration penalty, ISRC boost, kind
// penalty) pick the intended candidate out of typical decoys?
// This tests the algorithm only — live provider accuracy is a Phase 2
// fixture exercise with recorded search responses.

#[derive(Clone, Debug)]
struct Target {
    title: &'static str,
    artist: &'static str,
    dur: u32,
    isrc: Option<&'static str>,
}

#[derive(Clone, Debug)]
struct Cand {
    title: String,
    artist: String,
    dur: u32,
    isrc: Option<&'static str>,
    kind: &'static str, // official | video | live | cover | karaoke
}

fn tokens(s: &str) -> HashSet<String> {
    let mut cleaned = String::new();
    let mut depth = 0i32;
    for ch in s.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            _ if depth == 0 => cleaned.push(ch.to_ascii_lowercase()),
            _ => {}
        }
    }
    cleaned
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let inter = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    inter / union
}

fn kind_penalty(kind: &str) -> f64 {
    match kind {
        "official" => 0.0,
        "video" => 0.15,
        "cover" => 0.5,
        "live" => 0.6,
        "karaoke" => 0.8,
        _ => 0.3,
    }
}

fn score(t: &Target, c: &Cand) -> f64 {
    let mut s = 3.0 * jaccard(&tokens(t.title), &tokens(&c.title))
        + 2.0 * jaccard(&tokens(t.artist), &tokens(&c.artist));
    let diff = t.dur.abs_diff(c.dur) as f64;
    s -= if diff <= 2.0 {
        0.0
    } else if diff <= 10.0 {
        0.3
    } else if diff <= 30.0 {
        1.0
    } else {
        2.5
    };
    if let (Some(a), Some(b)) = (t.isrc, c.isrc) {
        if a == b {
            s += 3.0;
        }
    }
    s - kind_penalty(c.kind)
}

fn pick(t: &Target, cands: &[Cand]) -> usize {
    cands
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| score(t, a).partial_cmp(&score(t, b)).unwrap())
        .map(|(i, _)| i)
        .unwrap_or(0)
}

fn main() {
    // (title, artist, fixture duration secs, isrc)
    let tracks: [(&str, &str, u32, Option<&str>); 20] = [
        ("Wonderwall", "Oasis", 259, Some("GBBSK9500020")),
        ("Bohemian Rhapsody", "Queen", 354, None),
        ("Blinding Lights", "The Weeknd", 202, Some("USSM12000262")),
        ("Shape of You", "Ed Sheeran", 233, None),
        ("Levitating", "Dua Lipa", 203, None),
        ("Stay With Me", "Sam Smith", 172, None),
        ("Happy", "Pharrell Williams", 233, None),
        ("All of Me", "John Legend", 269, None),
        ("Rolling in the Deep", "Adele", 228, None),
        ("Uptown Funk", "Mark Ronson", 270, None),
        ("Shake It Off", "Taylor Swift", 219, None),
        ("Perfect", "Ed Sheeran", 263, None),
        ("Senorita", "Shawn Mendes", 191, None),
        ("Old Town Road", "Lil Nas X", 113, None),
        ("Bad Habits", "Ed Sheeran", 231, None),
        ("Midnight City", "M83", 243, None),
        ("Hurt", "Johnny Cash", 218, None),
        ("Africa", "Toto", 297, None),
        ("Take On Me", "a-ha", 225, None),
        ("Blue Monday", "New Order", 272, None),
    ];

    let mut passed = 0;
    for (i, (title, artist, dur, isrc)) in tracks.iter().enumerate() {
        let t = Target {
            title,
            artist,
            dur: *dur,
            isrc: *isrc,
        };
        let exact = Cand {
            title: title.to_string(),
            artist: artist.to_string(),
            dur: *dur,
            isrc: *isrc,
            kind: "official",
        };
        let mut cands = vec![
            Cand {
                title: format!("{title} (Live)"),
                artist: artist.to_string(),
                dur: dur + 18,
                isrc: None,
                kind: "live",
            },
            Cand {
                title: format!("{title} Piano Cover"),
                artist: "Cover Artist".into(),
                dur: *dur,
                isrc: None,
                kind: "cover",
            },
            Cand {
                title: format!("{title} (Official Video)"),
                artist: artist.to_string(),
                dur: dur + 65,
                isrc: None,
                kind: "video",
            },
            Cand {
                title: format!("{title} Karaoke Version"),
                artist: "Karaoke Kings".into(),
                dur: *dur + 5,
                isrc: None,
                kind: "karaoke",
            },
        ];
        let expect = i % cands.len();
        cands.insert(expect, exact);
        if pick(&t, &cands) == expect {
            passed += 1;
        } else {
            println!("MISS {title} — expected index {expect}");
        }
    }
    println!("spike-d synthetic: {passed}/20 top picks correct");
    std::process::exit(if passed == 20 { 0 } else { 1 });
}
