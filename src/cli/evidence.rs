use super::{input::Input, output, value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct Evidence {
    proof: Option<PathBuf>,
    linked: Option<PathBuf>,
    lean: Option<PathBuf>,
}

impl Evidence {
    pub fn option<'a>(
        &mut self,
        name: &str,
        args: &mut impl Iterator<Item = &'a str>,
    ) -> Result<(), String> {
        let entry = match name {
            "--proof" if self.proof.is_none() => &mut self.proof,
            "--linked" if self.linked.is_none() => &mut self.linked,
            "--emit-lean" if self.lean.is_none() => &mut self.lean,
            _ => return Err(format!("unexpected evidence option '{name}'")),
        };
        *entry = Some(value(name, args)?.into());
        Ok(())
    }

    pub fn validate(&self, certified: bool, path: &str) -> Result<(), String> {
        if !certified && self.linked.is_some() {
            return Err("--linked requires verify --object".into());
        }
        if !certified && (self.proof.is_some() || self.lean.is_some()) {
            return Err("proof options require --emit certified-obj or verify --object".into());
        }
        let input = Path::new(path);
        if certified && (input.is_dir() || input.file_name() == Some("Xeno.toml".as_ref())) {
            return Err("certified objects require one Xeno source file".into());
        }
        Ok(())
    }

    fn proof(&self) -> Result<Option<String>, String> {
        self.proof
            .as_ref()
            .map(|path| fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display())))
            .transpose()
    }

    pub fn verify(&self, input: &Input<'_>, object: &str) -> Result<(), String> {
        let Input::File { source, .. } = input else {
            return Err("certified objects require one Xeno source file".into());
        };
        if let Some(file) = &self.lean {
            if file.extension().is_none_or(|s| s != "lean") {
                return Err("expected a .lean output".into());
            }
            self.check_outputs(input, Path::new(object))?;
        }
        let proof = self.proof()?;
        let bytes = fs::read(object).map_err(|e| format!("{object}: {e}"))?;
        // Both checks consume the same object. Never reopen the linked file
        // after the solver or proof checker has run.
        let matched = if let Some(path) = &self.linked {
            let image = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let len = xeno::check_linked_function(&bytes, &image).map_err(|e| input.render(e))?;
            let digest = Sha256::digest(&image);
            format!("\nmatched {len} linked function bytes\nlinked image sha256 {digest:x}")
        } else {
            String::new()
        };
        let checked = xeno::check_certificate(source, &bytes, proof.as_deref())
            .map_err(|e| input.render(e))?;
        if let Some(path) = &self.lean {
            output::new_evidence(path, checked.lean.as_bytes())?;
        }
        let scope = if proof.is_some() {
            "Lean contract and code"
        } else {
            "SMT contract and Lean code"
        };
        writeln!(
            std::io::stdout().lock(),
            "verified {} in AMD64 object ({scope}){matched}",
            checked.symbol
        )
        .map_err(|err| err.to_string())
    }

    pub fn check_outputs(&self, input: &Input<'_>, object: &Path) -> Result<(), String> {
        if let Some(proof) = &self.proof
            && output::same_file(proof, object)?
        {
            return Err("cannot overwrite a proof input".into());
        }
        if let Some(file) = &self.lean {
            output::destination(input, file)?;
            if output::same_file(file, object)? || file.exists() {
                return Err(format!(
                    "expected a fresh Lean output path: {}",
                    file.display()
                ));
            }
        }
        Ok(())
    }

    pub fn build(&self, input: &Input<'_>, out: &Path) -> Result<(), String> {
        let Input::File { source, .. } = input else {
            return Err("certified objects require one Xeno source file".into());
        };
        let proof = self.proof()?;
        let cert = xeno::certify(source, proof.as_deref()).map_err(|e| input.render(e))?;
        let witness = self
            .lean
            .as_deref()
            .map(|path| (path, cert.lean.as_bytes()));
        output::publish_certificate(out, &cert.object, witness)
    }
}
