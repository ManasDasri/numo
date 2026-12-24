use std::{
    env, fs, io,
    path::{Component, Path, PathBuf},
};

use ignore::WalkBuilder;

const MAX_LISTED: usize = 1000;
const MAX_FOUND: usize = 200;
const MAX_SEARCHED: u64 = 1_000_000;
// The app and system data in the user's home, which is never a bot's to work in.
#[cfg(not(windows))]
const SYSTEM: &str = "Library";
#[cfg(windows)]
const SYSTEM: &str = "AppData";

#[derive(Clone, Debug)]
pub struct Folder {
    root: PathBuf,
    // Other folders the user let this bot use, reached by their full path.
    more: Vec<PathBuf>,
}

impl Folder {
    pub fn open(root: &Path) -> io::Result<Self> {
        let root = dunce::canonicalize(root)?;
        if !root.is_dir() {
            return Err(refuse("that's a file, not a folder"));
        }
        let home = env::home_dir().and_then(|home| dunce::canonicalize(home).ok());
        let too_wide =
            home.is_some_and(|home| home.starts_with(&root) || root.starts_with(home.join(SYSTEM)));
        if too_wide || root.parent().is_none() {
            return Err(refuse("it holds too much of your Mac, so pick a folder inside it"));
        }
        Ok(Self { root, more: Vec::new() })
    }

    // Leaves out any that are gone or too wide.
    pub fn with(mut self, more: &[PathBuf]) -> Self {
        self.more = more.iter().filter_map(|path| Self::open(path).ok()).map(|f| f.root).collect();
        self
    }

    pub fn more(&self) -> &[PathBuf] {
        &self.more
    }

    // Numo's own space for a bot, which the rule above would refuse.
    pub(crate) fn private(root: &Path) -> io::Result<Self> {
        fs::create_dir_all(root)?;
        Ok(Self { root: dunce::canonicalize(root)?, more: Vec::new() })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn existing(&self, path: &str) -> io::Result<PathBuf> {
        let (root, path) = self.split(path)?;
        // Follows links before checking, so one can't lead out of the folder.
        let found = dunce::canonicalize(root.join(path))?;
        self.inside(found)
    }

    // A full path names one of the folders. Any other path is in the bot's own.
    fn split(&self, path: &str) -> io::Result<(&Path, PathBuf)> {
        let given = Path::new(path);
        if !given.is_absolute() {
            return Ok((&self.root, plain(path)?));
        }
        let root = self.roots().find(|root| given.starts_with(root)).ok_or_else(outside)?;
        Ok((root, plain(&given.strip_prefix(root).unwrap_or(given).to_string_lossy())?))
    }

    fn roots(&self) -> impl Iterator<Item = &Path> {
        std::iter::once(self.root.as_path()).chain(self.more.iter().map(PathBuf::as_path))
    }

    // For a path that may not exist yet: its nearest real parent must be inside.
    pub fn target(&self, path: &str) -> io::Result<PathBuf> {
        let (root, path) = self.split(path)?;
        if path.as_os_str().is_empty() {
            return Err(refuse("that's the folder itself"));
        }
        let full = root.join(path);
        let parent = full.ancestors().skip(1).find(|parent| parent.exists());
        self.inside(dunce::canonicalize(parent.unwrap_or(root))?)?;
        if full.symlink_metadata().is_ok_and(|found| found.is_symlink()) {
            return Err(refuse("that's a link, and Numo doesn't change links"));
        }
        // A short name such as PROGRA~1 could hide what a file really is, so go by its full one.
        #[cfg(windows)]
        if full.exists() {
            return self.inside(dunce::canonicalize(&full)?);
        }
        Ok(full)
    }

    fn inside(&self, path: PathBuf) -> io::Result<PathBuf> {
        let root = self.roots().find(|root| path.starts_with(root)).ok_or_else(outside)?;
        let within = path.strip_prefix(root).map_err(|_| outside())?;
        // Again, because a link can lead to a hidden file.
        plain(&within.to_string_lossy())?;
        Ok(path)
    }

    // A thousand at a time. Part 1 is the first thousand.
    pub fn list(&self, path: &str, part: usize) -> io::Result<String> {
        let part = part.max(1);
        let mut files: Vec<String> = self
            .walk(path)?
            .skip((part - 1) * MAX_LISTED)
            .take(MAX_LISTED + 1)
            .map(|(path, name)| match path.metadata() {
                Ok(found) if found.is_file() => format!("{name} ({} bytes)", found.len()),
                _ => format!("{name}/"),
            })
            .collect();
        if files.is_empty() {
            return Ok(if part == 1 {
                "This folder is empty.".into()
            } else {
                format!("There's no part {part}.")
            });
        }
        if files.len() > MAX_LISTED {
            files[MAX_LISTED] =
                format!("There are more. List part {} for the next {MAX_LISTED}.", part + 1);
        }
        Ok(files.join("\n"))
    }

    // Every line of plain text that has these words in it.
    pub fn search(&self, words: &str, path: &str) -> io::Result<String> {
        let words = words.to_lowercase();
        if words.trim().is_empty() {
            return Err(io::Error::other("there's nothing to search for"));
        }
        let mut found = Vec::new();
        for (path, name) in self.walk(path)? {
            let small =
                path.metadata().is_ok_and(|file| file.is_file() && file.len() < MAX_SEARCHED);
            let Some(text) =
                small.then(|| fs::read(&path).ok().and_then(crate::read::decode)).flatten()
            else {
                continue;
            };
            let hits =
                text.lines().enumerate().filter(|(_, line)| line.to_lowercase().contains(&words));
            found.extend(hits.map(|(number, line)| {
                let line: String = line.trim().chars().take(200).collect();
                format!("{name}:{}: {line}", number + 1)
            }));
            if found.len() > MAX_FOUND {
                found.truncate(MAX_FOUND);
                found.push(format!(
                    "Only the first {MAX_FOUND} are shown. Search for something narrower."
                ));
                break;
            }
        }
        if found.is_empty() { Ok("Nothing found.".into()) } else { Ok(found.join("\n")) }
    }

    // Leaves out hidden files, links, node_modules and whatever .gitignore names.
    fn walk(&self, path: &str) -> io::Result<impl Iterator<Item = (PathBuf, String)> + '_> {
        let walk = WalkBuilder::new(self.existing(path)?)
            .parents(false)
            .git_global(false)
            .git_exclude(false)
            .require_git(false)
            .sort_by_file_name(|a, b| a.cmp(b))
            .filter_entry(|entry| entry.file_name() != "node_modules")
            .build();
        Ok(walk.skip(1).flatten().filter(|entry| !entry.path_is_symlink()).map(|entry| {
            let name = entry.path().strip_prefix(&self.root).unwrap_or(entry.path());
            // Forward slashes everywhere, which Windows takes back as given.
            let name = name.display().to_string();
            #[cfg(windows)]
            let name = name.replace('\\', "/");
            (entry.path().to_path_buf(), name)
        }))
    }
}

// A folder only this user can open.
// ponytail: Windows gets no ACL of its own, relying on %APPDATA% being private to its user.
pub fn make_private(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

// Rejects "..", absolute paths and hidden files such as .git or .env.
fn plain(path: &str) -> io::Result<PathBuf> {
    let mut clean = PathBuf::new();
    for part in Path::new(path).components() {
        match part {
            Component::CurDir => {}
            Component::Normal(name) if name.to_string_lossy().starts_with('.') => {
                return Err(refuse("Numo leaves hidden files alone"));
            }
            // On Windows, a.txt:x names a hidden stream inside a.txt.
            Component::Normal(name) if cfg!(windows) && name.to_string_lossy().contains(':') => {
                return Err(refuse("Numo leaves hidden file streams alone"));
            }
            Component::Normal(name) => clean.push(name),
            _ => return Err(outside()),
        }
    }
    Ok(clean)
}

fn outside() -> io::Error {
    refuse("that's outside the folders the user picked")
}

pub fn refuse(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, reason)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn scratch(name: &str) -> PathBuf {
        let path = env::temp_dir().join(format!("numo-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        dunce::canonicalize(path).unwrap()
    }

    // Windows makes links only for admins or in developer mode, as CI runs.
    pub fn link(to: &Path, from: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, from).unwrap();
        #[cfg(windows)]
        if to.is_dir() {
            std::os::windows::fs::symlink_dir(to, from).unwrap();
        } else {
            std::os::windows::fs::symlink_file(to, from).unwrap();
        }
    }

    #[test]
    fn nothing_leads_out_of_the_folder() {
        let base = scratch("folder");
        let root = base.join("picked");
        fs::create_dir_all(root.join("bills")).unwrap();
        fs::write(root.join("a.txt"), "hi").unwrap();
        fs::write(root.join(".env"), "KEY=1").unwrap();
        fs::write(base.join("secret.txt"), "no").unwrap();
        link(&base, &root.join("escape"));
        link(&base.join("secret.txt"), &root.join("link.txt"));
        link(&root.join(".env"), &root.join("notes.txt"));
        fs::create_dir(root.join(".git")).unwrap();
        link(&root.join(".git"), &root.join("code"));
        let folder = Folder::open(&root).unwrap();

        assert!(folder.existing("notes.txt").is_err() && folder.existing("code").is_err());
        assert!(folder.target("code/config").is_err());
        assert_eq!(folder.list("", 1).unwrap(), "a.txt (2 bytes)\nbills/");
        for bad in
            ["..", "bills/../../secret.txt", "/etc/hosts", "escape/secret.txt", "link.txt", ".env"]
        {
            assert!(folder.existing(bad).is_err(), "read {bad}");
            assert!(folder.target(bad).is_err(), "write {bad}");
        }
        assert!(folder.target("escape/new/deep.txt").is_err());
        assert!(folder.target("new/deep/file.txt").is_ok());
        fs::remove_dir_all(base).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_streams_and_short_names_stay_inside() {
        let root = scratch("streams");
        fs::write(root.join("a.txt"), "hi").unwrap();
        fs::write(root.join(".env"), "KEY=1").unwrap();
        let folder = Folder::open(&root).unwrap();
        for bad in ["a.txt:secret", "a.txt::$DATA", "c:a.txt"] {
            assert!(folder.existing(bad).is_err(), "read {bad}");
            assert!(folder.target(bad).is_err(), "write {bad}");
        }
        assert_eq!(folder.target("a.txt").unwrap(), root.join("a.txt"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_code_folder_is_listed_and_searched_without_the_noise() {
        let root = scratch("code");
        for (path, text) in [
            (".gitignore", "target/\n*.log"),
            (".env", "KEY=find me"),
            ("src/main.rs", "fn main() {\n    Find_Me();\n}"),
            ("target/out.rs", "find_me"),
            ("node_modules/x/index.js", "find_me"),
            ("run.log", "find_me"),
        ] {
            fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
            fs::write(root.join(path), text).unwrap();
        }
        let folder = Folder::open(&root).unwrap();
        assert_eq!(folder.list("", 1).unwrap(), "src/\nsrc/main.rs (28 bytes)");
        assert_eq!(folder.search("find_me", "").unwrap(), "src/main.rs:2: Find_Me();");
        assert_eq!(folder.search("KEY", "").unwrap(), "Nothing found.");
        fs::write(root.join("src/old.txt"), b"M\xfcller find_me").unwrap();
        assert_eq!(folder.search("müller", "src").unwrap(), "src/old.txt:1: Müller find_me");
        assert!(folder.search(" ", "").is_err() && folder.search("x", "..").is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_bot_reaches_its_other_folders_by_full_path_and_nothing_else() {
        let base = scratch("more");
        let (own, other, not_given) = (base.join("own"), base.join("other"), base.join("no"));
        for folder in [&own, &other, &not_given] {
            fs::create_dir_all(folder).unwrap();
            fs::write(folder.join("a.txt"), "a").unwrap();
        }
        let folder = Folder::open(&own).unwrap().with(&[other.clone(), base.join("gone")]);
        assert_eq!(folder.more(), std::slice::from_ref(&other), "a missing folder is left out");
        let full = |root: &Path, name: &str| root.join(name).to_string_lossy().into_owned();
        assert_eq!(folder.existing(&full(&own, "a.txt")).unwrap(), own.join("a.txt"));
        assert_eq!(folder.existing("a.txt").unwrap(), own.join("a.txt"));
        assert_eq!(folder.target(&full(&other, "new.md")).unwrap(), other.join("new.md"));
        assert!(folder.list(&other.to_string_lossy(), 1).unwrap().contains("a.txt"));
        for outside in
            [full(&not_given, "a.txt"), full(&other, "../no/a.txt"), full(&other, ".env")]
        {
            assert!(folder.target(&outside).is_err(), "{outside}");
        }
        assert!(folder.target(&other.to_string_lossy()).is_err(), "not the folder itself");
    }

    #[test]
    fn refuses_folders_that_hold_too_much() {
        let home = env::home_dir().unwrap();
        let root = home.ancestors().last().unwrap().to_path_buf();
        for wide in [root, home.clone(), home.join(SYSTEM)] {
            assert!(Folder::open(&wide).is_err(), "{}", wide.display());
        }
    }

    #[test]
    fn a_big_folder_is_listed_a_thousand_at_a_time() {
        let base = scratch("big");
        for number in 0..2500 {
            fs::write(base.join(format!("{number:04}.pdf")), "").unwrap();
        }
        let folder = Folder::open(&base).unwrap();
        let parts: Vec<_> = (1..=4).map(|part| folder.list("", part).unwrap()).collect();
        assert!(
            parts[0].starts_with("0000.pdf")
                && parts[0].ends_with("List part 2 for the next 1000.")
        );
        assert!(
            parts[1].starts_with("1000.pdf")
                && parts[1].ends_with("List part 3 for the next 1000.")
        );
        assert!(parts[2].starts_with("2000.pdf") && parts[2].ends_with("2499.pdf (0 bytes)"));
        assert_eq!(parts[2].lines().count(), 500);
        assert_eq!(parts[3], "There's no part 4.");
        assert_eq!(folder.list("", 0).unwrap(), parts[0]);
        fs::remove_dir_all(base).unwrap();
    }
}
