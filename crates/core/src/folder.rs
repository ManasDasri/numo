use std::{
    env, fs, io,
    path::{Component, Path, PathBuf},
};

const MAX_LISTED: usize = 1000;

#[derive(Clone, Debug)]
pub struct Folder {
    root: PathBuf,
}

impl Folder {
    pub fn open(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        if !root.is_dir() {
            return Err(refuse("that's a file, not a folder"));
        }
        let home = env::home_dir().and_then(|home| home.canonicalize().ok());
        let too_wide = home
            .is_some_and(|home| home.starts_with(&root) || root.starts_with(home.join("Library")));
        if too_wide || root.parent().is_none() {
            return Err(refuse("it holds too much of your Mac, so pick a folder inside it"));
        }
        Ok(Self { root })
    }

    // Numo's own space for a bot, which the rule above would refuse.
    pub(crate) fn private(root: &Path) -> io::Result<Self> {
        fs::create_dir_all(root)?;
        Ok(Self { root: root.canonicalize()? })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn existing(&self, path: &str) -> io::Result<PathBuf> {
        // Follows links before checking, so one can't lead out of the folder.
        let found = self.root.join(plain(path)?).canonicalize()?;
        self.inside(found)
    }

    // For a path that may not exist yet: its nearest real parent must be inside.
    pub fn target(&self, path: &str) -> io::Result<PathBuf> {
        let path = plain(path)?;
        if path.as_os_str().is_empty() {
            return Err(refuse("that's the folder itself"));
        }
        let full = self.root.join(path);
        let parent = full.ancestors().skip(1).find(|parent| parent.exists());
        self.inside(parent.unwrap_or(&self.root).canonicalize()?)?;
        if full.symlink_metadata().is_ok_and(|found| found.is_symlink()) {
            return Err(refuse("that's a link, and Numo doesn't change links"));
        }
        Ok(full)
    }

    fn inside(&self, path: PathBuf) -> io::Result<PathBuf> {
        let outside = || refuse("that's outside the folder the user picked");
        let within = path.strip_prefix(&self.root).map_err(|_| outside())?;
        // Again, because a link can lead to a hidden file.
        plain(&within.to_string_lossy())?;
        Ok(path)
    }

    pub fn list(&self, path: &str) -> io::Result<String> {
        let mut files = Vec::new();
        self.walk(&self.existing(path)?, &mut files)?;
        if files.is_empty() {
            return Ok("This folder is empty.".into());
        }
        files.sort();
        let more = files.len() > MAX_LISTED;
        files.truncate(MAX_LISTED);
        if more {
            files
                .push(format!("Only the first {MAX_LISTED} are shown. List a subfolder for more."));
        }
        Ok(files.join("\n"))
    }

    fn walk(&self, folder: &Path, files: &mut Vec<String>) -> io::Result<()> {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let path = entry.path();
            let kind = entry.file_type()?;
            if is_hidden(&path) || kind.is_symlink() {
                continue;
            }
            let name = path.strip_prefix(&self.root).unwrap_or(&path).display().to_string();
            if kind.is_dir() {
                files.push(format!("{name}/"));
                if files.len() <= MAX_LISTED {
                    self.walk(&path, files)?;
                }
            } else {
                files.push(format!("{name} ({} bytes)", entry.metadata()?.len()));
            }
        }
        Ok(())
    }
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
            Component::Normal(name) => clean.push(name),
            _ => return Err(refuse("that's outside the folder the user picked")),
        }
    }
    Ok(clean)
}

fn is_hidden(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'))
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
        path.canonicalize().unwrap()
    }

    #[test]
    fn nothing_leads_out_of_the_folder() {
        let base = scratch("folder");
        let root = base.join("picked");
        fs::create_dir_all(root.join("bills")).unwrap();
        fs::write(root.join("a.txt"), "hi").unwrap();
        fs::write(root.join(".env"), "KEY=1").unwrap();
        fs::write(base.join("secret.txt"), "no").unwrap();
        std::os::unix::fs::symlink(&base, root.join("escape")).unwrap();
        std::os::unix::fs::symlink(base.join("secret.txt"), root.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(root.join(".env"), root.join("notes.txt")).unwrap();
        fs::create_dir(root.join(".git")).unwrap();
        std::os::unix::fs::symlink(root.join(".git"), root.join("code")).unwrap();
        let folder = Folder::open(&root).unwrap();

        assert!(folder.existing("notes.txt").is_err() && folder.existing("code").is_err());
        assert!(folder.target("code/config").is_err());
        assert_eq!(folder.list("").unwrap(), "a.txt (2 bytes)\nbills/");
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

    #[test]
    fn refuses_folders_that_hold_too_much() {
        let home = env::home_dir().unwrap();
        for wide in [PathBuf::from("/"), home.clone(), home.join("Library")] {
            assert!(Folder::open(&wide).is_err(), "{}", wide.display());
        }
    }
}
