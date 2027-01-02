use super::{Diagnostic, NativeTarget, Program};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{env, fs, io};

// Keep compiler intermediates beside the destination for an atomic final rename.
struct Staging(PathBuf);

impl Staging {
    fn new(parent: &Path) -> io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = parent.join(format!(".xeno-{}-{id}", std::process::id()));
            match builder.create(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Program {
    pub fn build_native(
        &self,
        target: NativeTarget,
        output: &Path,
        link: &[PathBuf],
    ) -> Result<(), Diagnostic> {
        if target == NativeTarget::Executable
            && link.is_empty()
            && let Some(import) = self.first_c_import()
        {
            return Err(Diagnostic::new(
                import.pos,
                "C imports require an explicit trusted link input",
            ));
        }
        let source = self.emit_c(target)?;
        self.compile_c(&source, target, output, link)
            .map_err(|e| Diagnostic::tool(format!("native build failed: {e}")))
    }

    fn compile_c(
        &self,
        source: &str,
        target: NativeTarget,
        output: &Path,
        link: &[PathBuf],
    ) -> io::Result<()> {
        if target != NativeTarget::Executable && !link.is_empty() {
            return Err(io::Error::other("only executables accept link inputs"));
        }
        let output = std::path::absolute(output)?;
        if output.symlink_metadata().is_ok_and(|m| !m.is_file()) {
            return Err(io::Error::other("output must be a regular file"));
        }
        let existing_output = output.canonicalize().ok();
        let dir = Staging::new(
            output
                .parent()
                .ok_or_else(|| io::Error::other("invalid output path"))?,
        )?;
        let unit = dir.0.join("program.c");
        let binary = dir.0.join("artifact");
        fs::write(&unit, source)?;
        let mut command = Command::new(env::var_os("CC").unwrap_or_else(|| "cc".into()));
        command.args(["-std=c11", "-O3"]);
        if target != NativeTarget::Executable {
            command.arg("-c");
        }
        if target == NativeTarget::Freestanding {
            command.args([
                "-ffreestanding",
                "-fno-stack-protector",
                "-fno-asynchronous-unwind-tables",
                "-fno-unwind-tables",
            ]);
        }
        if !link.is_empty() {
            let header = dir.0.join("api.h");
            fs::write(&header, self.c_header())?;
            command.arg("-include").arg(header);
        }
        command.arg(unit);
        for path in link {
            // Absolute paths cannot become compiler options or response files.
            let input = path.canonicalize()?;
            if existing_output.as_ref() == Some(&input) {
                return Err(io::Error::other("cannot overwrite a link input"));
            }
            if !input.is_file()
                || !matches!(
                    input.extension().and_then(|e| e.to_str()),
                    Some("c" | "o" | "a")
                )
            {
                return Err(io::Error::other(format!(
                    "expected a regular .c, .o or .a file: {}",
                    path.display()
                )));
            }
            command.arg(input);
        }
        let result = command.arg("-o").arg(&binary).output()?;
        if !result.status.success() {
            return Err(io::Error::other(format!(
                "C compiler {}: {}",
                result.status,
                String::from_utf8_lossy(&result.stderr).trim()
            )));
        }
        if target == NativeTarget::Freestanding {
            let symbols = Command::new("nm")
                .arg("-u")
                .arg(&binary)
                .output()
                .map_err(|e| {
                    io::Error::other(format!("cannot check freestanding symbols with nm: {e}"))
                })?;
            if !symbols.status.success() || !symbols.stderr.is_empty() {
                return Err(io::Error::other(format!(
                    "cannot check freestanding symbols: {}",
                    String::from_utf8_lossy(&symbols.stderr).trim()
                )));
            }
            if !symbols.stdout.is_empty() {
                return Err(io::Error::other(format!(
                    "undefined symbols in freestanding object: {}",
                    String::from_utf8_lossy(&symbols.stdout).trim()
                )));
            }
        }
        fs::rename(binary, output)
    }
}
