//! Disk cache for GitHub JSON (queue, PR detail) and the "cached first, then
//! fresh" refresh contract (DECISIONS: shown instantly on the next start,
//! refreshed in the background).
//!
//! Files live in `~/Library/Application Support/review/cache/` by default.
//! Each is an envelope `{ "v": CACHE_VERSION, "saved_at": unix_secs, "value": … }`;
//! a missing, corrupt or old-version file reads as "no cache".

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{GitError, PrRef};

/// Bump when a cached type changes shape; older files are then ignored.
pub const CACHE_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Envelope<T> {
    v: u32,
    saved_at: u64,
    value: T,
}

/// A value read from the cache, with when it was saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cached<T> {
    pub value: T,
    /// Unix seconds.
    pub saved_at: u64,
}

/// JSON files under one directory, written atomically.
#[derive(Debug, Clone)]
pub struct JsonCache {
    dir: PathBuf,
}

impl JsonCache {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// `$REVIEW_CACHE_DIR`, else the app folder's `cache` (`$REVIEW_HOME`,
    /// else `shell::platform::data_dir`), like every other file the app keeps.
    pub fn default_dir() -> PathBuf {
        if let Ok(dir) = std::env::var("REVIEW_CACHE_DIR") {
            return PathBuf::from(dir);
        }
        std::env::var_os("REVIEW_HOME")
            .map(PathBuf::from)
            .or_else(shell::platform::data_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cache")
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{}.json", sanitize(key)))
    }

    /// The cached value for `key`, or `None` if missing, unreadable or stale-format.
    pub fn load<T: DeserializeOwned>(&self, key: &str) -> Option<Cached<T>> {
        let text = std::fs::read_to_string(self.path(key)).ok()?;
        let env: Envelope<T> = serde_json::from_str(&text).ok()?;
        (env.v == CACHE_VERSION).then_some(Cached {
            value: env.value,
            saved_at: env.saved_at,
        })
    }

    /// Write `value` for `key` (temp file + rename, so readers never see half a file).
    pub fn save<T: Serialize>(&self, key: &str, value: &T) -> Result<(), GitError> {
        let io = |e: std::io::Error| GitError::Command {
            prog: "cache".to_string(),
            message: e.to_string(),
        };
        std::fs::create_dir_all(&self.dir).map_err(io)?;
        let env = Envelope {
            v: CACHE_VERSION,
            saved_at: now_secs(),
            value,
        };
        let json = serde_json::to_string(&env).map_err(|e| GitError::Command {
            prog: "cache".to_string(),
            message: e.to_string(),
        })?;
        let path = self.path(key);
        let tmp = path.with_extension(format!("json.tmp{}", std::process::id()));
        std::fs::write(&tmp, json).map_err(io)?;
        std::fs::rename(&tmp, &path).map_err(io)
    }
}

/// Cache key of the review queue.
pub const QUEUE_KEY: &str = "queue";

/// Cache key of one PR's detail: `pr-owner-repo-123`.
pub fn detail_key(pr: &PrRef) -> String {
    format!("pr-{}-{}-{}", pr.owner, pr.repo, pr.number)
}

/// What the UI receives, in order: the cached value (if any) right away,
/// then the fresh one if it differs, or the fetch error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update<T> {
    Cached(Cached<T>),
    Fresh(T),
    /// The fetch failed; the cached value (if any) stays on screen.
    Failed(String),
}

/// The refresh contract. Emits `Cached` first when there is a cache, then
/// runs `fetch`. On success it saves the value and emits `Fresh` unless it
/// equals the cached value. On failure it emits `Failed`. Blocking: call it
/// from a background thread / executor and forward updates to the UI.
pub fn load_then_refresh<T, F, E>(cache: &JsonCache, key: &str, fetch: F, mut emit: E) -> Option<T>
where
    T: Serialize + DeserializeOwned + PartialEq + Clone,
    F: FnOnce() -> Result<T, GitError>,
    E: FnMut(Update<T>),
{
    let cached = cache.load::<T>(key);
    if let Some(c) = &cached {
        emit(Update::Cached(c.clone()));
    }
    match fetch() {
        Ok(fresh) => {
            let _ = cache.save(key, &fresh);
            if cached.as_ref().map(|c| &c.value) != Some(&fresh) {
                emit(Update::Fresh(fresh.clone()));
            }
            Some(fresh)
        }
        Err(err) => {
            emit(Update::Failed(err.to_string()));
            cached.map(|c| c.value)
        }
    }
}

/// File-name-safe version of a key.
fn sanitize(key: &str) -> String {
    key.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache() -> (tempfile::TempDir, JsonCache) {
        let dir = tempfile::TempDir::new().unwrap();
        let cache = JsonCache::new(dir.path().join("cache"));
        (dir, cache)
    }

    fn fail() -> GitError {
        GitError::Command {
            prog: "gh".into(),
            message: "offline".into(),
        }
    }

    #[test]
    fn round_trips_and_ignores_missing_or_corrupt_files() {
        let (_d, cache) = cache();
        assert_eq!(cache.load::<Vec<u32>>("queue"), None);
        cache.save("queue", &vec![1u32, 2]).unwrap();
        let got = cache.load::<Vec<u32>>("queue").unwrap();
        assert_eq!(got.value, vec![1, 2]);
        assert!(got.saved_at > 0);

        std::fs::write(cache.dir().join("queue.json"), "{not json").unwrap();
        assert_eq!(cache.load::<Vec<u32>>("queue"), None);
        // A different shape also reads as "no cache".
        cache.save("queue", &"text").unwrap();
        assert_eq!(cache.load::<Vec<u32>>("queue"), None);
    }

    #[test]
    fn old_versions_are_ignored() {
        let (_d, cache) = cache();
        std::fs::create_dir_all(cache.dir()).unwrap();
        std::fs::write(
            cache.dir().join("queue.json"),
            r#"{"v":0,"saved_at":1,"value":[1]}"#,
        )
        .unwrap();
        assert_eq!(cache.load::<Vec<u32>>("queue"), None);
    }

    #[test]
    fn keys_are_file_name_safe() {
        assert_eq!(detail_key(&PrRef::new("octo", "hunk", 7)), "pr-octo-hunk-7");
        assert_eq!(sanitize("a/b c#1"), "a_b_c_1");
    }

    #[test]
    fn refresh_emits_cached_then_fresh_and_saves() {
        let (_d, cache) = cache();
        cache.save("q", &vec![1u32]).unwrap();
        let mut seen = Vec::new();
        let out = load_then_refresh(&cache, "q", || Ok(vec![1u32, 2]), |u| seen.push(u));
        assert_eq!(out, Some(vec![1, 2]));
        assert!(matches!(&seen[0], Update::Cached(c) if c.value == vec![1]));
        assert_eq!(seen[1], Update::Fresh(vec![1, 2]));
        assert_eq!(cache.load::<Vec<u32>>("q").unwrap().value, vec![1, 2]);
    }

    #[test]
    fn unchanged_fresh_value_is_not_emitted_twice() {
        let (_d, cache) = cache();
        cache.save("q", &vec![1u32]).unwrap();
        let mut seen = Vec::new();
        load_then_refresh(&cache, "q", || Ok(vec![1u32]), |u| seen.push(u));
        assert_eq!(seen.len(), 1);
        assert!(matches!(seen[0], Update::Cached(_)));
    }

    #[test]
    fn failed_fetch_keeps_the_cached_value() {
        let (_d, cache) = cache();
        let mut seen = Vec::new();
        // No cache, fetch fails: only the failure.
        let out =
            load_then_refresh::<Vec<u32>, _, _>(&cache, "q", || Err(fail()), |u| seen.push(u));
        assert_eq!(out, None);
        assert!(matches!(&seen[..], [Update::Failed(m)] if m.contains("offline")));

        cache.save("q", &vec![5u32]).unwrap();
        seen.clear();
        let out =
            load_then_refresh::<Vec<u32>, _, _>(&cache, "q", || Err(fail()), |u| seen.push(u));
        assert_eq!(out, Some(vec![5]));
        assert!(matches!(seen[0], Update::Cached(_)));
        assert!(matches!(seen[1], Update::Failed(_)));
    }
}
