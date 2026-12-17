//! User-level storage shared by Laoda services, independent of the launch directory.
use std::{
    io,
    path::{Path, PathBuf},
};

pub fn home() -> io::Result<PathBuf> {
    std::env::home_dir()
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "无法确定用户 Home 目录"))
}

pub fn data_dir_for(home: &Path) -> PathBuf {
    home.join(".laoda")
}

pub fn data_dir() -> io::Result<PathBuf> {
    // One explicit override allows integration tests and separate service accounts
    // to isolate all state together. No module has a separate data-root override.
    if let Some(path) = std::env::var_os("LAODA_DATA_DIR") {
        let path = PathBuf::from(path);
        if !path.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "LAODA_DATA_DIR 必须为绝对路径",
            ));
        }
        return Ok(path);
    }
    Ok(data_dir_for(&home()?))
}

pub fn file(relative: impl AsRef<Path>) -> io::Result<PathBuf> {
    Ok(data_dir()?.join(relative))
}

pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub fn files_dir() -> io::Result<PathBuf> {
    let root = data_dir()?;
    ensure_private_dir(&root)?;
    let files = root.join("files");
    ensure_private_dir(&files)?;
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn root_is_always_under_the_users_home() {
        let home = Path::new("/example/person");
        assert_eq!(data_dir_for(home), PathBuf::from("/example/person/.laoda"));
    }
}
