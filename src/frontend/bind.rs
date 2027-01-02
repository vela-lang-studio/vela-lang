//! Bind dependency-ordered modules and decide which bodies must be checked.
use super::{
    Diagnostic, Function, Group, HashMap, HashSet, Program, Record, declarations::definitions, lex,
};

pub(crate) struct Module<'s> {
    pub package: Option<(&'s str, &'s str)>,
    pub library: bool,
    pub dependencies: &'s [String],
    pub source: &'s str,
    pub base: usize,
}

pub(crate) fn program<'s>(
    modules: impl IntoIterator<Item = Module<'s>>,
) -> Result<Program, Diagnostic> {
    bind::<()>(modules, None).map(|plan| plan.program)
}

type Reuse<'a, T> = dyn FnMut(&Module<'_>, &[Record], &[Function], &[usize]) -> (bool, T) + 'a;

pub(crate) struct LinkPlan<T> {
    program: Program,
    groups: Vec<(Group, T)>,
}

impl<T> LinkPlan<T> {
    // Never expose a partial program as an owned, fully checked Program.
    pub(crate) fn link_to<R>(self, link: impl FnOnce(&Program, Vec<(Group, T)>) -> R) -> R {
        link(&self.program, self.groups)
    }
}

// Skipped bodies have a checked machine-code replacement. This partial program
// is for development linking only, never for interpretation or verification.
pub(crate) fn bind<'s, T>(
    modules: impl IntoIterator<Item = Module<'s>>,
    mut reuse: Option<&mut Reuse<'_, T>>,
) -> Result<LinkPlan<T>, Diagnostic> {
    let mut groups = Vec::new();
    let mut functions = Vec::new();
    let mut records = Vec::new();
    let mut arrays = std::collections::BTreeSet::new();
    let mut namespaces = HashMap::new();
    let mut main = None;
    let mut exported = 0..0;
    let mut loaded = HashMap::new();
    let modules: Vec<_> = modules.into_iter().collect();
    let (root_base, std_base) = modules
        .last()
        .map_or((0, 0), |m| (m.base, m.base + m.source.len() + 1));
    for module in modules {
        let mut imports = HashMap::new();
        for name in module.dependencies {
            let namespace = namespaces.get(name.as_str()).ok_or_else(|| {
                Diagnostic::new(module.base, format!("missing dependency '{name}'"))
            })?;
            imports.insert(name.as_str(), namespace);
        }
        let tokens = lex(module.source, module.base)?;
        for (base, lib) in crate::stdlib::sources(std_base) {
            if !loaded.contains_key(lib.name)
                && tokens
                    .windows(2)
                    .any(|pair| pair[0].text == lib.name && pair[1].text == "::")
            {
                let ids = definitions(
                    Some(lib.name),
                    lex(lib.text, base)?,
                    &mut functions,
                    &mut records,
                    &mut arrays,
                    HashMap::new(),
                    false,
                )?;
                loaded.insert(lib.name, ids);
            }
        }
        imports.extend(loaded.iter().map(|(&name, ids)| (name, ids)));
        let first = functions.len();
        let (skip, targets) = if let Some(reuse) = reuse.as_mut() {
            // References are remapped by first occurrence. Repeated calls share one
            // import slot and contribute the full parameter list to the key once.
            let mut seen = HashSet::new();
            let targets: Vec<_> = tokens
                .windows(4)
                .filter(|w| w[1].text == "::" && w[3].text == "(")
                .filter_map(|w| imports.get(w[0].text)?.functions.get(w[2].text))
                .copied()
                .filter(|&id| functions[id].public)
                .filter(|&id| seen.insert(id))
                .collect();
            let (skip, artifact) = reuse(&module, &records, &functions, &targets);
            (skip, Some((targets, artifact)))
        } else {
            (false, None)
        };
        let ids = definitions(
            module.package.map(|p| p.0),
            tokens,
            &mut functions,
            &mut records,
            &mut arrays,
            imports,
            skip,
        )?;
        if let Some((imports, artifact)) = targets {
            groups.push((
                Group {
                    range: first..functions.len(),
                    imports,
                },
                artifact,
            ));
        }
        main = ids.functions.get("main").copied();
        if module.library
            && let Some(id) = main
        {
            return Err(Diagnostic::new(
                functions[id].pos,
                "a library cannot define main",
            ));
        }
        if !module.library && module.package.is_some() && main.is_none() {
            return Err(Diagnostic::new(module.base, "missing main function"));
        }
        if ids.functions.is_empty() && ids.records.is_empty() {
            return Err(Diagnostic::new(module.base, "expected a function"));
        }
        exported = first..functions.len();
        if let Some((name, _)) = module.package {
            namespaces.insert(name, ids);
            if let Some(id) = main {
                exported = id..id + 1;
            }
        }
    }
    let mut program = Program {
        arrays,
        records,
        root_base,
        main,
        functions,
        exported,
    };
    if !loaded.is_empty() {
        crate::stdlib::link(
            &mut program,
            &mut groups,
            loaded
                .values()
                .flat_map(|ns| ns.functions.values().copied()),
        );
    }
    super::check(&program)?;
    Ok(LinkPlan { program, groups })
}
