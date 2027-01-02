//! Link separately compiled native inputs or archive them for later use.
use crate::{Diagnostic, NativeTarget, Program, ir::Abi};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs, io};

mod archive;
mod dynamic;
mod elf64;

pub use elf64::check_linked_function;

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
    let result = command.output()?;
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
        NativeTarget::Object
            | NativeTarget::ApplicationObject
            | NativeTarget::Shared
            | NativeTarget::Static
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
    run(
        command.arg(source).arg("-o").arg(object),
        "C compiler",
        object,
    )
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
        if !(self.links() || self == NativeTarget::Static) || inputs.is_empty() {
            return Err(Diagnostic::tool(
                "link requires an executable, shared or static target and at least one input",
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

fn inputs(output: &Path, paths: &[PathBuf]) -> io::Result<Vec<PathBuf>> {
    let exists = output.try_exists()?;
    paths
        .iter()
        .map(|path| {
            // Absolute paths cannot become compiler options or response files.
            let input = path
                .canonicalize()
                .map_err(|e| io::Error::other(format!("{}: {e}", path.display())))?;
            if exists && same_file(output, &input)? {
                return Err(io::Error::other("cannot overwrite a link input"));
            }
            if !input.is_file() {
                return Err(io::Error::other(format!(
                    "expected a regular file: {}",
                    path.display()
                )));
            }
            Ok(input)
        })
        .collect()
}

fn produce(
    target: NativeTarget,
    output: &Path,
    link: &[PathBuf],
    source: Option<(&Program, &str)>,
) -> io::Result<()> {
    if source.is_some() && !target.links() && !link.is_empty() {
        return Err(io::Error::other(
            "only executables or shared libraries accept link inputs",
        ));
    }
    let output = std::path::absolute(output)?;
    if output.symlink_metadata().is_ok_and(|m| !m.is_file()) {
        return Err(io::Error::other("output must be a regular file"));
    }
    let mut units = inputs(&output, link)?;
    let parent = output
        .parent()
        .ok_or_else(|| io::Error::other("invalid output path"))?
        .canonicalize()?;
    let dir = tempfile::tempdir_in(parent)?;
    if let Some((_, source)) = source {
        let unit = dir.path().join("program.c");
        let object = dir.path().join("program.o");
        fs::write(&unit, source)?;
        compile(&unit, &object, target, None)?;
        if !target.links() && target != NativeTarget::Static {
            if target == NativeTarget::Freestanding {
                check_freestanding(&object)?;
            }
            return fs::rename(object, output);
        }
        units.insert(0, object);
    }
    if target == NativeTarget::Static {
        let archive = dir.path().join("artifact.a");
        archive::create(&archive, &units)?;
        return fs::rename(archive, output);
    }
    let program = source.map(|(program, _)| program);
    compile_hosts(target, dir.path(), program, &mut units)?;
    let binary = link_units(target, dir.path(), program, &units, &output)?;
    fs::rename(binary, output)
}

fn compile_hosts(
    target: NativeTarget,
    dir: &Path,
    program: Option<&Program>,
    units: &mut [PathBuf],
) -> io::Result<()> {
    let mut header = None;
    for (i, input) in units.iter_mut().enumerate() {
        if !input.extension().is_some_and(|ext| ext == "c") {
            continue;
        }
        if header.is_none()
            && let Some(program) = program
        {
            let path = dir.join("api.h");
            fs::write(&path, program.c_header())?;
            header = Some(path);
        }
        let object = dir.join(format!("host-{i}.o"));
        compile(input, &object, target, header.as_deref())?;
        *input = object;
    }
    Ok(())
}

fn link_units(
    target: NativeTarget,
    dir: &Path,
    program: Option<&Program>,
    units: &[PathBuf],
    output: &Path,
) -> io::Result<PathBuf> {
    let mut command = cc();
    command.env_remove("LD_RUN_PATH");
    let soname = (target == NativeTarget::Shared)
        .then(|| library_name(output))
        .transpose()?;
    if let Some(name) = soname {
        if let Some(program) = program {
            restrict_exports(&mut command, program, dir)?;
        }
        command
            .args([
                "-shared",
                "-Wl,-z,defs,-z,text,-Bsymbolic-functions,--no-allow-shlib-undefined",
                "-Xlinker",
            ])
            .arg(format!("--soname={name}"));
    }
    let mut dependencies = dynamic::Dependencies::new(dir.parent().unwrap(), output, dir);
    // With no root object there are no references to pull members out of an archive.
    let whole_archives = target == NativeTarget::Shared
        && !units
            .iter()
            .any(|p| p.extension().is_some_and(|s| s == "o"));
    for input in units {
        match input.extension().and_then(|s| s.to_str()) {
            Some("a") if whole_archives => {
                command
                    .arg("-Wl,--push-state,--whole-archive")
                    .arg(input)
                    .arg("-Wl,--pop-state");
            }
            Some("o" | "a") => {
                command.arg(input);
            }
            _ if dynamic::is_library(input) => {
                dependencies.add(&mut command, input)?;
            }
            _ => {
                return Err(io::Error::other(format!(
                    "expected a regular .c, .o, .a or .so file: {}",
                    input.display()
                )));
            }
        }
    }
    let binary = dir.join("artifact");
    run(command.arg("-o").arg(&binary), "linker", &binary)?;
    let exports = dependencies.validate(&binary, soname)?;
    if whole_archives && exports == 0 {
        return Err(io::Error::other("no exported symbols in archive inputs"));
    }
    Ok(binary)
}
