use super::{input::Input, output, value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct Evidence {
    proof: Option<PathBuf>,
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
            "--emit-lean" if self.lean.is_none() => &mut self.lean,
            _ => return Err(format!("unexpected evidence option '{name}'")),
        };
        *entry = Some(value(name, args)?.into());
        Ok(())
    }

    pub fn validate(&self, certified: bool, path: &str) -> Result<(), String> {
        if !certified && (self.proof.is_some() || self.lean.is_some()) {
            return Err("proof options require --emit certified-obj or verify --object".into());
        }
        let input = Path::new(path);
        if certified && (input.is_dir() || input.file_name() == Some("Vela.toml".as_ref())) {
            return Err("certified objects require one Vela source file".into());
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
            return Err("certified objects require one Vela source file".into());
        };
        let proof = self.proof()?;
        let bytes = fs::read(object).map_err(|e| format!("{object}: {e}"))?;
        let checked = vela::check_certificate(source, &bytes, proof.as_deref())
            .map_err(|e| input.render(e))?;
        let scope = if proof.is_some() {
            "Lean contract and code"
        } else {
            "SMT contract and Lean code"
        };
        writeln!(
            std::io::stdout().lock(),
            "verified {} in AMD64 object ({scope})",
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
            return Err("certified objects require one Vela source file".into());
        };
        let proof = self.proof()?;
        let cert = vela::certify(source, proof.as_deref()).map_err(|e| input.render(e))?;
        fs::write(out, cert.object).map_err(|e| e.to_string())?;
        if let Some(file) = &self.lean {
            output::new_evidence(file, cert.lean.as_bytes())?;
        }
        Ok(())
    }
}
