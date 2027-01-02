use super::{parent_dir, path_bytes};
use rustix::fs::{
    AtFlags, Mode, OFlags, ResolveFlags, linkat, openat2, renameat, statat, unlinkat,
};
use rustix::rand::{GetRandomFlags, getrandom};
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;

fn stage(dir: &File, bytes: &[i64], mode: Mode) -> Option<File> {
    let fd = openat2(
        dir,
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
    Some(file)
}

fn publish(dir: &File, name: &[u8], file: &File) -> Option<()> {
    file.sync_all().ok()?;
    linkat(file, c"", dir, name, AtFlags::EMPTY_PATH).ok()
}

pub(super) enum Policy<'a> {
    Create(bool),
    Publish(bool),
    Replace(&'a [i64]),
}

// Rechecking the bound name after staging also detects a previous editor
// that published a different inode while we waited on this descriptor.
pub(super) fn write(path: &[i64], bytes: &[i64], policy: Policy<'_>) -> Option<()> {
    let path = path_bytes(path)?;
    let (dir, name) = parent_dir(&path)?;
    let mode = match policy {
        Policy::Create(true) | Policy::Publish(true) => Mode::RWXU,
        _ => Mode::RUSR | Mode::WUSR,
    };
    let create = || publish(&dir, name, &stage(&dir, bytes, mode)?);
    if matches!(policy, Policy::Create(_)) {
        return create();
    }
    let fd = match openat2(
        &dir,
        name,
        OFlags::RDWR | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOCTTY,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    ) {
        Ok(fd) => fd,
        Err(rustix::io::Errno::NOENT) if matches!(policy, Policy::Publish(_)) => return create(),
        Err(_) => return None,
    };
    let mut old = File::from(fd);
    old.lock().ok()?;
    let info = old.metadata().ok()?;
    if !info.is_file()
        || info.nlink() != 1
        || info.mode() & 0o222 == 0
        || info.mode() & 0o7000 != 0
        || matches!(policy, Policy::Replace(expected) if info.len() != expected.len() as u64)
    {
        return None;
    }
    let file = stage(&dir, bytes, mode)?;
    if let Policy::Replace(expected) = policy {
        rustix::fs::fchmod(&file, Mode::from_bits_truncate(info.mode() & 0o777)).ok()?;
        let mut buf = [0u8; 4096];
        for chunk in expected.chunks(buf.len()) {
            let data = &mut buf[..chunk.len()];
            old.read_exact(data).ok()?;
            if !data
                .iter()
                .copied()
                .map(i64::from)
                .eq(chunk.iter().copied())
            {
                return None;
            }
        }
        if old.read(&mut buf[..1]).ok()? != 0 {
            return None;
        }
    }
    let mut seed = [0u8; 8];
    if getrandom(&mut seed[..], GetRandomFlags::empty()).ok()? != seed.len() {
        return None;
    }
    let temporary = format!(".xeno-{:016x}", u64::from_ne_bytes(seed));
    publish(&dir, temporary.as_bytes(), &file)?;
    let current = statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW);
    if let Ok(found) = current
        && found.st_dev == info.dev()
        && found.st_ino == info.ino()
        && found.st_nlink == 1
        && found.st_mode == info.mode()
        && found.st_size == info.len() as i64
        && renameat(&dir, temporary.as_str(), &dir, name).is_ok()
    {
        return Some(());
    }
    let _ = unlinkat(&dir, temporary.as_str(), AtFlags::empty());
    None
}
