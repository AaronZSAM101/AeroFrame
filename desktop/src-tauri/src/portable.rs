use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

// Keep running versions independent, even during a portable application update.
pub fn materialize(root: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let directory = root.join(hex::encode(Sha256::digest(bytes)));
    fs::create_dir_all(&directory)?;
    let path = directory.join(format!("aeroframe-server{}", std::env::consts::EXE_SUFFIX));
    let matches = || fs::read(&path).is_ok_and(|data| data == bytes);
    if matches() {
        return Ok(path);
    }
    let temp = directory.join(format!("{}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o700);
    }
    let mut file = options.open(&temp)?;
    let result = file.write_all(bytes);
    drop(file);
    let result = result.and_then(|_| fs::rename(&temp, &path));
    if let Err(error) = result {
        let _ = fs::remove_file(&temp);
        if !matches() {
            return Err(error);
        }
    }
    Ok(path)
}

#[test]
fn embedded_server_reuses_verified_bytes() {
    let root = std::env::temp_dir().join(format!(
        "af-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let first = materialize(&root, b"one").unwrap();
    fs::write(&first, b"broken").unwrap();
    assert_eq!(materialize(&root, b"one").unwrap(), first);
    assert_eq!(fs::read(&first).unwrap(), b"one");
    assert_ne!(materialize(&root, b"two").unwrap(), first);
    fs::remove_dir_all(root).unwrap();
}
