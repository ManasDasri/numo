#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
#[cfg(windows)]
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::{
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    folder::{Folder, refuse},
    record::Backups,
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum Change {
    Move { from: String, to: String },
    Write { path: String, content: String },
    Edit { path: String, edits: Vec<Swap> },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Swap {
    pub find: String,
    pub replace: String,
}

impl Change {
    fn paths(&self) -> Vec<&str> {
        match self {
            Self::Move { from, to } => vec![from, to],
            Self::Write { path, .. } | Self::Edit { path, .. } => vec![path],
        }
    }

    // What goes and what comes in its place, for the user to look over.
    pub fn diff(&self, folder: &Path) -> Vec<(String, String)> {
        match self {
            Self::Move { .. } => Vec::new(),
            Self::Write { path, content } => {
                let old = fs::read(folder.join(path)).unwrap_or_default();
                vec![changed_lines(&String::from_utf8_lossy(&old), content)]
            }
            Self::Edit { path, edits } => {
                let mut text = fs::read_to_string(folder.join(path)).unwrap_or_default();
                let lines = |edit: &Swap| {
                    let before = std::mem::take(&mut text);
                    text = before.replacen(edit.find.as_str(), &edit.replace, 1);
                    changed_lines(&before, &text)
                };
                edits.iter().map(lines).collect()
            }
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Batch {
    pub summary: String,
    pub changes: Vec<Change>,
    pub undone: bool,
    applied: Vec<Applied>,
    // The change being made right now, kept in the journal in case Numo closes halfway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    doing: Option<(Change, Applied)>,
}

// Saves a batch's progress somewhere safe before and after each change to the user's files.
pub type Journal<'a> = &'a dyn Fn(&Batch) -> io::Result<()>;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
struct Applied {
    now_at: PathBuf,
    was_at: Option<PathBuf>,
    // Its number among this batch's backups.
    backup: Option<usize>,
    made_folders: Vec<PathBuf>,
    // Tells Numo whether anyone touched the file after it did.
    fingerprint: String,
    // What a written file will hold, so after a crash Numo can tell whether the write happened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expect: Option<String>,
}

// Leaves out the lines that are the same at the start and the end.
fn changed_lines(old: &str, new: &str) -> (String, String) {
    let (mut old, mut new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let same = old.iter().zip(&new).take_while(|(old, new)| old == new).count();
    (old, new) = (old.split_off(same), new.split_off(same));
    let same = old.iter().rev().zip(new.iter().rev()).take_while(|(old, new)| old == new).count();
    old.truncate(old.len() - same);
    new.truncate(new.len() - same);
    (old.join("\n"), new.join("\n"))
}

fn edited(file: &Path, edits: &[Swap]) -> io::Result<String> {
    let mut text = fs::read_to_string(file)?;
    for Swap { find, replace } in edits {
        // More than one match would leave it to chance which one changes.
        match text.matches(find.as_str()).count() {
            1 if !find.is_empty() => text = text.replacen(find.as_str(), replace, 1),
            found => {
                let start: String = find.chars().take(60).collect();
                return Err(io::Error::other(format!(
                    "\"{start}\" is in the file {found} times, and it has to be there exactly once"
                )));
            }
        }
    }
    Ok(text)
}

// What every path held when the user was shown the changes. An approval is for exactly that.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen(Vec<(PathBuf, Option<String>)>);

fn look(path: &Path) -> io::Result<Option<String>> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
        Ok(found) if found.is_file() => {
            let sum = Sha256::digest(fs::read(path)?);
            Ok(Some(sum.iter().map(|byte| format!("{byte:02x}")).collect()))
        }
        Ok(_) => fingerprint(path).map(Some),
    }
}

// Checks every path and edit before the user is asked to approve anything.
pub fn check(folder: &Folder, changes: &[Change]) -> io::Result<Seen> {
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
    for change in changes {
        if let Change::Edit { path, edits } = change {
            edited(&folder.existing(path)?, edits)?;
        }
        if let Change::Write { path, .. } | Change::Edit { path, .. } = change {
            writable(&folder.target(path)?)?;
        }
    }
    let looked = seen.into_iter().map(|path| look(&path).map(|held| (path, held)));
    Ok(Seen(looked.collect::<io::Result<_>>()?))
}

// All of it happens or none of it does, and only to files just as the user saw them.
pub fn apply(
    folder: &Folder,
    backups: &Backups,
    summary: &str,
    changes: Vec<Change>,
    seen: &Seen,
    journal: Journal,
) -> io::Result<Batch> {
    let now = check(folder, &changes)?;
    if let Some(((path, _), _)) = now.0.iter().zip(&seen.0).find(|(now, then)| now != then) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        return Err(io::Error::other(format!(
            "{name} changed after the user was shown this, so look at it again and ask afresh"
        )));
    }
    let mut batch = Batch {
        summary: summary.into(),
        changes: Vec::new(),
        undone: false,
        applied: Vec::new(),
        doing: None,
    };
    for change in changes {
        let about_to = |planned: &Applied| {
            let mut journal_batch = batch.clone();
            journal_batch.doing = Some((change.clone(), planned.clone()));
            journal(&journal_batch)
        };
        let made = make(folder, backups, batch.applied.len(), &change, &about_to);
        match made.and_then(|applied| {
            batch.applied.push(applied);
            batch.changes.push(change);
            journal(&batch)
        }) {
            Ok(()) => {}
            Err(error) => {
                let undone = undo(&mut batch, backups);
                _ = journal(&batch);
                undone?;
                return Err(error);
            }
        }
    }
    Ok(batch)
}

impl Batch {
    // How many changes really happened and haven't been put back.
    pub fn made(&self) -> usize {
        if self.undone { 0 } else { self.applied.len() }
    }
}

// After Numo closed halfway through a batch: keeps what really happened, so it can be undone,
// and never makes a change a second time.
pub fn recover(batch: &mut Batch) {
    let Some((change, mut doing)) = batch.doing.take() else { return };
    let happened = match (&doing.was_at, &doing.expect) {
        (Some(was_at), _) => doing.now_at.exists() && !was_at.exists(),
        (None, Some(expect)) => look(&doing.now_at).ok().flatten().as_ref() == Some(expect),
        (None, None) => false,
    };
    match fingerprint(&doing.now_at).ok().filter(|_| happened) {
        Some(fingerprint) => {
            doing.fingerprint = fingerprint;
            batch.applied.push(doing);
            batch.changes.push(change);
        }
        None => remove_empty(&doing.made_folders),
    }
}

fn make(
    folder: &Folder,
    backups: &Backups,
    number: usize,
    change: &Change,
    about_to: &dyn Fn(&Applied) -> io::Result<()>,
) -> io::Result<Applied> {
    match change {
        Change::Move { from, to } => {
            let source = folder.existing(from)?;
            let target = folder.target(to)?;
            if target.exists() {
                return Err(io::Error::other(format!("{to} already exists")));
            }
            direct(&target)?;
            let made_folders = make_parents(&target)?;
            let mut applied = Applied {
                now_at: target,
                was_at: Some(source),
                backup: None,
                made_folders,
                fingerprint: String::new(),
                expect: None,
            };
            let (source, target) = (applied.was_at.as_ref().unwrap(), &applied.now_at);
            // Journal first and check last, right before the move.
            let moved =
                about_to(&applied).and_then(|()| direct(source)).and_then(|()| direct(target));
            if let Err(error) = moved.and_then(|()| fs::rename(source, target)) {
                remove_empty(&applied.made_folders);
                return Err(error);
            }
            applied.fingerprint = fingerprint(&applied.now_at)?;
            Ok(applied)
        }
        Change::Write { path, .. } | Change::Edit { path, .. } => {
            let target = folder.target(path)?;
            if target.is_dir() {
                return Err(refuse("that's a folder"));
            }
            let content = match change {
                Change::Edit { edits, .. } => &edited(&target, edits)?,
                Change::Write { content, .. } => content,
                Change::Move { .. } => unreachable!(),
            };
            let replaces = target.exists();
            if replaces {
                backups.keep(number, &fs::read(&target)?)?;
            }
            direct(&target)?;
            let made_folders = make_parents(&target)?;
            let sum = Sha256::digest(content.as_bytes());
            let mut applied = Applied {
                now_at: target,
                was_at: None,
                backup: replaces.then_some(number),
                made_folders,
                fingerprint: String::new(),
                expect: Some(sum.iter().map(|byte| format!("{byte:02x}")).collect()),
            };
            let written = about_to(&applied)
                .and_then(|()| direct(&applied.now_at))
                .and_then(|()| replace(&applied.now_at, content.as_bytes()));
            if let Err(error) = written {
                remove_empty(&applied.made_folders);
                return Err(error);
            }
            applied.fingerprint = fingerprint(&applied.now_at)?;
            Ok(applied)
        }
    }
}

pub fn undo(batch: &mut Batch, backups: &Backups) -> io::Result<()> {
    if batch.undone {
        return Ok(());
    }
    // Look at everything first, so a refusal never leaves the job half undone.
    for applied in &batch.applied {
        let name = applied.now_at.file_name().unwrap_or_default().to_string_lossy();
        direct(&applied.now_at)?;
        if let Some(was_at) = &applied.was_at {
            direct(was_at)?;
        }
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
        direct(&applied.now_at)?;
        if let Some(was_at) = &applied.was_at {
            direct(was_at)?;
        }
        match (&applied.was_at, &applied.backup) {
            (Some(was_at), _) => {
                fs::create_dir_all(was_at.parent().unwrap_or(was_at))?;
                fs::rename(&applied.now_at, was_at)?;
            }
            (None, Some(number)) => replace(&applied.now_at, &backups.get(*number)?)?,
            (None, None) => {
                // A new file is kept in backups rather than deleted for good.
                backups.keep(index, &fs::read(&applied.now_at)?)?;
                fs::remove_file(&applied.now_at)?;
            }
        }
        remove_empty(&applied.made_folders);
    }
    batch.undone = true;
    Ok(())
}

// Every folder on the way is a real one. A link swapped in could lead the change somewhere else.
fn direct(path: &Path) -> io::Result<()> {
    let parent = path.ancestors().skip(1).find(|parent| parent.exists()).unwrap_or(path);
    if dunce::canonicalize(parent)? != parent {
        return Err(refuse(
            "a folder on the way is a link, and Numo doesn't follow links to change files",
        ));
    }
    Ok(())
}

// A swap could replace a file the user couldn't write to, so that's refused like a plain write.
fn writable(target: &Path) -> io::Result<()> {
    match fs::OpenOptions::new().write(true).custom_flags(NO_FOLLOW).open(target) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            Err(refuse("that file is read-only"))
        }
        opened => opened.map(|_| ()),
    }
}

// macOS's O_NOFOLLOW.
#[cfg(unix)]
const NO_FOLLOW: i32 = 0x0100;
// Windows's FILE_FLAG_OPEN_REPARSE_POINT, which opens a link itself, not what it points to.
#[cfg(windows)]
const NO_FOLLOW: u32 = 0x0020_0000;

// Writes beside the file and swaps it in, so a crash leaves the old file or the new one, never
// half of each. A swap replaces a link rather than writing through it.
fn replace(target: &Path, content: &[u8]) -> io::Result<()> {
    writable(target)?;
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let temp = target.with_file_name(format!(".{name}.numo-{}", std::process::id()));
    #[cfg(unix)]
    let mode = fs::metadata(target).map_or(0o644, |old| old.permissions().mode() & 0o777);
    let written = (|| {
        // Private until it's whole, then given the old file's permissions.
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&temp)?;
        file.write_all(content)?;
        #[cfg(unix)]
        file.set_permissions(fs::Permissions::from_mode(mode))?;
        file.sync_all()?;
        drop(file);
        swap(&temp, target)
    })();
    if written.is_err() {
        _ = fs::remove_file(&temp);
    }
    written
}

#[cfg(unix)]
fn swap(temp: &Path, target: &Path) -> io::Result<()> {
    fs::rename(temp, target)
}

// ReplaceFileW keeps the old file's permissions and attributes, which a plain rename would lose.
#[cfg(windows)]
fn swap(temp: &Path, target: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;
    if !target.exists() {
        return fs::rename(temp, target);
    }
    let wide = |path: &Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let (old, new) = (wide(target), wide(temp));
    let none: *const u16 = std::ptr::null();
    // SAFETY: both are NUL-terminated paths that outlive the call, and the rest may be null.
    let done =
        unsafe { ReplaceFileW(old.as_ptr(), new.as_ptr(), none, 0, none.cast(), none.cast()) };
    if done == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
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

#[cfg(unix)]
fn fingerprint(path: &Path) -> io::Result<String> {
    let file = fs::symlink_metadata(path)?;
    Ok(format!("{}-{}-{}.{}", file.ino(), file.len(), file.mtime(), file.mtime_nsec()))
}

// ponytail: stable Rust has no file id on Windows, so this goes by size and time alone.
#[cfg(windows)]
fn fingerprint(path: &Path) -> io::Result<String> {
    let file = fs::symlink_metadata(path)?;
    Ok(format!("{}-{}", file.len(), file.last_write_time()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{folder::tests::scratch, record::Record};

    // Applied just as shown, with nothing touched in between.
    fn shown(
        folder: &Folder,
        backups: &Backups,
        summary: &str,
        changes: Vec<Change>,
    ) -> io::Result<Batch> {
        let seen = check(folder, &changes)?;
        apply(folder, backups, summary, changes, &seen, &|_| Ok(()))
    }

    fn mv(from: &str, to: &str) -> Change {
        Change::Move { from: from.into(), to: to.into() }
    }

    fn write(path: &str, content: &str) -> Change {
        Change::Write { path: path.into(), content: content.into() }
    }

    #[test]
    fn a_batch_applies_and_undoes_as_one() {
        let base = scratch("batch");
        let root = base.join("picked");
        fs::create_dir_all(&root).unwrap();
        let record = Record::open(&base.join("numo.db"), &"ab".repeat(32)).unwrap();
        let backups = Backups { record: &record, bot: 0, line: 0 };
        fs::write(root.join("a.txt"), "a").unwrap();
        fs::write(root.join("totals.csv"), "old").unwrap();
        let folder = Folder::open(&root).unwrap();
        let before = folder.list("", 1).unwrap();

        let changes = vec![
            mv("a.txt", "2026/march/a.txt"),
            write("totals.csv", "new"),
            write("note.md", "hi"),
        ];
        let mut batch = shown(&folder, &backups, "Tidy up", changes).unwrap();
        assert_eq!(fs::read_to_string(root.join("2026/march/a.txt")).unwrap(), "a");
        assert_eq!(fs::read_to_string(root.join("totals.csv")).unwrap(), "new");

        undo(&mut batch, &backups).unwrap();
        assert!(batch.undone);
        assert_eq!(folder.list("", 1).unwrap(), before);
        assert_eq!(fs::read_to_string(root.join("totals.csv")).unwrap(), "old");
        drop(record);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn an_edit_has_to_match_exactly_once() {
        let base = scratch("edit");
        let root = base.join("picked");
        fs::create_dir_all(&root).unwrap();
        let code = "fn a() {\n    1\n}\nfn b() {\n    2\n}\n";
        fs::write(root.join("lib.rs"), code).unwrap();
        let record = Record::open(&base.join("numo.db"), &"ab".repeat(32)).unwrap();
        let backups = Backups { record: &record, bot: 0, line: 0 };
        let folder = Folder::open(&root).unwrap();
        let edit = |swaps: &[(&str, &str)]| Change::Edit {
            path: "lib.rs".into(),
            edits: swaps
                .iter()
                .map(|(find, replace)| Swap { find: (*find).into(), replace: (*replace).into() })
                .collect(),
        };

        for bad in ["}", "nowhere", ""] {
            assert!(check(&folder, &[edit(&[(bad, "x")])]).is_err(), "{bad:?}");
        }
        let good = edit(&[("fn a() {\n    1\n", "fn a() {\n    10\n"), ("2", "20")]);
        let whole_lines = [("    1", "    10"), ("    2", "    20")];
        assert_eq!(good.diff(&root), whole_lines.map(|(old, new)| (old.into(), new.into())));
        let mut batch = shown(&folder, &backups, "", vec![good]).unwrap();
        let now = || fs::read_to_string(root.join("lib.rs")).unwrap();
        assert_eq!(now(), "fn a() {\n    10\n}\nfn b() {\n    20\n}\n");
        undo(&mut batch, &backups).unwrap();
        assert_eq!(now(), code);
        drop(record);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_failed_batch_leaves_nothing_behind() {
        let base = scratch("failed");
        let root = base.join("picked");
        fs::create_dir_all(&root).unwrap();
        let record = Record::open(&base.join("numo.db"), &"ab".repeat(32)).unwrap();
        let backups = Backups { record: &record, bot: 0, line: 0 };
        fs::write(root.join("a.txt"), "a").unwrap();
        fs::write(root.join("b.txt"), "b").unwrap();
        let folder = Folder::open(&root).unwrap();
        let before = folder.list("", 1).unwrap();

        let gone = vec![mv("a.txt", "new/a.txt"), mv("missing.txt", "new/b.txt")];
        let twice = vec![mv("a.txt", "new/a.txt"), mv("b.txt", "new/a.txt")];
        let taken = vec![write("c.txt", "c"), mv("a.txt", "b.txt")];
        for batch in [gone, twice, taken, vec![]] {
            assert!(shown(&folder, &backups, "", batch).is_err());
            assert_eq!(folder.list("", 1).unwrap(), before);
        }

        for bad in ["../out.txt", "/tmp/out.txt", ".zshrc"] {
            assert!(
                shown(&folder, &backups, "", vec![mv("a.txt", "c.txt"), write(bad, "x")]).is_err()
            );
            assert_eq!(folder.list("", 1).unwrap(), before);
        }
        drop(record);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn undo_never_overwrites_newer_work() {
        let base = scratch("newer");
        let root = base.join("picked");
        fs::create_dir_all(&root).unwrap();
        let record = Record::open(&base.join("numo.db"), &"ab".repeat(32)).unwrap();
        let backups = Backups { record: &record, bot: 0, line: 0 };
        fs::write(root.join("a.txt"), "a").unwrap();
        let folder = Folder::open(&root).unwrap();

        let changes = vec![mv("a.txt", "b.txt"), write("sheet.csv", "1")];
        let mut batch = shown(&folder, &backups, "", changes).unwrap();
        fs::write(root.join("sheet.csv"), "edited by the user").unwrap();
        assert!(undo(&mut batch, &backups).is_err());
        assert!(root.join("b.txt").exists() && !batch.undone);
        assert_eq!(fs::read_to_string(root.join("sheet.csv")).unwrap(), "edited by the user");
        drop(record);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn an_approval_is_only_for_what_was_shown() {
        let base = scratch("shown");
        let root = base.join("picked");
        fs::create_dir_all(&root).unwrap();
        let record = Record::open(&base.join("numo.db"), &"ab".repeat(32)).unwrap();
        let backups = Backups { record: &record, bot: 0, line: 0 };
        fs::write(root.join("totals.csv"), "old").unwrap();
        let folder = Folder::open(&root).unwrap();

        let changes = vec![write("totals.csv", "new"), write("note.md", "hi")];
        let seen = check(&folder, &changes).unwrap();
        fs::write(root.join("totals.csv"), "the user's own edit").unwrap();
        let refused =
            apply(&folder, &backups, "", changes.clone(), &seen, &|_| Ok(())).unwrap_err();
        assert!(refused.to_string().contains("totals.csv changed"), "{refused}");
        assert_eq!(fs::read_to_string(root.join("totals.csv")).unwrap(), "the user's own edit");
        assert!(!root.join("note.md").exists());

        let seen = check(&folder, &changes).unwrap();
        fs::write(root.join("note.md"), "made meanwhile").unwrap();
        assert!(
            apply(&folder, &backups, "", changes.clone(), &seen, &|_| Ok(())).is_err(),
            "a file appeared"
        );
        assert_eq!(fs::read_to_string(root.join("note.md")).unwrap(), "made meanwhile");

        let seen = check(&folder, &changes).unwrap();
        apply(&folder, &backups, "", changes, &seen, &|_| Ok(())).unwrap();
        assert_eq!(fs::read_to_string(root.join("totals.csv")).unwrap(), "new");
        drop(record);
        fs::remove_dir_all(base).unwrap();
    }

    // ponytail: Unix only, for its file modes. A Windows twin waits until links matter there.
    #[cfg(unix)]
    #[test]
    fn changes_never_go_through_links() {
        use std::os::unix::fs::symlink;
        let base = scratch("links");
        let (root, away) = (base.join("picked"), base.join("away"));
        fs::create_dir_all(root.join("real")).unwrap();
        fs::create_dir_all(&away).unwrap();
        let record = Record::open(&base.join("numo.db"), &"ab".repeat(32)).unwrap();
        let backups = Backups { record: &record, bot: 0, line: 0 };
        symlink(root.join("real"), root.join("link")).unwrap();
        fs::write(root.join("sheet.csv"), "old").unwrap();
        fs::set_permissions(root.join("sheet.csv"), fs::Permissions::from_mode(0o600)).unwrap();
        let folder = Folder::open(&root).unwrap();

        assert!(shown(&folder, &backups, "", vec![write("link/x.txt", "x")]).is_err());
        assert!(!root.join("real/x.txt").exists());

        let changes = vec![write("sheet.csv", "new"), write("sub/made.txt", "made")];
        let mut batch = shown(&folder, &backups, "", changes).unwrap();
        let mode = fs::metadata(root.join("sheet.csv")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "a rewritten file keeps its permissions");
        let names = fs::read_dir(&root).unwrap().map(|entry| entry.unwrap().file_name());
        assert!(names.into_iter().all(|name| !name.to_string_lossy().contains(".numo-")));

        fs::write(root.join("locked.txt"), "keep").unwrap();
        fs::set_permissions(root.join("locked.txt"), fs::Permissions::from_mode(0o444)).unwrap();
        let refused = check(&folder, &[write("locked.txt", "x")]).unwrap_err();
        assert!(refused.to_string().contains("read-only"), "{refused}");
        assert!(replace(&root.join("locked.txt"), b"x").is_err());
        assert_eq!(fs::read_to_string(root.join("locked.txt")).unwrap(), "keep");

        fs::rename(root.join("sub"), base.join("moved")).unwrap();
        fs::rename(base.join("moved"), away.join("sub")).unwrap();
        symlink(away.join("sub"), root.join("sub")).unwrap();
        assert!(undo(&mut batch, &backups).is_err(), "a folder became a link to elsewhere");
        assert!(away.join("sub/made.txt").exists() && !batch.undone);
        assert_eq!(fs::read_to_string(root.join("sheet.csv")).unwrap(), "new");
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn after_a_crash_only_what_happened_is_kept() {
        let base = scratch("crash");
        let root = base.join("picked");
        fs::create_dir_all(&root).unwrap();
        let record = Record::open(&base.join("numo.db"), &"ab".repeat(32)).unwrap();
        let backups = Backups { record: &record, bot: 0, line: 0 };
        fs::write(root.join("a.txt"), "a").unwrap();
        fs::write(root.join("totals.csv"), "old").unwrap();
        let folder = Folder::open(&root).unwrap();
        let before = folder.list("", 1).unwrap();

        let changes = vec![mv("a.txt", "march/a.txt"), write("totals.csv", "new")];
        let seen = check(&folder, &changes).unwrap();
        let journal = std::cell::RefCell::new(Vec::new());
        let keep = |batch: &Batch| {
            record.save_journal(0, 0, batch)?;
            journal.borrow_mut().push(batch.clone());
            Ok(())
        };
        apply(&folder, &backups, "", changes, &seen, &keep).unwrap();
        let journal = journal.into_inner();
        assert_eq!(journal.len(), 4, "before and after each change");

        // Closed while writing totals.csv, after the write landed.
        let mut landed = journal[2].clone();
        recover(&mut landed);
        assert_eq!(landed.made(), 2);
        assert_eq!(landed.changes.len(), 2);

        // Closed just before the write: only the move happened.
        let new = fs::read(root.join("totals.csv")).unwrap();
        fs::write(root.join("totals.csv"), "old").unwrap();
        let mut early = journal[2].clone();
        recover(&mut early);
        assert_eq!(early.made(), 1, "a write that never landed isn't counted");
        undo(&mut early, &backups).unwrap();
        assert_eq!(folder.list("", 1).unwrap(), before);
        assert_eq!(fs::read_to_string(root.join("totals.csv")).unwrap(), "old");
        assert_ne!(new, b"old");

        let (line, kept) = record.journal(0).unwrap().unwrap();
        assert_eq!((line, kept), (0, journal[3].clone()), "the journal holds the latest");
        record.end_journal(0).unwrap();
        assert!(record.journal(0).unwrap().is_none());
        drop(record);
        fs::remove_dir_all(base).unwrap();
    }
}
