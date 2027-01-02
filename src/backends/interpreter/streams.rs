#[cfg(unix)]
pub(super) fn write_stderr(mut pending: &[u8]) -> bool {
    // std::io::Stderr reports success on EBADF.
    let stderr = std::io::stderr();
    while !pending.is_empty() {
        match rustix::io::write(&stderr, pending) {
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) | Ok(0) => return false,
            Ok(written) => pending = &pending[written..],
        }
    }
    true
}

#[cfg(not(unix))]
pub(super) fn write_stderr(bytes: &[u8]) -> bool {
    use std::io::Write;
    std::io::stderr().write_all(bytes).is_ok()
}
