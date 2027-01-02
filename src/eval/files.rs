//! The interpreter follows the native Linux file policy, including intermediate components.
use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};
use std::{fs::File, io::Read};

fn open(path: &[i64], flags: OFlags) -> Option<File> {
    if path.is_empty() || path.len() >= 4096 || path.contains(&0) {
        return None;
    }
    let path = path.iter().map(|&b| b as u8).collect::<Vec<_>>();
    let fd = openat2(
        CWD,
        path.as_slice(),
        flags | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )
    .ok()?;
    Some(File::from(fd))
}

pub fn read(path: &[i64]) -> Option<Vec<i64>> {
    let mut file = open(path, OFlags::RDONLY)?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    Some(bytes.into_iter().map(i64::from).collect())
}
