use super::{Project, read_text, reject_link};
use crate::{Diagnostic, Program, frontend::Module, ir::Abi};
use std::fs;
use std::path::{Path, PathBuf};

/// A test entry with its own source and the project's resolved library snapshot.
pub struct ProjectTest<'p> {
    project: &'p Project,
    path: PathBuf,
    source: String,
    base: usize,
}

impl Project {
    // Each test supplies its own entry in place of the application.
    fn libraries(&self) -> impl Iterator<Item = Module<'_>> {
        self.modules().filter(|module| module.library)
    }

    /// Read tests/*.xeno in path order. Resolve with Entry::PreferLibrary to
    /// expose the root library even when the project also has an application.
    pub fn tests(&self) -> Result<Vec<ProjectTest<'_>>, String> {
        let dir = self.root.join("tests");
        reject_link(&dir)?;
        let report = |e| format!("{}: {e}", dir.display());
        let mut paths = Vec::new();
        if super::entry_exists(&dir)? {
            for entry in fs::read_dir(&dir).map_err(report)? {
                let path = entry.map_err(report)?.path();
                if path.extension().is_some_and(|ext| ext == "xeno") {
                    paths.push(path);
                }
            }
        }
        if paths.is_empty() {
            return Err(format!(
                "{}: no tests found, expected tests/*.xeno",
                self.root.display()
            ));
        }
        paths.sort_unstable();
        let base = self
            .libraries()
            .map(|m| m.base + m.source.len() + 1)
            .last()
            .unwrap_or(0);
        paths
            .into_iter()
            .map(|path| {
                Ok(ProjectTest {
                    project: self,
                    source: read_text(&path)?,
                    path,
                    base,
                })
            })
            .collect()
    }
}

impl ProjectTest<'_> {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Compile as a consumer of the direct dependencies and any root library.
    pub fn compile(&self) -> Result<Program, Diagnostic> {
        let root = self.project.app();
        let mut dependencies = root.dependencies.clone();
        if root.is_library() {
            dependencies.push(root.name.clone());
        }
        let test = Module {
            // A package entry requires main. This name cannot shadow a real package.
            package: Some(("<test>", &root.version)),
            library: false,
            dependencies: &dependencies,
            source: &self.source,
            base: self.base,
        };
        let mut program = crate::frontend::compile_modules(self.project.libraries().chain([test]))?;
        // The test calls library bodies internally, after checking the full C interface.
        for function in &mut program.functions {
            if function.pos < self.base && function.abi == Abi::ExportC {
                function.abi = Abi::Xeno;
            }
        }
        Ok(program)
    }

    /// Render an offset against the libraries, test entry and standard library.
    pub fn render(&self, err: &Diagnostic) -> String {
        if let Some(at) = err.offset
            && at >= self.base
        {
            err.render_at(&self.path.to_string_lossy(), &self.source, at - self.base)
        } else {
            self.project.render(err)
        }
    }
}
