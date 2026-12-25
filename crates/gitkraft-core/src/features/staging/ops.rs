//! Staging-area (index) operations — stage, unstage, and discard changes.

use std::path::Path;

use anyhow::{Context, Result};
use git2::{IndexAddOption, Repository, build::CheckoutBuilder};
use tracing::debug;

/// Stage a single file (add it to the index).
///
/// Works for tracked-modified, untracked and deleted files: a file missing
/// from the working directory is removed from the index (`git add` of a
/// deletion), since `add_path` needs the file on disk to stat it.
pub fn stage_file(repo: &Repository, path: &str) -> Result<()> {
    debug!("staging file: {}", path);
    let workdir = repo
        .workdir()
        .context("repository has no working directory")?;
    let mut index = repo.index().context("failed to read index")?;
    if workdir.join(path).symlink_metadata().is_ok() {
        index.add_path(Path::new(path))
    } else {
        index.remove_path(Path::new(path))
    }
    .with_context(|| format!("failed to stage '{path}'"))?;
    index.write().context("failed to write index")?;
    Ok(())
}

/// Remove a single file from the staging area (unstage).
///
/// Resets the index entry to match HEAD. If HEAD doesn't exist yet (initial
/// commit scenario), the entry is removed from the index entirely.
pub fn unstage_file(repo: &Repository, path: &str) -> Result<()> {
    debug!("unstaging file: {}", path);

    match repo.head() {
        Ok(head_ref) => {
            let head_obj = head_ref
                .peel(git2::ObjectType::Commit)
                .context("HEAD does not point to a commit")?;
            repo.reset_default(Some(&head_obj), [path])
                .with_context(|| format!("failed to unstage '{path}'"))?;
        }
        Err(_) => {
            // No HEAD yet (empty repo / initial commit). Remove from index.
            let mut index = repo.index().context("failed to read index")?;
            index
                .remove_path(Path::new(path))
                .with_context(|| format!("failed to remove '{path}' from index"))?;
            index.write().context("failed to write index")?;
        }
    }

    Ok(())
}

/// Stage all changes in the working directory (tracked and untracked).
///
/// Untracked nested git repositories are skipped: libgit2 fails the whole
/// operation on them ("invalid path"), and recording them as gitlinks the way
/// `git add` does is rarely what's wanted. Returns their paths (with a
/// trailing `/`) so the caller can point the user at them.
pub fn stage_all(repo: &Repository) -> Result<Vec<String>> {
    debug!("staging all files");
    let workdir = repo
        .workdir()
        .context("repository has no working directory")?;
    let mut index = repo.index().context("failed to read index")?;
    let mut skipped = Vec::new();
    // libgit2 recurses into plain untracked directories, so the only
    // directory entries it hands over are nested repositories.
    let mut skip_nested_repos = |path: &Path, _: &[u8]| -> i32 {
        let is_dir = path.as_os_str().as_encoded_bytes().ends_with(b"/");
        if is_dir && workdir.join(path).join(".git").exists() {
            skipped.push(path.to_string_lossy().into_owned());
            1
        } else {
            0
        }
    };
    index
        .add_all(["*"], IndexAddOption::DEFAULT, Some(&mut skip_nested_repos))
        .context("failed to stage all files")?;
    index.write().context("failed to write index")?;
    Ok(skipped)
}

/// Unstage all currently staged changes, resetting the index back to HEAD.
///
/// If HEAD doesn't exist yet (initial commit), the index is cleared entirely.
pub fn unstage_all(repo: &Repository) -> Result<()> {
    debug!("unstaging all files");

    match repo.head() {
        Ok(head_ref) => {
            let head_obj = head_ref
                .peel(git2::ObjectType::Commit)
                .context("HEAD does not point to a commit")?;
            let head_commit = repo
                .find_commit(head_obj.id())
                .context("failed to find HEAD commit")?;
            let head_tree = head_commit.tree().context("failed to read HEAD tree")?;

            repo.reset(head_commit.as_object(), git2::ResetType::Mixed, None)
                .or_else(|_| {
                    // Fallback: manually reset the index to the HEAD tree
                    let mut index = repo.index().context("failed to read index")?;
                    index
                        .read_tree(&head_tree)
                        .context("failed to read HEAD tree into index")?;
                    index.write().context("failed to write index")
                })
                .context("failed to unstage all files")?;
        }
        Err(_) => {
            // No HEAD yet — clear the index entirely
            let mut index = repo.index().context("failed to read index")?;
            index.clear().context("failed to clear index")?;
            index.write().context("failed to write index")?;
        }
    }

    Ok(())
}

/// Discard working-directory changes to a single file, restoring it to the
/// version currently in the index (or HEAD if not staged).
///
/// **Warning:** this is destructive — uncommitted changes to the file are lost.
pub fn discard_file_changes(repo: &Repository, path: &str) -> Result<()> {
    debug!("discarding changes for: {}", path);

    let mut cb = CheckoutBuilder::new();
    cb.path(path)
        .with_context(|| format!("invalid checkout path '{path}'"))?;
    cb.force();

    repo.checkout_head(Some(&mut cb))
        .with_context(|| format!("failed to discard changes for '{path}'"))?;

    Ok(())
}

/// Throw away every change to `paths`, staged or not, so that each file is
/// back to what HEAD has: a file HEAD has is unstaged and restored, a file it
/// does not have (untracked, or added to the index only) is unstaged and
/// deleted from disk. Directories (an untracked nested repository, say) are
/// left alone.
///
/// **Warning:** this is destructive — the changes cannot be recovered.
pub fn discard_paths(repo: &Repository, paths: &[String]) -> Result<()> {
    debug!("discarding all changes to: {:?}", paths);
    let workdir = repo
        .workdir()
        .context("repository has no working directory")?
        .to_path_buf();
    let head_tree = repo.head().ok().and_then(|h| h.peel_to_tree().ok());
    for path in paths {
        let in_head = head_tree
            .as_ref()
            .is_some_and(|t| t.get_path(Path::new(path)).is_ok());
        let in_index = repo
            .index()
            .context("failed to read index")?
            .get_path(Path::new(path), 0)
            .is_some();
        if in_head || in_index {
            unstage_file(repo, path)?;
        }
        if in_head {
            discard_file_changes(repo, path)?;
        } else {
            let full = workdir.join(path);
            if full.symlink_metadata().is_ok_and(|m| !m.is_dir()) {
                std::fs::remove_file(&full)
                    .with_context(|| format!("failed to delete '{path}'"))?;
            }
        }
    }
    Ok(())
}

/// Stop tracking files (`git rm --cached`): remove them from the index and
/// leave them on disk. A file in HEAD then shows as a staged deletion until
/// the next commit. Paths not in the index are skipped.
pub fn untrack_files(repo: &Repository, paths: &[String]) -> Result<()> {
    debug!("untracking: {:?}", paths);
    let mut index = repo.index().context("failed to read index")?;
    for path in paths {
        index
            .remove_path(Path::new(path))
            .with_context(|| format!("failed to untrack '{path}'"))?;
    }
    index.write().context("failed to write index")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn init_repo_with_commit(dir: &Path) -> Repository {
        let repo = Repository::init(dir).unwrap();

        // Write a file, stage it, and commit
        let file_path = dir.join("hello.txt");
        fs::write(&file_path, "hello world\n").unwrap();

        let mut index = repo.index().unwrap();
        index.add_path(Path::new("hello.txt")).unwrap();
        index.write().unwrap();
        let tree_oid = index.write_tree().unwrap();

        {
            let tree = repo.find_tree(tree_oid).unwrap();
            let sig = git2::Signature::now("Test", "test@test.com").unwrap();
            repo.commit(Some("HEAD"), &sig, &sig, "initial commit", &tree, &[])
                .unwrap();
        }

        repo
    }

    #[test]
    fn stage_and_unstage_file() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo_with_commit(tmp.path());

        // Modify the file
        fs::write(tmp.path().join("hello.txt"), "modified\n").unwrap();

        // Stage it
        stage_file(&repo, "hello.txt").unwrap();

        // Verify it is staged (diff HEAD→index should have the file)
        let head = repo.head().unwrap().peel_to_tree().unwrap();
        let diff = repo.diff_tree_to_index(Some(&head), None, None).unwrap();
        assert_eq!(diff.deltas().len(), 1);

        // Unstage it
        unstage_file(&repo, "hello.txt").unwrap();

        // Now HEAD→index diff should be empty
        let head2 = repo.head().unwrap().peel_to_tree().unwrap();
        let diff2 = repo.diff_tree_to_index(Some(&head2), None, None).unwrap();
        assert_eq!(diff2.deltas().len(), 0);
    }

    #[test]
    fn stage_all_and_unstage_all() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo_with_commit(tmp.path());

        // Modify existing file and add a new one
        fs::write(tmp.path().join("hello.txt"), "changed\n").unwrap();
        fs::write(tmp.path().join("new.txt"), "new file\n").unwrap();

        stage_all(&repo).unwrap();

        let head = repo.head().unwrap().peel_to_tree().unwrap();
        let diff = repo.diff_tree_to_index(Some(&head), None, None).unwrap();
        assert_eq!(diff.deltas().len(), 2);

        unstage_all(&repo).unwrap();

        let head2 = repo.head().unwrap().peel_to_tree().unwrap();
        let diff2 = repo.diff_tree_to_index(Some(&head2), None, None).unwrap();
        assert_eq!(diff2.deltas().len(), 0);
    }

    #[test]
    fn stage_all_skips_untracked_nested_repos() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo_with_commit(tmp.path());
        Repository::init(tmp.path().join("vendor")).unwrap();
        fs::write(tmp.path().join("vendor/lib.c"), "int x;\n").unwrap();
        fs::write(tmp.path().join("new.txt"), "new file\n").unwrap();

        let skipped = stage_all(&repo).unwrap();

        assert_eq!(skipped, ["vendor/"]);
        let index = repo.index().unwrap();
        assert!(index.get_path(Path::new("new.txt"), 0).is_some());
        assert!(index.iter().all(|e| !e.path.starts_with(b"vendor")));
    }

    #[test]
    fn staging_a_deleted_file_stages_its_deletion() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo_with_commit(tmp.path());
        fs::remove_file(tmp.path().join("hello.txt")).unwrap();

        stage_file(&repo, "hello.txt").unwrap();

        let status = repo.status_file(Path::new("hello.txt")).unwrap();
        assert_eq!(status, git2::Status::INDEX_DELETED);
    }

    #[test]
    fn discard_restores_file() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo_with_commit(tmp.path());

        let file_path = tmp.path().join("hello.txt");
        fs::write(&file_path, "totally different content\n").unwrap();

        discard_file_changes(&repo, "hello.txt").unwrap();

        let content = fs::read_to_string(&file_path).unwrap();
        assert_eq!(content.replace("\r\n", "\n"), "hello world\n");
    }

    #[test]
    fn discard_paths_leaves_the_files_as_head_has_them() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo_with_commit(tmp.path());
        let dir = tmp.path();
        // A second committed file, to delete from the working tree.
        fs::write(dir.join("gone.txt"), "committed\n").unwrap();
        stage_file(&repo, "gone.txt").unwrap();
        {
            let mut index = repo.index().unwrap();
            let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
            let head = repo.head().unwrap().peel_to_commit().unwrap();
            let sig = git2::Signature::now("Test", "test@test.com").unwrap();
            repo.commit(Some("HEAD"), &sig, &sig, "second", &tree, &[&head])
                .unwrap();
        }

        // Partly staged: one change staged, another on top in the work tree.
        fs::write(dir.join("hello.txt"), "staged\n").unwrap();
        stage_file(&repo, "hello.txt").unwrap();
        fs::write(dir.join("hello.txt"), "staged and more\n").unwrap();
        fs::remove_file(dir.join("gone.txt")).unwrap();
        fs::write(dir.join("untracked.txt"), "new\n").unwrap();
        fs::create_dir(dir.join("sub")).unwrap();
        fs::write(dir.join("sub/added.txt"), "new\n").unwrap();
        stage_file(&repo, "sub/added.txt").unwrap();
        fs::write(dir.join("kept.txt"), "not selected\n").unwrap();

        let paths: Vec<String> = ["hello.txt", "gone.txt", "untracked.txt", "sub/added.txt"]
            .into_iter()
            .map(String::from)
            .collect();
        discard_paths(&repo, &paths).unwrap();

        let read = |p: &str| {
            fs::read_to_string(dir.join(p))
                .unwrap()
                .replace("\r\n", "\n")
        };
        assert_eq!(read("hello.txt"), "hello world\n");
        assert_eq!(read("gone.txt"), "committed\n");
        assert!(!dir.join("untracked.txt").exists());
        assert!(!dir.join("sub/added.txt").exists());
        // Only the unselected file is left changed.
        let statuses = repo.statuses(None).unwrap();
        let changed: Vec<_> = statuses
            .iter()
            .filter_map(|s| s.path().ok().map(String::from))
            .collect();
        assert_eq!(changed, ["kept.txt"]);
    }

    #[test]
    fn discard_paths_works_before_the_first_commit() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = Repository::init(tmp.path()).unwrap();
        fs::write(tmp.path().join("a.txt"), "a\n").unwrap();
        fs::write(tmp.path().join("b.txt"), "b\n").unwrap();
        stage_file(&repo, "a.txt").unwrap();

        discard_paths(&repo, &["a.txt".into(), "b.txt".into()]).unwrap();

        assert!(!tmp.path().join("a.txt").exists());
        assert!(!tmp.path().join("b.txt").exists());
        assert!(repo.index().unwrap().is_empty());
    }

    #[test]
    fn discard_paths_leaves_directories_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo_with_commit(tmp.path());
        Repository::init(tmp.path().join("vendor")).unwrap();

        discard_paths(&repo, &["vendor/".into()]).unwrap();

        assert!(tmp.path().join("vendor/.git").exists());
    }

    #[test]
    fn untracking_keeps_the_file_and_stages_its_deletion() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo_with_commit(tmp.path());
        fs::write(tmp.path().join("hello.txt"), "changed\n").unwrap();
        fs::write(tmp.path().join(".gitignore"), "/hello.txt\n").unwrap();

        // Not in the index: skipped.
        untrack_files(&repo, &["hello.txt".into(), "missing.txt".into()]).unwrap();

        assert!(tmp.path().join("hello.txt").exists());
        let status = repo.status_file(Path::new("hello.txt")).unwrap();
        assert_eq!(status, git2::Status::INDEX_DELETED | git2::Status::IGNORED);
        let unstaged = crate::features::diff::get_working_dir_file_list(&repo).unwrap();
        assert!(unstaged.iter().all(|e| e.display_path() != "hello.txt"));
    }

    #[test]
    fn discard_rejects_nul_path_without_touching_other_files() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = init_repo_with_commit(tmp.path());
        let file_path = tmp.path().join("hello.txt");
        fs::write(&file_path, "uncommitted changes\n").unwrap();

        assert!(discard_file_changes(&repo, "bad\0path").is_err());
        assert_eq!(
            fs::read_to_string(file_path).unwrap(),
            "uncommitted changes\n"
        );
    }

    #[test]
    fn stage_and_unstage_on_empty_repo() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = Repository::init(tmp.path()).unwrap();

        // Create a new file in an empty repo (no HEAD yet)
        fs::write(tmp.path().join("new.txt"), "brand new\n").unwrap();

        stage_file(&repo, "new.txt").unwrap();

        // Verify it's in the index
        let index = repo.index().unwrap();
        assert!(index.get_path(Path::new("new.txt"), 0).is_some());

        // Unstage it (no HEAD path)
        unstage_file(&repo, "new.txt").unwrap();

        let index2 = repo.index().unwrap();
        assert!(index2.get_path(Path::new("new.txt"), 0).is_none());
    }
}
