//! File reads and mutations never follow links. Identity queries compare their targets.
mod publish;
use super::{FileOp, Value};
use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};
use std::os::unix::fs::MetadataExt;
use std::{fs::File, io::Read};

#[derive(Default)]
pub(super) struct State {
    locked: Option<File>,
}

impl State {
    pub(super) fn call(&mut self, op: FileOp, args: &[Value]) -> Option<()> {
        match op {
            FileOp::Lock => {
                if self.locked.is_some() {
                    return None;
                }
                let dir = open(&path_bytes(&args[0].elements())?, OFlags::DIRECTORY)?;
                if args[1].number() != 0 {
                    dir.lock_shared().ok()?;
                } else {
                    dir.lock().ok()?;
                }
                self.locked = Some(dir);
            }
            FileOp::Unlock => drop(self.locked.take()?),
            FileOp::CurrentDir => *args[0].vector().borrow_mut() = cwd()?,
            FileOp::CreateDir => return mkdir(&args[0].elements()),
            FileOp::SameFile => {
                let first = rustix::fs::stat(path_bytes(&args[0].elements())?.as_slice()).ok()?;
                let second = rustix::fs::stat(path_bytes(&args[1].elements())?.as_slice()).ok()?;
                return (first.st_dev == second.st_dev && first.st_ino == second.st_ino)
                    .then_some(());
            }
            FileOp::PrivateDir => {
                let path = path_bytes(&args[0].elements())?;
                let dir = open(&path, OFlags::PATH | OFlags::DIRECTORY)?;
                if !private(&dir.metadata().ok()?) {
                    return None;
                }
            }
            FileOp::ReplaceFile => {
                return publish::write(
                    &args[0].elements(),
                    &args[2].elements(),
                    publish::Policy::Replace(&args[1].elements()),
                );
            }
            FileOp::CreateFile | FileOp::PublishFile => {
                let executable = args[2].number() != 0;
                let policy = if op == FileOp::CreateFile {
                    publish::Policy::Create(executable)
                } else {
                    publish::Policy::Publish(executable)
                };
                return publish::write(&args[0].elements(), &args[1].elements(), policy);
            }
            FileOp::ReadFile | FileOp::ReadPrivate | FileOp::ListDir => {
                let path = args[0].elements();
                let data = if op == FileOp::ListDir {
                    list(&path)?
                } else {
                    read(&path, op == FileOp::ReadPrivate)?
                };
                *args[1].vector().borrow_mut() = data;
            }
        }
        Some(())
    }
}

fn path_bytes(path: &[i64]) -> Option<Vec<u8>> {
    if path.is_empty() || path.len() >= 4096 || path.contains(&0) {
        return None;
    }
    Some(path.iter().map(|&b| b as u8).collect())
}

fn private(info: &std::fs::Metadata) -> bool {
    info.uid() == rustix::process::geteuid().as_raw() && info.mode() & 0o022 == 0
}

fn open(path: &[u8], mut flags: OFlags) -> Option<File> {
    if !flags.contains(OFlags::PATH) {
        flags |= OFlags::NOCTTY | OFlags::NONBLOCK;
    }
    let fd = openat2(
        CWD,
        path,
        flags | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )
    .ok()?;
    Some(File::from(fd))
}

fn cwd() -> Option<Vec<i64>> {
    use std::os::unix::ffi::OsStrExt;
    let dir = std::env::current_dir().ok()?;
    let bytes = dir.as_os_str().as_bytes();
    (dir.is_absolute() && bytes.len() < 4096)
        .then(|| bytes.iter().copied().map(i64::from).collect())
}

fn read(path: &[i64], require_private: bool) -> Option<Vec<i64>> {
    let mut file = open(&path_bytes(path)?, OFlags::RDONLY)?;
    let info = file.metadata().ok()?;
    if !info.is_file() || (require_private && (!private(&info) || info.nlink() != 1)) {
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

fn mkdir(path: &[i64]) -> Option<()> {
    let path = path_bytes(path)?;
    let (dir, name) = parent_dir(&path)?;
    rustix::fs::mkdirat(&dir, name, Mode::RWXU).ok()
}

fn list(path: &[i64]) -> Option<Vec<i64>> {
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
