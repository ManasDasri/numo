use std::{
    fs, io,
    path::{Path, PathBuf},
};

// Stops a huge folder from flooding a job.
const MAX_ENTRIES: usize = 500;

#[derive(Clone, Debug)]
pub struct Workspace {
    root: PathBuf,
}

impl Workspace {
    pub fn open(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        if !root.is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotADirectory, "pick a folder, not a file"));
        }
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    // Follows links before checking, so one can't lead out of the folder.
    fn resolve(&self, relative: &str) -> io::Result<PathBuf> {
        let path = self.root.join(relative).canonicalize()?;
        if path.starts_with(&self.root) {
            Ok(path)
        } else {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "that path is outside the folder the user picked",
            ))
        }
    }

    pub fn list_folder(&self, relative: &str) -> io::Result<String> {
        let mut entries = Vec::new();
        for entry in fs::read_dir(self.resolve(relative)?)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = entry.file_type()?;
            entries.push(if kind.is_dir() {
                format!("{name}/")
            } else if kind.is_symlink() {
                format!("{name} (link)")
            } else {
                format!("{name} ({} bytes)", entry.metadata()?.len())
            });
        }
        if entries.is_empty() {
            return Ok("This folder is empty.".into());
        }
        entries.sort();
        let hidden = entries.len().saturating_sub(MAX_ENTRIES);
        entries.truncate(MAX_ENTRIES);
        if hidden > 0 {
            entries.push(format!("...and {hidden} more not shown"));
        }
        Ok(entries.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_inside_the_picked_folder() {
        let base = std::env::temp_dir().join(format!("numo-tools-{}", std::process::id()));
        let root = base.join("picked");
        fs::create_dir_all(root.join("bills")).unwrap();
        fs::write(root.join("a.txt"), "hi").unwrap();
        fs::write(base.join("secret.txt"), "no").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&base, root.join("escape")).unwrap();

        let workspace = Workspace::open(&root).unwrap();
        let listing = workspace.list_folder("").unwrap();
        assert!(listing.contains("bills/") && listing.contains("a.txt (2 bytes)"), "{listing}");
        assert_eq!(workspace.list_folder("bills").unwrap(), "This folder is empty.");

        for outside in ["..", "bills/../..", "/", "/etc"] {
            let error = workspace.list_folder(outside).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{outside}");
        }
        #[cfg(unix)]
        assert_eq!(
            workspace.list_folder("escape").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert!(Workspace::open(&root.join("a.txt")).is_err());

        fs::remove_dir_all(base).unwrap();
    }
}
