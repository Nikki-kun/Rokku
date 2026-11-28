use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
};

pub fn lock_tables(path: &Path) -> io::Result<fs::File> {
    let lock_path = path.with_extension("lock");
    if let Some(parent) = lock_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)?;
    file.try_lock().map_err(io::Error::from)?;
    Ok(file)
}

pub fn random_id() -> io::Result<u128> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(u128::from_be_bytes(bytes))
}

/// Replace the destination only after the complete new contents reach disk.
pub fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(".rokku-{:032x}.tmp", random_id()?));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_lock_excludes_another_writer_until_released() {
        let root = std::env::temp_dir().join(format!("rokku-{:032x}", random_id().unwrap()));
        let path = root.join("tables.json");
        let lock = lock_tables(&path).unwrap();
        assert_eq!(
            lock_tables(&path).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        drop(lock);
        drop(lock_tables(&path).unwrap());
        fs::remove_file(path.with_extension("lock")).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn replaces_an_existing_file_without_leaving_temporary_files() {
        let root = std::env::temp_dir().join(format!("rokku-{:032x}", random_id().unwrap()));
        let path = root.join("tables.json");
        replace_file(&path, b"first snapshot").unwrap();
        replace_file(&path, b"latest").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"latest");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
