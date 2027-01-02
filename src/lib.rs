//! The checked program is the common input to all Xeno execution modes.
mod backends;
mod diagnostic;
mod frontend;
mod ir;
mod linker;
pub mod project;
mod stdlib;
mod target;
mod verification;

pub use backends::{Certificate, certify, check_certificate};
pub use diagnostic::Diagnostic;
pub use frontend::compile;
pub use ir::Program;
pub use linker::check_linked_function;
pub use target::{ArtifactFormat, NativeTarget};
pub use verification::Verification;
