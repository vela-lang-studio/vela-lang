//! Execution and code generation for checked programs.
mod c;
mod certified_amd64;
mod interpreter;
mod jit;
mod wasm;
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod x86_64;

use crate::{
    Diagnostic, Program,
    ir::{Abi, LinkInput},
};
pub use certified_amd64::{Certificate, certify, check_certificate};
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
pub(crate) use x86_64::Fragment;

impl Program {
    /// Check linkage before any test in a batch starts executing.
    pub fn check_execution_abi(&self, interpreted: bool) -> Result<(), Diagnostic> {
        if !interpreted {
            return self.link_input().require_xeno_abi();
        }
        if let Some(import) = self.first_c_import() {
            return Err(Diagnostic::new(
                import.pos,
                "interpreter cannot execute programs with C imports",
            ));
        }
        Ok(())
    }
}

impl LinkInput<'_> {
    fn require_xeno_abi(&self) -> Result<(), Diagnostic> {
        let Some(first) = self.functions.iter().find(|f| f.abi != Abi::Xeno) else {
            return Ok(());
        };
        if let Some(import) = self.first_c_import() {
            return Err(Diagnostic::new(
                import.pos,
                "Wasm and development ELF do not support C ABI imports. Link an application with xeno build --release --allow-ffi --link PATH",
            ));
        }
        Err(Diagnostic::new(
            first.pos,
            "Wasm and development ELF do not support C ABI exports. Use the interpreter for tests, xeno build --emit obj for C callers or xeno build --release for applications",
        ))
    }
}
