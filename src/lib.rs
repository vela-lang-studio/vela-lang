//! The checked program is the common input to all Vela execution modes.
mod parse;

use std::io::{Read, Write};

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
    body: i64,
}

pub fn compile(source: &str) -> Result<Program, Diagnostic> {
    parse::program(source)
}

impl Program {
    pub fn run(&self, _input: &mut dyn Read, output: &mut dyn Write) -> Result<(), Diagnostic> {
        writeln!(output, "{}", self.body).map_err(|err| Diagnostic::new(0, err.to_string()))
    }
}
