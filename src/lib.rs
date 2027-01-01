//! The checked program is the common input to all Vela execution modes.
mod eval;
mod ir;
mod parse;
mod verify;
use ir::*;
pub use verify::Verification;

#[derive(Debug)]
pub struct Diagnostic {
    pub offset: usize,
    pub message: String,
}

impl Diagnostic {
    fn new(offset: usize, message: impl Into<String>) -> Self {
        Self {
            offset,
            message: message.into(),
        }
    }
}

#[derive(Debug)]
pub struct Program {
    functions: Vec<Function>,
    main: Option<usize>,
}

impl Program {
    fn entry(&self) -> Result<usize, Diagnostic> {
        self.main
            .ok_or_else(|| Diagnostic::new(0, "missing main function"))
    }
}

pub fn compile(source: &str) -> Result<Program, Diagnostic> {
    parse::program(source)
}
