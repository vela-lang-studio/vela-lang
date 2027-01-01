//! The checked program is the common input to all Vela execution modes.
mod eval;
mod ir;
mod parse;
pub mod project;
use ir::*;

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
    body: Block,
}

pub fn compile(source: &str) -> Result<Program, Diagnostic> {
    parse::program(source)
}
