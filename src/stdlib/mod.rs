pub(super) struct Source {
    pub name: &'static str,
    pub path: &'static str,
    pub text: &'static str,
}

const LIBRARIES: &[Source] = &[
    Source {
        name: "math",
        path: "std/math.xeno",
        text: include_str!("../../std/math.xeno"),
    },
    Source {
        name: "mem",
        path: "std/mem.xeno",
        text: include_str!("../../std/mem.xeno"),
    },
    Source {
        name: "bytes",
        path: "std/bytes.xeno",
        text: include_str!("../../std/bytes.xeno"),
    },
];

pub(super) fn reserved(name: &str) -> bool {
    LIBRARIES.iter().any(|lib| lib.name == name)
}

// Each file has a distinct EOF. Keep offsets stable regardless of which modules are used.
pub(super) fn sources(start: usize) -> impl Iterator<Item = (usize, &'static Source)> {
    LIBRARIES.iter().scan(start, |next, lib| {
        let base = *next;
        *next += lib.text.len() + 1;
        Some((base, lib))
    })
}

// Every declared application and dependency function is a verification root.
// Only the functions supplied implicitly by the toolchain may be removed.
pub(super) fn link<T>(
    program: &mut crate::Program,
    groups: &mut [(crate::ir::Group, T)],
    embedded: impl Iterator<Item = usize>,
) {
    let mut keep = vec![true; program.functions.len()];
    for id in embedded {
        keep[id] = false;
    }
    // A reused body still needs the standard operations it references.
    for (group, _) in groups.iter() {
        for &id in &group.imports {
            keep[id] = true;
        }
    }
    let mut pending: Vec<_> = (0..keep.len()).filter(|&id| keep[id]).collect();
    while let Some(id) = pending.pop() {
        program.functions[id].call_targets(&mut |target| {
            if !keep[*target] {
                keep[*target] = true;
                pending.push(*target);
            }
        });
    }
    let mut index = vec![0; keep.len() + 1];
    for (id, &used) in keep.iter().enumerate() {
        index[id + 1] = index[id] + usize::from(used);
    }
    if index[keep.len()] == keep.len() {
        return;
    }
    let mut flags = keep.into_iter();
    program.functions.retain(|_| flags.next().unwrap());
    for function in &mut program.functions {
        function.call_targets(&mut |target| *target = index[*target]);
    }
    for (group, _) in groups {
        group.range = index[group.range.start]..index[group.range.end];
        for id in &mut group.imports {
            *id = index[*id];
        }
    }
    program.main = program.main.map(|id| index[id]);
    program.exported = index[program.exported.start]..index[program.exported.end];
}
