use std::io;
use std::path::Path;
use std::process::Command;

pub(super) fn is_library(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str()?.rsplit_once(".so"))
        .is_some_and(|(_, suffix)| {
            suffix.is_empty()
                || suffix.strip_prefix('.').is_some_and(|parts| {
                    parts
                        .split('.')
                        .all(|part| !part.is_empty() && part.bytes().all(|c| c.is_ascii_digit()))
                })
        })
}

fn runpath(origin: &Path, directory: &Path) -> io::Result<String> {
    let base = origin
        .ancestors()
        .find(|base| directory.starts_with(base))
        .ok_or_else(|| io::Error::other("cannot compute shared library search path"))?;
    let mut relative = String::from("$ORIGIN");
    for _ in origin.strip_prefix(base).unwrap().components() {
        relative.push_str("/..");
    }
    for part in directory.strip_prefix(base).unwrap().iter() {
        let part = part
            .to_str()
            .filter(|s| !s.contains([':', '$']) && !s.chars().any(char::is_control))
            .ok_or_else(|| io::Error::other("invalid shared library search path"))?;
        relative.push('/');
        relative.push_str(part);
    }
    Ok(relative)
}

fn soname(input: &Path) -> io::Result<Option<String>> {
    let metadata = Command::new("readelf")
        .env("LC_ALL", "C")
        .arg("-dW")
        .arg(input)
        .output()
        .map_err(|e| io::Error::other(format!("cannot run readelf: {e}")))?;
    let table = String::from_utf8_lossy(&metadata.stdout);
    if !metadata.status.success()
        || !metadata.stderr.is_empty()
        || !table
            .lines()
            .any(|line| line.split_whitespace().nth(1) == Some("(STRTAB)"))
    {
        return Err(io::Error::other(format!(
            "invalid shared library {}: {}",
            input.display(),
            String::from_utf8_lossy(&metadata.stderr).trim()
        )));
    }
    table
        .lines()
        .find(|line| line.split_whitespace().nth(1) == Some("(SONAME)"))
        .map(|line| {
            line.split_once('[')
                .and_then(|(_, name)| name.strip_suffix(']'))
                .map(str::to_owned)
                .ok_or_else(|| io::Error::other("invalid shared library SONAME"))
        })
        .transpose()
}

pub(super) fn dependency(
    command: &mut Command,
    output: &Path,
    input: &Path,
    stage: &Path,
) -> io::Result<()> {
    let origin = output.parent().unwrap().canonicalize()?;
    let path = runpath(&origin, input.parent().unwrap())?;
    command
        .args(["-Wl,--enable-new-dtags", "-Xlinker"])
        .arg(format!("--rpath={path}"))
        .arg("-Wl,--push-state,--no-as-needed");
    if let Some(name) = soname(input)? {
        if super::library_name(Path::new(&name)).ok() != Some(name.as_str())
            || !super::same_file(input, &input.with_file_name(&name)).unwrap_or(false)
        {
            return Err(io::Error::other(format!(
                "SONAME {name:?} does not resolve to {}",
                input.display()
            )));
        }
        command.arg(input);
    } else {
        // Passing a pathname to ld for a file without a SONAME would bake that path into DT_NEEDED.
        let name = super::library_name(input)?;
        let lookup = stage.join("libs");
        std::fs::create_dir_all(&lookup)?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(input, lookup.join(name))?;
        #[cfg(not(unix))]
        std::fs::copy(input, lookup.join(name))?;
        command
            .arg("-L")
            .arg(lookup)
            .arg("-Xlinker")
            .arg(format!("-l:{name}"));
    }
    command.arg("-Wl,--pop-state");
    Ok(())
}
