use super::{Project, build::compiler_id, digest};
use crate::fast::Module;

impl Project {
    /// Emit a development executable and report the number of package bodies reused.
    pub fn emit_elf(&self, allow_ffi: bool) -> Result<(Vec<u8>, usize), String> {
        let mut program = self.compile().map_err(|err| self.render(&err))?;
        if program.has_c_imports() && !allow_ffi {
            return Err("C imports and link inputs require --allow-ffi".into());
        }
        let cache = self.cache()?;
        self.check_cache(&cache)?;
        let compiler = compiler_id()?;
        let mut start = 0;
        let mut modules = Vec::new();
        for (base, package) in self.sources() {
            let source = base..base + package.source.len();
            // Selected standard library definitions may precede any package.
            while !source.contains(&program.functions[start].pos) {
                start += 1;
            }
            let len = program.functions[start..]
                .iter()
                .take_while(|f| source.contains(&f.pos))
                .count();
            let range = start..start + len;
            let mut targets = Vec::new();
            for f in &mut program.functions[range.clone()] {
                f.call_targets(&mut |id| targets.push(*id));
            }
            let mut imports = Vec::new();
            for &target in &targets {
                if !range.contains(&target) {
                    let f = &program.functions[target];
                    for t in f.locals[..f.params].iter().map(|p| p.ty).chain([f.ret]) {
                        imports.extend_from_slice(t.name().as_bytes());
                        imports.push(0);
                    }
                    imports.push(0);
                }
            }
            let key = digest([
                compiler.as_bytes(),
                package.name.as_bytes(),
                package.version.as_bytes(),
                package.source.as_bytes(),
                &imports,
            ]);
            let path = cache.join(format!("{key}.part"));
            modules.push(Module {
                range,
                base,
                targets,
                path,
                reused: false,
            });
            start += len;
        }
        let bytes = program
            .link(&mut modules)
            .map_err(|err| self.render(&err))?;
        Ok((bytes, modules.iter().filter(|m| m.reused).count()))
    }
}
