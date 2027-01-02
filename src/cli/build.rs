use super::output::{destination, publish, same_file};
use super::{evidence::Evidence, input::Input};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use xeno::NativeTarget;

fn default_path(input: &Input<'_>, extension: &str) -> Result<PathBuf, String> {
    let (root, name) = match input {
        Input::File { path, .. } => (
            Path::new("."),
            Path::new(path).file_stem().ok_or("invalid file name")?,
        ),
        Input::Project(p) => (p.root(), p.app().name.as_ref()),
    };
    let dir = root.join(".xeno");
    if dir.is_symlink() {
        return Err(format!("{} is a symlink", dir.display()));
    }
    fs::create_dir_all(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let mut file = std::ffi::OsString::from(if matches!(extension, ".so" | ".a") {
        "lib"
    } else {
        ""
    });
    file.push(name);
    file.push(extension);
    Ok(dir.join(file))
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
fn elf(input: &Input<'_>, program: &xeno::Program, out: &Path) -> Result<(), String> {
    let bytes = program.emit_elf().map_err(|err| input.render(err))?;
    write_elf(out, bytes)
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
pub(super) fn write_elf(out: &Path, bytes: Vec<u8>) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::write(out, bytes)
        .and_then(|_| fs::set_permissions(out, fs::Permissions::from_mode(0o755)))
        .map_err(|e| e.to_string())
}

#[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
fn elf(_: &Input<'_>, _: &xeno::Program, _: &Path) -> Result<(), String> {
    Err("the development backend requires Linux x86-64".into())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Development,
    Certified,
    Native(NativeTarget),
    Header,
    C,
    Wasm,
}

#[derive(Default)]
pub struct Options {
    output: Option<PathBuf>,
    target: Option<Target>,
    links: Vec<PathBuf>,
    allow_ffi: bool,
    verified: bool,
    total: bool,
    evidence: Evidence,
}

impl Options {
    pub fn option<'a>(
        &mut self,
        flag: &str,
        flags: &mut impl Iterator<Item = &'a str>,
    ) -> Result<(), String> {
        match flag {
            "-o" if self.output.is_none() => {
                self.output = Some(PathBuf::from(super::value(flag, flags)?))
            }
            "--proof" | "--emit-lean" => self.evidence.option(flag, flags)?,
            "--link" => self.links.push(PathBuf::from(super::value(flag, flags)?)),
            "--verified" if !self.verified => self.verified = true,
            "--total" if !self.total => self.total = true,
            "--allow-ffi" if !self.allow_ffi => self.allow_ffi = true,
            "--release" if self.target.is_none() => {
                self.target = Some(Target::Native(NativeTarget::Executable))
            }
            "--emit" | "--target" if self.target.is_none() => {
                self.target = Some(match super::value(flag, flags)? {
                    "wasm" => Target::Wasm,
                    "certified-obj" if flag == "--emit" => Target::Certified,
                    "static" if flag == "--emit" => Target::Native(NativeTarget::Static),
                    "shared" if flag == "--emit" => Target::Native(NativeTarget::Shared),
                    "obj" if flag == "--emit" => Target::Native(NativeTarget::Object),
                    "freestanding" if flag == "--emit" => {
                        Target::Native(NativeTarget::Freestanding)
                    }
                    "header" if flag == "--emit" => Target::Header,
                    "c" if flag == "--emit" => Target::C,
                    name => return Err(format!("unknown target '{name}'")),
                })
            }
            _ => return Err(format!("unexpected build option '{flag}'")),
        }
        Ok(())
    }

    fn checks_ir(&self) -> bool {
        self.verified || self.total
    }

    pub fn validate(&self, path: &str) -> Result<(), String> {
        self.evidence
            .validate(self.target == Some(Target::Certified), path)?;
        if self.target == Some(Target::Certified) && (self.checks_ir() || self.allow_ffi) {
            return Err("certified-obj already checks its contract and cannot use --verified, --total or --allow-ffi".into());
        }
        if !self.links.is_empty() {
            if !matches!(self.target, Some(Target::Native(target)) if target.links()) {
                return Err("--link requires --release or --emit shared".into());
            }
            if self.checks_ir() {
                return Err("verified builds cannot link external code".into());
            }
            if !self.allow_ffi {
                return Err("link inputs require --allow-ffi".into());
            }
        }
        Ok(())
    }

    pub fn run(&self, input: &Input<'_>) -> Result<(), String> {
        let target = self.target.unwrap_or(Target::Development);
        if matches!(
            target,
            Target::Development | Target::Native(NativeTarget::Executable)
        ) {
            input.require_application()?;
        }
        let (extension, key) = match target {
            Target::Development => ("", Some("native")),
            Target::Certified => (".o", None),
            Target::Wasm => (".wasm", Some("wasm")),
            Target::Native(NativeTarget::Executable) => ("", None),
            Target::Native(NativeTarget::Static) => (".a", None),
            Target::Native(NativeTarget::Shared) => (".so", None),
            Target::Native(NativeTarget::Object | NativeTarget::ApplicationObject) => (".o", None),
            Target::Native(NativeTarget::Freestanding) => (".bare.o", None),
            Target::C => (".c", None),
            // Library names such as stdint must not shadow C headers on the include path.
            Target::Header if input.library().is_some() => (".xeno.h", None),
            Target::Header => (".h", None),
        };
        let report = |err| input.render(err);
        let verified = if self.checks_ir() {
            let program = input.compile()?;
            let (_, summary) = super::verify_ir(input, &program, self.total)?;
            let _ = writeln!(std::io::stderr().lock(), "{summary}");
            Some(program)
        } else {
            None
        };
        let mut packages = String::new();
        let emit = |out: &Path| {
            #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
            if let Input::Project(project) = input
                && target == Target::Development
                && verified.is_none()
            {
                let elf = project.emit_elf(self.allow_ffi)?;
                let reused = elf.reused_packages;
                let compiled = project.packages().len() - reused;
                packages = format!(
                    "\nELF packages compiled={compiled} reused={reused} checked_functions={}",
                    elf.checked_functions
                );
                return write_elf(out, elf.bytes);
            }
            let program = verified.map_or_else(|| input.compile(), Ok)?;
            if program.has_c_imports() && !self.allow_ffi && target != Target::Header {
                return Err("C imports and link inputs require --allow-ffi".into());
            }
            let bytes = match target {
                Target::Native(native) => {
                    let native = if native == NativeTarget::Object {
                        program.object_target()
                    } else {
                        native
                    };
                    return program
                        .build_native(native, out, &self.links)
                        .map_err(report);
                }
                Target::Certified => unreachable!("already checked before regular lowering"),
                Target::Development => return elf(input, &program, out),
                Target::Wasm => program.emit_wasm().map_err(report)?,
                Target::Header => program.c_header().into_bytes(),
                Target::C => {
                    let native = if input.library().is_some() {
                        NativeTarget::Object
                    } else {
                        NativeTarget::Executable
                    };
                    program.emit_c(native).map_err(report)?.into_bytes()
                }
            };
            fs::write(out, bytes).map_err(|e| e.to_string())
        };
        let path = match &self.output {
            Some(path) => path.clone(),
            None => default_path(input, extension)?,
        };
        destination(input, &path)?;
        self.evidence.check_outputs(input, &path)?;
        for link in &self.links {
            if same_file(link, &path)? {
                return Err("cannot overwrite a link input".into());
            }
        }
        let cached = if target == Target::Certified {
            self.evidence.build(input, &path)?;
            false
        } else if matches!(target, Target::Native(_)) {
            // The native publisher uses the final filename for the shared library's SONAME.
            emit(&path)?;
            false
        } else if let (Input::Project(project), Some(key)) = (input, key) {
            let artifact = project.build(key, b"", emit)?;
            publish(&path, |out| {
                fs::copy(&artifact.path, out)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })?;
            artifact.cached
        } else {
            publish(&path, emit)?;
            false
        };
        let _ = writeln!(
            std::io::stderr().lock(),
            "{} {}{packages}",
            if cached { "cached" } else { "built" },
            path.display()
        );
        Ok(())
    }
}
