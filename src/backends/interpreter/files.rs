//! The interpreter follows the native Linux file policy, including intermediate components.
use rustix::fs::{AtFlags, CWD, Mode, OFlags, ResolveFlags, linkat, openat2};
use std::{
    fs::File,
    io::{Read, Write},
};

fn path_bytes(path: &[i64]) -> Option<Vec<u8>> {
    if path.is_empty() || path.len() >= 4096 || path.contains(&0) {
        return None;
    }
    Some(path.iter().map(|&b| b as u8).collect())
}

fn open(path: &[u8], flags: OFlags) -> Option<File> {
    let fd = openat2(
        CWD,
        path,
        flags | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )
    .ok()?;
    Some(File::from(fd))
}

pub fn cwd() -> Option<Vec<i64>> {
    use std::os::unix::ffi::OsStrExt;
    let dir = std::env::current_dir().ok()?;
    let bytes = dir.as_os_str().as_bytes();
    (dir.is_absolute() && bytes.len() < 4096)
        .then(|| bytes.iter().copied().map(i64::from).collect())
}

pub fn read(path: &[i64]) -> Option<Vec<i64>> {
    let mut file = open(&path_bytes(path)?, OFlags::RDONLY)?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    Some(bytes.into_iter().map(i64::from).collect())
}

fn parent_dir(path: &[u8]) -> Option<(File, &[u8])> {
    let (parent, name) = match path.iter().rposition(|b| *b == b'/') {
        None => (b".".as_slice(), path),
        Some(i) => (&path[..i.max(1)], &path[i + 1..]),
    };
    if name.is_empty() || name == b"." || name == b".." {
        return None;
    }
    Some((open(parent, OFlags::DIRECTORY)?, name))
}

pub fn mkdir(path: &[i64]) -> Option<()> {
    let path = path_bytes(path)?;
    let (dir, name) = parent_dir(&path)?;
    rustix::fs::mkdirat(&dir, name, Mode::RWXU).ok()
}

// Link a completed anonymous file into the directory used for its creation.
// The final path component is never opened or followed.
pub fn create(path: &[i64], bytes: &[i64], executable: bool) -> Option<()> {
    let path = path_bytes(path)?;
    let (dir, name) = parent_dir(&path)?;
    let mode = if executable {
        Mode::RWXU
    } else {
        Mode::RUSR | Mode::WUSR
    };
    let fd = openat2(
        &dir,
        c".",
        OFlags::TMPFILE | OFlags::WRONLY | OFlags::CLOEXEC,
        mode,
        ResolveFlags::NO_SYMLINKS,
    )
    .ok()?;
    let mut file = File::from(fd);
    let mut buf = Vec::new();
    for chunk in bytes.chunks(8192) {
        buf.clear();
        buf.extend(chunk.iter().map(|&b| b as u8));
        file.write_all(&buf).ok()?;
    }
    file.sync_all().ok()?;
    linkat(&file, c"", &dir, name, AtFlags::EMPTY_PATH).ok()
}

pub fn list(path: &[i64]) -> Option<Vec<i64>> {
    let dir = open(&path_bytes(path)?, OFlags::DIRECTORY)?;
    let entries = rustix::fs::Dir::new(dir).ok()?;
    let mut data = Vec::new();
    for entry in entries {
        let entry = entry.ok()?;
        let name = entry.file_name();
        if name != c"." && name != c".." {
            data.extend(name.to_bytes_with_nul().iter().copied().map(i64::from));
        }
    }
    Some(data)
}
