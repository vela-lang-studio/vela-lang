use super::{input::Input, value};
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
            return Err("proof options require --emit certified-obj".into());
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

    pub fn build(&self, input: &Input<'_>, out: &Path) -> Result<(), String> {
        let Input::File { source, .. } = input else {
            return Err("certified objects require one Vela source file".into());
        };
        let proof = self.proof()?;
        let cert = vela::certify(source, proof.as_deref()).map_err(|e| input.render(e))?;
        fs::write(out, cert.object).map_err(|e| e.to_string())?;
        if let Some(file) = &self.lean {
            fs::File::create_new(file)
                .and_then(|mut handle| handle.write_all(cert.lean.as_bytes()))
                .map_err(|e| format!("{}: {e}", file.display()))?;
        }
        Ok(())
    }
}
