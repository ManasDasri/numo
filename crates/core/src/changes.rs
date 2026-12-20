use std::{
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::folder::{Folder, refuse};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum Change {
    Move { from: String, to: String },
    Write { path: String, content: String },
}

impl Change {
    fn paths(&self) -> Vec<&str> {
        match self {
            Self::Move { from, to } => vec![from, to],
            Self::Write { path, .. } => vec![path],
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Batch {
    pub summary: String,
    pub changes: Vec<Change>,
    pub undone: bool,
    applied: Vec<Applied>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
struct Applied {
    now_at: PathBuf,
    was_at: Option<PathBuf>,
    backup: Option<PathBuf>,
    made_folders: Vec<PathBuf>,
    // Tells Numo whether anyone touched the file after it did.
    fingerprint: String,
}

// Checks every path before the user is asked to approve anything.
pub fn check(folder: &Folder, changes: &[Change]) -> io::Result<()> {
    if changes.is_empty() {
        return Err(io::Error::other("there are no changes in this list"));
    }
    let mut seen: Vec<PathBuf> = Vec::new();
    for path in changes.iter().flat_map(Change::paths) {
        let full = folder.target(path)?;
        if seen.iter().any(|other| other.starts_with(&full) || full.starts_with(other)) {
            return Err(io::Error::other(format!("{path} is changed twice, so split this in two")));
        }
        seen.push(full);
    }
    Ok(())
}

// All of it happens or none of it does.
pub fn apply(
    folder: &Folder,
    backups: &Path,
    summary: &str,
    changes: Vec<Change>,
) -> io::Result<Batch> {
    check(folder, &changes)?;
    let mut batch =
        Batch { summary: summary.into(), changes: Vec::new(), undone: false, applied: Vec::new() };
    for change in changes {
        let backup = backups.join(batch.applied.len().to_string());
        match make(folder, &backup, &change) {
            Ok(applied) => {
                batch.applied.push(applied);
                batch.changes.push(change);
            }
            Err(error) => {
                undo(&mut batch, backups)?;
                return Err(error);
            }
        }
    }
    Ok(batch)
}

fn make(folder: &Folder, backup: &Path, change: &Change) -> io::Result<Applied> {
    match change {
        Change::Move { from, to } => {
            let source = folder.existing(from)?;
            let target = folder.target(to)?;
            if target.exists() {
                return Err(io::Error::other(format!("{to} already exists")));
            }
            let made_folders = make_parents(&target)?;
            if let Err(error) = fs::rename(&source, &target) {
                remove_empty(&made_folders);
                return Err(error);
            }
            let fingerprint = fingerprint(&target)?;
            Ok(Applied {
                now_at: target,
                was_at: Some(source),
                backup: None,
                made_folders,
                fingerprint,
            })
        }
        Change::Write { path, content } => {
            let target = folder.target(path)?;
            if target.is_dir() {
                return Err(refuse("that's a folder"));
            }
            let replaces = target.exists();
            if replaces {
                fs::create_dir_all(backup.parent().unwrap_or(backup))?;
                fs::copy(&target, backup)?;
            }
            let made_folders = make_parents(&target)?;
            fs::write(&target, content)?;
            let fingerprint = fingerprint(&target)?;
            let backup = replaces.then(|| backup.to_path_buf());
            Ok(Applied { now_at: target, was_at: None, backup, made_folders, fingerprint })
        }
    }
}

pub fn undo(batch: &mut Batch, backups: &Path) -> io::Result<()> {
    if batch.undone {
        return Ok(());
    }
    // Look at everything first, so a refusal never leaves the job half undone.
    for applied in &batch.applied {
        let name = applied.now_at.file_name().unwrap_or_default().to_string_lossy();
        if fingerprint(&applied.now_at).ok().as_ref() != Some(&applied.fingerprint) {
            return Err(io::Error::other(format!(
                "{name} has changed since, so nothing was undone"
            )));
        }
        if let Some(was_at) = applied.was_at.as_ref().filter(|was_at| was_at.exists()) {
            let taken = was_at.file_name().unwrap_or_default().to_string_lossy();
            return Err(io::Error::other(format!(
                "another {taken} is there now, so nothing was undone"
            )));
        }
    }
    for (index, applied) in batch.applied.iter().enumerate().rev() {
        match (&applied.was_at, &applied.backup) {
            (Some(was_at), _) => {
                fs::create_dir_all(was_at.parent().unwrap_or(was_at))?;
                fs::rename(&applied.now_at, was_at)?;
            }
            (None, Some(backup)) => _ = fs::copy(backup, &applied.now_at)?,
            (None, None) => {
                // A new file is kept in backups rather than deleted for good.
                fs::create_dir_all(backups)?;
                fs::copy(&applied.now_at, backups.join(format!("undone-{index}")))?;
                fs::remove_file(&applied.now_at)?;
            }
        }
        remove_empty(&applied.made_folders);
    }
    batch.undone = true;
    Ok(())
}

fn make_parents(target: &Path) -> io::Result<Vec<PathBuf>> {
    let missing = target.ancestors().skip(1).take_while(|parent| !parent.exists());
    let mut missing: Vec<PathBuf> = missing.map(Path::to_path_buf).collect();
    missing.reverse();
    for folder in &missing {
        fs::create_dir(folder)?;
    }
    Ok(missing)
}

fn remove_empty(folders: &[PathBuf]) {
    for folder in folders.iter().rev() {
        _ = fs::remove_dir(folder);
    }
}

fn fingerprint(path: &Path) -> io::Result<String> {
    let file = fs::symlink_metadata(path)?;
    Ok(format!("{}-{}-{}.{}", file.ino(), file.len(), file.mtime(), file.mtime_nsec()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::tests::scratch;

    fn mv(from: &str, to: &str) -> Change {
        Change::Move { from: from.into(), to: to.into() }
    }

    fn write(path: &str, content: &str) -> Change {
        Change::Write { path: path.into(), content: content.into() }
    }

    #[test]
    fn a_batch_applies_and_undoes_as_one() {
        let base = scratch("batch");
        let (root, backups) = (base.join("picked"), base.join("backups"));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.txt"), "a").unwrap();
        fs::write(root.join("totals.csv"), "old").unwrap();
        let folder = Folder::open(&root).unwrap();
        let before = folder.list("").unwrap();

        let changes = vec![
            mv("a.txt", "2026/march/a.txt"),
            write("totals.csv", "new"),
            write("note.md", "hi"),
        ];
        let mut batch = apply(&folder, &backups, "Tidy up", changes).unwrap();
        assert_eq!(fs::read_to_string(root.join("2026/march/a.txt")).unwrap(), "a");
        assert_eq!(fs::read_to_string(root.join("totals.csv")).unwrap(), "new");

        undo(&mut batch, &backups).unwrap();
        assert!(batch.undone);
        assert_eq!(folder.list("").unwrap(), before);
        assert_eq!(fs::read_to_string(root.join("totals.csv")).unwrap(), "old");
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_failed_batch_leaves_nothing_behind() {
        let base = scratch("failed");
        let (root, backups) = (base.join("picked"), base.join("backups"));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.txt"), "a").unwrap();
        fs::write(root.join("b.txt"), "b").unwrap();
        let folder = Folder::open(&root).unwrap();
        let before = folder.list("").unwrap();

        let gone = vec![mv("a.txt", "new/a.txt"), mv("missing.txt", "new/b.txt")];
        let twice = vec![mv("a.txt", "new/a.txt"), mv("b.txt", "new/a.txt")];
        let taken = vec![write("c.txt", "c"), mv("a.txt", "b.txt")];
        for batch in [gone, twice, taken, vec![]] {
            assert!(apply(&folder, &backups, "", batch).is_err());
            assert_eq!(folder.list("").unwrap(), before);
        }

        for bad in ["../out.txt", "/tmp/out.txt", ".zshrc"] {
            assert!(
                apply(&folder, &backups, "", vec![mv("a.txt", "c.txt"), write(bad, "x")]).is_err()
            );
            assert_eq!(folder.list("").unwrap(), before);
        }
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn undo_never_overwrites_newer_work() {
        let base = scratch("newer");
        let (root, backups) = (base.join("picked"), base.join("backups"));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a.txt"), "a").unwrap();
        let folder = Folder::open(&root).unwrap();

        let changes = vec![mv("a.txt", "b.txt"), write("sheet.csv", "1")];
        let mut batch = apply(&folder, &backups, "", changes).unwrap();
        fs::write(root.join("sheet.csv"), "edited by the user").unwrap();
        assert!(undo(&mut batch, &backups).is_err());
        assert!(root.join("b.txt").exists() && !batch.undone);
        assert_eq!(fs::read_to_string(root.join("sheet.csv")).unwrap(), "edited by the user");
        fs::remove_dir_all(base).unwrap();
    }
}
