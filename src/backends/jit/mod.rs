use crate::{Diagnostic, Program};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};

fn host_error(error: io::Error) -> Diagnostic {
    Diagnostic::tool(format!("Node.js Wasm JIT: {error}"))
}

impl Program {
    /// Compile and run main with V8 Liftoff. Failure to start the JIT is an error.
    pub fn run_jit(&self, input: &mut dyn Read, output: &mut dyn Write) -> Result<(), Diagnostic> {
        let entry = &self.functions[self.entry()?];
        let wasm = self.emit_wasm()?;
        let mut child = Command::new("node")
            .env_remove("NODE_OPTIONS")
            .args([
                "--liftoff",
                "--liftoff-only",
                "--no-wasm-jitless",
                "--no-wasm-lazy-compilation",
                "-e",
                include_str!("../../../scripts/wasm.cjs"),
                "--",
                "xeno-pipe",
            ])
            .arg(entry.pos.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(host_error)?;
        let result = drive(&mut child, &wasm, input, output);
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait().map_err(host_error)?;
        result?;
        if !status.success() {
            return Err(Diagnostic::tool(format!("Node.js Wasm JIT: {status}")));
        }
        Ok(())
    }
}

// Each response is a little-endian u16 event plus its u32 source offset.
// The runner requests a single input byte so interactive streams need no EOF up front.
fn drive(
    child: &mut Child,
    wasm: &[u8],
    input: &mut dyn Read,
    output: &mut dyn Write,
) -> Result<(), Diagnostic> {
    let mut to = child.stdin.take().unwrap();
    let mut from = BufReader::new(child.stdout.take().unwrap());
    let len = u32::try_from(wasm.len()).map_err(|_| Diagnostic::tool("JIT module too large"))?;
    to.write_all(&len.to_le_bytes()).map_err(host_error)?;
    to.write_all(wasm).map_err(host_error)?;
    loop {
        let mut frame = [0; 6];
        from.read_exact(&mut frame).map_err(host_error)?;
        let code = u16::from_le_bytes(frame[..2].try_into().unwrap());
        let pos = u32::from_le_bytes(frame[2..].try_into().unwrap()) as usize;
        let io_error = |e: io::Error| Diagnostic::new(pos, e.to_string());
        match code {
            0..=255 => output.write_all(&[code as u8]).map_err(io_error)?,
            256 => {
                output.flush().map_err(io_error)?;
                let mut byte = [0];
                let n = match input.read_exact(&mut byte) {
                    Ok(()) => i16::from(byte[0]),
                    Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => -1,
                    Err(e) => return Err(io_error(e)),
                };
                to.write_all(&n.to_le_bytes()).map_err(host_error)?;
            }
            257 | 259 => {
                let mut reason = String::new();
                from.read_to_string(&mut reason).map_err(host_error)?;
                return Err(if code == 257 {
                    Diagnostic::new(pos, reason)
                } else {
                    Diagnostic::tool(format!("Node.js Wasm JIT: {reason}"))
                });
            }
            258 if pos == 0 => {
                // No more input can be requested after the terminal event.
                drop(to);
                if from.fill_buf().map_err(host_error)?.is_empty() {
                    return Ok(());
                }
                return Err(Diagnostic::tool("invalid response from Wasm JIT"));
            }
            _ => return Err(Diagnostic::tool("invalid response from Wasm JIT")),
        }
    }
}
