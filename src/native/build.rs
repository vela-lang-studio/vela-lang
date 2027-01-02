use super::{Abi, Diagnostic, NativeTarget, Program};

mod dynamic;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs, io};

fn library_name(path: &Path) -> io::Result<&str> {
    path.file_name()
        .and_then(|s| s.to_str())
        .filter(|name| !name.contains([':', '$']) && !name.chars().any(char::is_control))
        .ok_or_else(|| io::Error::other(format!("invalid shared library name: {}", path.display())))
}

fn cc() -> Command {
    Command::new(env::var_os("CC").unwrap_or_else(|| "cc".into()))
}

fn run(command: &mut Command, stage: &str, output: &Path) -> io::Result<()> {
    let result = command.arg("-o").arg(output).output()?;
    if !result.status.success() {
        return Err(io::Error::other(format!(
            "{stage} {}: {}",
            result.status,
            String::from_utf8_lossy(&result.stderr).trim()
        )));
    }
    let info = output.symlink_metadata()?;
    if !info.is_file() || info.len() == 0 {
        return Err(io::Error::other(format!(
            "{stage} did not produce a regular artifact"
        )));
    }
    Ok(())
}

fn compile(
    source: &Path,
    object: &Path,
    target: NativeTarget,
    header: Option<&Path>,
) -> io::Result<()> {
    let mut command = cc();
    command.args(["-std=c11", "-O3", "-c"]);
    if matches!(
        target,
        NativeTarget::Object | NativeTarget::ApplicationObject | NativeTarget::Shared
    ) {
        command.arg("-fPIC");
    }
    if target == NativeTarget::Freestanding {
        command.args([
            "-ffreestanding",
            "-fno-stack-protector",
            "-fno-asynchronous-unwind-tables",
            "-fno-unwind-tables",
        ]);
    }
    if let Some(header) = header {
        command.arg("-include").arg(header);
    }
    run(command.arg(source), "C compiler", object)
}

fn check_freestanding(binary: &Path) -> io::Result<()> {
    let symbols = Command::new("nm")
        .arg("-u")
        .arg(binary)
        .output()
        .map_err(|e| io::Error::other(format!("cannot check freestanding symbols with nm: {e}")))?;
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
    Ok(())
}

impl Program {
    pub fn build_native(
        &self,
        target: NativeTarget,
        output: &Path,
        link: &[PathBuf],
    ) -> Result<(), Diagnostic> {
        if target.links()
            && link.is_empty()
            && let Some(import) = self.first_c_import()
        {
            return Err(Diagnostic::new(
                import.pos,
                "C imports require an explicit trusted link input",
            ));
        }
        let source = self.emit_c(target)?;
        produce(target, output, link, Some((self, &source)))
            .map_err(|e| Diagnostic::tool(format!("native build failed: {e}")))
    }
}

impl NativeTarget {
    /// Link explicitly trusted native inputs without an accompanying Xeno source program.
    pub fn link(self, inputs: &[PathBuf], output: &Path) -> Result<(), Diagnostic> {
        if !self.links() || inputs.is_empty() {
            return Err(Diagnostic::tool(
                "link requires an executable or shared target and at least one input",
            ));
        }
        produce(self, output, inputs, None)
            .map_err(|e| Diagnostic::tool(format!("native link failed: {e}")))
    }
}

fn restrict_exports(command: &mut Command, program: &Program, dir: &Path) -> io::Result<()> {
    let mut exports = String::from("{ global: ");
    for f in &program.functions {
        if f.abi == Abi::ExportC {
            exports.push_str(&format!("\"{}\"; ", f.name));
        }
    }
    exports.push_str("local: *; };\n");
    let script = dir.join("exports.map");
    fs::write(&script, exports)?;
    command
        .args(["-Xlinker", "--version-script", "-Xlinker"])
        .arg(script);
    Ok(())
}

fn same_file(a: &Path, b: &Path) -> io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |m: fs::Metadata| (m.dev(), m.ino());
        Ok(id(a.metadata()?) == id(b.metadata()?))
    }
    #[cfg(not(unix))]
    {
        Ok(a.canonicalize()? == b.canonicalize()?)
    }
}

fn produce(
    target: NativeTarget,
    output: &Path,
    link: &[PathBuf],
    source: Option<(&Program, &str)>,
) -> io::Result<()> {
    if !target.links() && !link.is_empty() {
        return Err(io::Error::other(
            "only executables or shared libraries accept link inputs",
        ));
    }
    let output = std::path::absolute(output)?;
    if output.symlink_metadata().is_ok_and(|m| !m.is_file()) {
        return Err(io::Error::other("output must be a regular file"));
    }
    let existing_output = output.try_exists()?;
    let parent = output
        .parent()
        .ok_or_else(|| io::Error::other("invalid output path"))?
        .canonicalize()?;
    let dir = tempfile::tempdir_in(&parent)?;
    let mut command = cc();
    command.env_remove("LD_RUN_PATH");
    if let Some((program, source)) = source {
        let unit = dir.path().join("program.c");
        let object = dir.path().join("program.o");
        fs::write(&unit, source)?;
        compile(&unit, &object, target, None)?;
        if !target.links() {
            if target == NativeTarget::Freestanding {
                check_freestanding(&object)?;
            }
            return fs::rename(object, output);
        }
        if target == NativeTarget::Shared {
            restrict_exports(&mut command, program, dir.path())?;
        }
        command.arg(object);
    }
    if target == NativeTarget::Shared {
        let name = library_name(&output)?;
        command
            .args([
                "-shared",
                "-Wl,-z,defs,-z,text,-Bsymbolic-functions,--no-allow-shlib-undefined",
                "-Xlinker",
            ])
            .arg(format!("--soname={name}"));
    }
    let mut dependencies = dynamic::Dependencies::new(&parent, &output, dir.path());
    let header = dir.path().join("api.h");
    for (i, path) in link.iter().enumerate() {
        // Absolute paths cannot become compiler options or response files.
        let input = path.canonicalize()?;
        if existing_output && same_file(&output, &input)? {
            return Err(io::Error::other("cannot overwrite a link input"));
        }
        if !input.is_file() {
            return Err(io::Error::other(format!(
                "expected a regular file: {}",
                path.display()
            )));
        }
        match input.extension().and_then(|s| s.to_str()) {
            Some("c") => {
                let header = if let Some((program, _)) = source {
                    fs::write(&header, program.c_header())?;
                    Some(header.as_path())
                } else {
                    None
                };
                let host = dir.path().join(format!("host-{i}.o"));
                compile(&input, &host, target, header)?;
                command.arg(host);
            }
            Some("o" | "a") => {
                command.arg(input);
            }
            _ if dynamic::is_library(&input) => {
                dependencies.add(&mut command, &input)?;
            }
            _ => {
                return Err(io::Error::other(format!(
                    "expected a regular .c, .o, .a or .so file: {}",
                    path.display()
                )));
            }
        }
    }
    let binary = dir.path().join("artifact");
    run(&mut command, "linker", &binary)?;
    dependencies.validate(&binary)?;
    fs::rename(binary, output)
}
