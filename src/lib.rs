//! The checked program is the common input to all Xeno execution modes.
mod certificate;
pub use certificate::{Certificate, certify, check_certificate};
mod eval;
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod fast;
mod ir;
mod native;
mod ownership;
mod parse;
pub mod project;
mod stdlib;
mod verify;
mod wasm;
use ir::*;
pub use native::NativeTarget;
pub use verify::Verification;

#[derive(Debug)]
pub struct Diagnostic {
    pub offset: Option<usize>,
    pub message: String,
}

impl Diagnostic {
    pub fn render(&self, file: &str, source: &str) -> String {
        match self.offset {
            Some(at) => self.render_at(file, source, at),
            None => format!("error: {}", self.message),
        }
    }

    fn render_at(&self, file: &str, source: &str, offset: usize) -> String {
        let (file, source, offset) = if offset > source.len()
            && let Some((base, lib)) = stdlib::sources(source.len() + 1)
                .find(|(base, lib)| (*base..=*base + lib.text.len()).contains(&offset))
        {
            (lib.path, lib.text, offset - base)
        } else {
            (file, source, offset)
        };
        let at = source.floor_char_boundary(offset.min(source.len()));
        let prefix = &source[..at];
        let number = prefix.bytes().filter(|&c| c == b'\n').count() + 1;
        let start = prefix.rfind('\n').map_or(0, |i| i + 1);
        let line = source[start..].lines().next().unwrap_or("");
        let indent: String = source[start..at]
            .chars()
            .map(|c| if c == '\t' { c } else { ' ' })
            .collect();
        let column = indent.len() + 1;
        format!(
            "{file}:{number}:{column}: error: {}\n{line}\n{indent}^",
            self.message
        )
    }

    fn tool(message: impl Into<String>) -> Self {
        Self {
            offset: None,
            message: message.into(),
        }
    }

    fn new(offset: usize, message: impl Into<String>) -> Self {
        Self {
            offset: Some(offset),
            message: message.into(),
        }
    }
}

#[derive(Debug)]
pub struct Program {
    arrays: std::collections::BTreeSet<Array>,
    records: Vec<Record>,
    functions: Vec<Function>,
    root_base: usize,
    main: Option<usize>,
    exported: std::ops::Range<usize>,
}

impl Program {
    fn entry(&self) -> Result<usize, Diagnostic> {
        self.main
            .ok_or_else(|| Diagnostic::new(self.root_base, "missing main function"))
    }
}

pub fn compile(source: &str) -> Result<Program, Diagnostic> {
    compile_modules([parse::Module {
        package: None,
        library: false,
        dependencies: &[],
        source,
        base: 0,
    }])
}

fn compile_modules<'s>(
    modules: impl IntoIterator<Item = parse::Module<'s>>,
) -> Result<Program, Diagnostic> {
    let program = parse::program(modules)?;
    check(&program)?;
    Ok(program)
}

fn check(program: &Program) -> Result<(), Diagnostic> {
    let mut symbols = std::collections::HashSet::new();
    for function in &program.functions {
        if function.abi != Abi::Xeno && !symbols.insert(&function.name) {
            return Err(Diagnostic::new(
                function.pos,
                format!("duplicate C symbol '{}'", function.name),
            ));
        }
        ownership::check(function)?;
    }
    Ok(())
}
