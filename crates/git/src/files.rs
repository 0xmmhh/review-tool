//! In-memory cache of file contents at specific commits, keyed by
//! `(sha, path)`. Gap expansion and "all N lines" read from here instead of
//! shelling out to git again.

use std::{collections::HashMap, path::Path, sync::Arc};

use crate::{GitError, LocalGit, Runner};

/// `(sha, path) -> lines at that commit`, with `None` for paths missing there.
#[derive(Default)]
pub struct FileCache {
    files: HashMap<(String, String), Option<Arc<Vec<String>>>>,
}

impl FileCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads through `git` on the first call for (sha, path); later calls return the cached Arc
    /// (including a cached None) without running any command.
    pub fn get_or_load<R: Runner>(
        &mut self,
        git: &LocalGit<R>,
        repo_dir: &Path,
        sha: &str,
        path: &str,
    ) -> Result<Option<Arc<Vec<String>>>, GitError> {
        let key = (sha.to_string(), path.to_string());
        if let Some(cached) = self.files.get(&key) {
            return Ok(cached.clone());
        }
        let loaded = git.file_at(repo_dir, sha, path)?.map(Arc::new);
        self.files.insert(key, loaded.clone());
        Ok(loaded)
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FakeRunner;
    use crate::testing::FailingRunner;

    const REPO: &str = "/repo";

    #[test]
    fn second_call_for_same_sha_and_path_is_served_from_cache() {
        let git =
            LocalGit::new(FakeRunner::new().with("git", &["show", "abc:a.txt"], "one\ntwo\n"));
        let mut cache = FileCache::new();
        assert!(cache.is_empty());

        let first = cache
            .get_or_load(&git, Path::new(REPO), "abc", "a.txt")
            .unwrap()
            .unwrap();
        assert_eq!(*first, vec!["one".to_string(), "two".to_string()]);

        let second = cache
            .get_or_load(&git, Path::new(REPO), "abc", "a.txt")
            .unwrap()
            .unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(git.runner.calls.borrow().len(), 1);
        assert_eq!(cache.len(), 1);
        assert!(!cache.is_empty());
    }

    #[test]
    fn cached_none_is_not_queried_again() {
        let git = LocalGit::new(FailingRunner::new(
            "fatal: path 'gone.txt' does not exist in 'abc'",
        ));
        let mut cache = FileCache::new();
        assert!(
            cache
                .get_or_load(&git, Path::new(REPO), "abc", "gone.txt")
                .unwrap()
                .is_none()
        );
        assert!(
            cache
                .get_or_load(&git, Path::new(REPO), "abc", "gone.txt")
                .unwrap()
                .is_none()
        );
        assert_eq!(git.runner.calls.borrow().len(), 1);
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn other_errors_are_passed_up_and_not_cached() {
        let git = LocalGit::new(FailingRunner::new("fatal: not a git repository"));
        let mut cache = FileCache::new();
        let err = cache
            .get_or_load(&git, Path::new(REPO), "abc", "a.txt")
            .unwrap_err();
        assert!(matches!(err, GitError::Command { .. }));
        assert!(cache.is_empty());
    }
}
