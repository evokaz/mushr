use std::{
    io,
    path::{Path, PathBuf},
};

/// Expand a leading home-directory component in a logging directory.
pub(super) fn expand_home(path: &Path) -> io::Result<PathBuf> {
    let Ok(relative) = path.strip_prefix("~") else {
        return Ok(path.to_owned());
    };
    std::env::home_dir()
        .filter(|home| home.is_absolute())
        .map(|home| home.join(relative))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Could not locate your home directory",
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_only_the_leading_home_component() {
        let home = std::env::home_dir().unwrap();
        assert_eq!(expand_home(Path::new("~")).unwrap(), home);
        assert_eq!(
            expand_home(Path::new("~/mushr-logs")).unwrap(),
            home.join("mushr-logs")
        );
        for name in ["~other/logs", "logs/~/today", "logs"] {
            assert_eq!(expand_home(Path::new(name)).unwrap(), Path::new(name));
        }
        #[cfg(windows)]
        assert_eq!(
            expand_home(Path::new(r"~\logs")).unwrap(),
            home.join("logs")
        );
    }
}
