//! Setlist data from gyberecordinghelper.com, cached in memory.
//!
//! Only the fields the bot shows are kept, and each show's songs are
//! normalised once on load instead of on every search.

use crate::{
    util::{Result, now_ms},
    web,
};
use regex::Regex;
use serde::{Deserialize, Deserializer};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};

const BASE_URL: &str = "https://gyberecordinghelper.com";
const TTL_MS: i64 = 6 * 60 * 60 * 1000;

#[derive(Deserialize)]
pub struct Band {
    pub slug: String,
    pub name: String,
    pub data_file: String,
}

#[derive(Deserialize)]
pub struct Recording {
    #[serde(default, deserialize_with = "nullable")]
    pub id: String,
    #[serde(default, deserialize_with = "nullable")]
    pub url: String,
}

#[derive(Deserialize)]
pub struct Show {
    pub date: String,
    #[serde(default, deserialize_with = "nullable")]
    pub venue: String,
    #[serde(default, deserialize_with = "nullable")]
    pub songs: Vec<String>,
    #[serde(default, deserialize_with = "nullable")]
    pub recordings: Vec<Recording>,
    /// Empty when the source has none
    #[serde(default, deserialize_with = "nullable")]
    pub note: String,
    /// normalize_song of each entry in `songs`
    #[serde(skip)]
    pub canon: Vec<Option<&'static str>>,
}

impl Show {
    /// Canonical names of the songs, skipping ones that don't normalise.
    pub fn canon_songs(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.canon.iter().flatten().copied()
    }
}

fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> std::result::Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

struct Cached<T> {
    data: Arc<T>,
    fetched_at: i64,
}

impl<T> Cached<T> {
    fn fresh(&self) -> Option<Arc<T>> {
        (now_ms() - self.fetched_at < TTL_MS).then(|| self.data.clone())
    }
}

static BANDS: Mutex<Option<Cached<Vec<Band>>>> = Mutex::new(None);
static SHOWS: LazyLock<Mutex<HashMap<String, Cached<Vec<Show>>>>> = LazyLock::new(Default::default);
static BEST: Mutex<Option<Cached<HashMap<String, String>>>> = Mutex::new(None);

pub async fn get_bands() -> Result<Arc<Vec<Band>>> {
    if let Some(data) = BANDS.lock().unwrap().as_ref().and_then(Cached::fresh) {
        return Ok(data);
    }
    #[derive(Deserialize)]
    struct BandsFile {
        bands: Vec<Band>,
    }
    let file: BandsFile = web::get_json(&format!("{BASE_URL}/bands.json"), &[], "bands").await?;
    let data = Arc::new(file.bands);
    *BANDS.lock().unwrap() = Some(Cached { data: data.clone(), fetched_at: now_ms() });
    Ok(data)
}

pub async fn get_setlists(slug: &str) -> Result<Arc<Vec<Show>>> {
    if let Some(data) = SHOWS.lock().unwrap().get(slug).and_then(Cached::fresh) {
        return Ok(data);
    }
    let bands = get_bands().await?;
    let band = bands.iter().find(|b| b.slug == slug).ok_or_else(|| format!("Unknown band slug: {slug}"))?;

    let what = format!("setlists for {slug}");
    let mut shows: Vec<Show> = web::get_json(&format!("{BASE_URL}/{}", band.data_file), &[], &what).await?;
    for show in &mut shows {
        show.canon = show.songs.iter().map(|s| normalize_song(s)).collect();
    }
    let data = Arc::new(shows);
    SHOWS.lock().unwrap().insert(slug.to_owned(), Cached { data: data.clone(), fetched_at: now_ms() });
    Ok(data)
}

/// Show date → archive.org id of its best recording. A nicety, so a failed
/// fetch degrades to an empty map instead of failing the command.
pub async fn get_best_recordings() -> Arc<HashMap<String, String>> {
    if let Some(data) = BEST.lock().unwrap().as_ref().and_then(Cached::fresh) {
        return data;
    }
    let data = match web::get_json::<HashMap<String, Option<String>>>(
        &format!("{BASE_URL}/best-recordings.json"),
        &[],
        "best recordings",
    )
    .await
    {
        Ok(map) => Arc::new(map.into_iter().filter_map(|(k, v)| Some((k, v?))).collect()),
        Err(err) => {
            eprintln!("best-recordings.json unavailable, continuing without highlights: {err}");
            // Keep the last good copy if there is one
            BEST.lock().unwrap().as_ref().map(|c| c.data.clone()).unwrap_or_default()
        }
    };
    *BEST.lock().unwrap() = Some(Cached { data: data.clone(), fetched_at: now_ms() });
    data
}

pub const CANONICAL_SONGS: &[&str] = &[
    "12-28-99", "12-28-99 (outro)", "2 nouveau tower", "3rd part", "albanian", "anthem for no state",
    "babys in a thundercloud", "behemoth", "blaise bailey finnegan III", "bosses hang",
    "broken spires at dead kapital", "chart #3", "cliff", "dead metheny",
    "divorce & fever", "do you know how to waltz", "fire at static valley", "gamelan",
    "gathering storm", "glacier", "improvisation", "intro", "j.l.h. outro", "john hughes", "kicking horse on broken hill",
    "macrimmon's lament", "monheim", "motherfucker = redeemer", "moya",
    "nothings alrite in our lives", "pale spectator takes photographs", "piss crowns are trebled",
    "raindrops cast in lead", "sad mafioso", "steve reich", "sun is a hole sun is vapors",
    "tazer floyd", "the cowboy", "the dead flag blues", "the dead flag blues (outro)",
    "world police",
];

// Ported directly from gybe-recording-helper/index.html (via the JS bot)
static CLEANUPS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"\s+thanks to\b.*", ""),
        (r"\s+\[.*", ""),
        (r"\s+note\s*:.*", ""),
        (r"\s+(order not confirmed|only the confirmed|unconfirmed).*", ""),
        (r#"\s+".*"#, ""),
        (r"\(soundcheck\)|\(tape\)", ""),
        (r"\s*\(w/[^)]+\)", ""),
        (r"\s*\(aborted\)", ""),
        (r"\s*\(\?\)", ""),
        (r"motherfucking", "motherfucker"),
    ]
    .into_iter()
    .map(|(re, with)| (Regex::new(re).unwrap(), with))
    .collect()
});

static SONG_MAP: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    HashMap::from([
        ("12-28-99", "12-28-99"), ("12-28-99 (outro)", "12-28-99 (outro)"), ("12-28-99 (w/ outro)", "12-28-99"),
        ("12-28-99 (w/outro)", "12-28-99"), ("12-28-99 w/ outro", "12-28-99"), ("11-28-99 w/ outro", "12-28-99"),
        ("12.28.99", "12-28-99"), ("12.28.99 (w/ outro)", "12-28-99"), ("12/28/99 (w/ outro)", "12-28-99"),
        ("impro + 12-28-99", "12-28-99"), ("09-15-00", "12-28-99"), ("09-15-00 (cont.)", "12-28-99"),
        ("intro", "intro"), ("hope drone", "intro"), ("the dead flag blues (intro version)", "intro"),
        ("improvisation", "improvisation"), ("improv", "improvisation"), ("impro", "improvisation"),
        ("improvised", "improvisation"), ("improvisation/impro", "improvisation"),
        ("2 nouveau tower", "2 nouveau tower"), ("fam/famine", "2 nouveau tower"), ("fam/famine -> undoing a luciferian towers", "2 nouveau tower"),
        ("3rd part", "3rd part"), ("broken windows, locks of love part iii", "3rd part"), ("new thing (part 3)", "3rd part"),
        ("albanian", "albanian"), ("mladic", "albanian"),
        ("anthem for no state", "anthem for no state"), ("anthem for no state (part 1)", "anthem for no state"), ("new new", "anthem for no state"), ("railroads", "anthem for no state"),
        ("babys in a thundercloud", "babys in a thundercloud"),
        ("behemoth", "behemoth"), ("behemoth (part 2)", "behemoth"), ("big'un", "behemoth"),
        ("blaise bailey finnegan iii", "blaise bailey finnegan III"),
        ("blaise bailey finnegan ii", "blaise bailey finnegan III"),
        ("blaise bailey finnegan iiii", "blaise bailey finnegan III"),
        ("bbf3", "blaise bailey finnegan III"),
        ("bosses hang", "bosses hang"), ("bosses hang (section)", "bosses hang"), ("[bosses hang ?]", "bosses hang"), ("old new", "bosses hang"), ("buildings", "bosses hang"),
        ("broken spires at dead kapital", "broken spires at dead kapital"),
        ("chart #3", "chart #3"), ("chart #3/steve reich", "chart #3"),
        ("steve reich", "steve reich"),
        ("cliff", "cliff"),
        ("dead flag blues", "the dead flag blues"), ("dead flag blues (outro)", "the dead flag blues (outro)"),
        ("dead metheny", "dead metheny"), ("dead metheny (w/ outro)", "dead metheny"), ("death metheny", "dead metheny"),
        ("divorce & fever", "divorce & fever"),
        ("do you know how to waltz", "do you know how to waltz"),
        ("fire at static valley", "fire at static valley"), ("fire at static vallley", "fire at static valley"),
        ("(?) fire at static valley", "fire at static valley"),
        ("gamelan", "gamelan"), ("we drift like worried fire", "gamelan"),
        ("gathering storm", "gathering storm"), ("gathering storm (part 2)", "gathering storm"),
        ("gathering storm (part ii)", "gathering storm"), ("gathering storm pt. i", "gathering storm"),
        ("gatheering storm", "gathering storm"), ("gathering strom", "gathering storm"), ("gatherng storm", "gathering storm"),
        ("storm", "gathering storm"), ("new thing", "gathering storm"), ("lift yr. skinny fists like antennas to heaven", "gathering storm"), ("therry's", "gathering storm"),
        ("glacier", "glacier"), ("glaicer", "glacier"),
        ("j.l.h. outro", "j.l.h. outro"), ("j.l.h outro", "j.l.h. outro"), ("j.l.h. (outro)", "j.l.h. outro"),
        ("j.l.h. outro jam", "j.l.h. outro"), ("intro -> j.l.h. outro", "j.l.h. outro"), ("john lee hooker outro", "j.l.h. outro"),
        ("john hughes", "john hughes"), ("she dreamt she was a bulldozer, she dreamt she was alone in an empty field", "john hughes"),
        ("kicking horse on broken hill", "kicking horse on broken hill"), ("kicking horses on brokenhill", "kicking horse on broken hill"), ("bolero", "kicking horse on broken hill"),
        ("macrimmon's lament", "macrimmon's lament"),
        ("monheim", "monheim"), ("monhiem", "monheim"),
        ("motherfucker = redeemer", "motherfucker = redeemer"), ("tiny silver hammers", "motherfucker = redeemer"),
        ("moya", "moya"), ("moya (?)", "moya"), ("moya (aborted)", "moya"), ("gorecki", "moya"),
        ("nothings alrite in our life", "nothings alrite in our lives"), ("nothings alrite in our lives", "nothings alrite in our lives"),
        ("pale spectator takes photographs", "pale spectator takes photographs"),
        ("piss crowns are trebled", "piss crowns are trebled"),
        ("raindrops cast in lead", "raindrops cast in lead"),
        ("sad mafioso", "sad mafioso"), ("sad mafioso (part 2)", "sad mafioso"),
        ("the sad mafioso", "sad mafioso"), ("the sad mafioso + outro", "sad mafioso"), ("the sad mafiosos", "sad mafioso"),
        ("sun is a hole", "sun is a hole sun is vapors"), ("sun is a hole sun is vapors", "sun is a hole sun is vapors"), ("sun is a hole / sun is vapors", "sun is a hole sun is vapors"),
        ("tazer floyd", "tazer floyd"), ("rockets fall on rocket falls", "tazer floyd"),
        ("the boy", "the cowboy"), ("the cowboy", "the cowboy"), ("slow moving trains", "the cowboy"),
        ("the dead flag blues", "the dead flag blues"),
        ("the dead flag blues (outro)", "the dead flag blues (outro)"),
        ("the dead flag blues outro", "the dead flag blues (outro)"), ("(?)the dead flag blues (outro)", "the dead flag blues (outro)"),
        ("world police", "world police"), ("wold police", "world police"), ("world police (part i)", "world police"),
        ("world police and friendly fire", "world police"), ("norsola's thing", "world police"),
    ])
});

/// Canonical song name for a setlist entry, or None if it isn't a known song.
pub fn normalize_song(raw: &str) -> Option<&'static str> {
    if raw.is_empty() {
        return None;
    }
    let mut s = raw.to_lowercase();
    for (re, with) in CLEANUPS.iter() {
        if re.is_match(&s) {
            s = re.replace_all(&s, *with).into_owned();
        }
    }
    // Not global in the original: only the first one
    let s = s.replacen("motherfucker=redeemer", "motherfucker = redeemer", 1);
    SONG_MAP.get(s.trim()).copied()
}

#[cfg(test)]
mod tests {
    use super::normalize_song;

    #[test]
    fn normalizes() {
        assert_eq!(normalize_song("Gathering Storm"), Some("gathering storm"));
        assert_eq!(normalize_song("Moya (aborted)"), Some("moya"));
        assert_eq!(normalize_song("BBF3 [incomplete]"), Some("blaise bailey finnegan III"));
        assert_eq!(normalize_song("Storm thanks to someone"), Some("gathering storm"));
        assert_eq!(normalize_song("Motherfucking=Redeemer"), Some("motherfucker = redeemer"));
        assert_eq!(normalize_song("Sad Mafioso (w/ outro)"), Some("sad mafioso"));
        assert_eq!(normalize_song("[bosses hang ?]"), Some("bosses hang"));
        assert_eq!(normalize_song("Something Else"), None);
        assert_eq!(normalize_song(""), None);
    }

    /// Compares against the JS normalizeSong. PARITY_FILE is a JSON array of
    /// [input, expected or null] pairs written by running the JS function:
    ///   PARITY_FILE=expected.json cargo test parity -- --ignored
    #[test]
    #[ignore]
    fn parity_with_js() {
        let path = std::env::var("PARITY_FILE").expect("set PARITY_FILE");
        let cases: Vec<(String, Option<String>)> =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let wrong: Vec<_> = cases
            .iter()
            .filter(|(input, expected)| normalize_song(input) != expected.as_deref())
            .map(|(input, expected)| format!("{input:?}: js {expected:?}, rust {:?}", normalize_song(input)))
            .collect();
        assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
    }
}
