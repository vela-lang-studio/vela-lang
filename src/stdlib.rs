pub(super) struct Source {
    pub name: &'static str,
    pub path: &'static str,
    pub text: &'static str,
}

const LIBRARIES: &[Source] = &[
    Source {
        name: "math",
        path: "std/math.vela",
        text: include_str!("../std/math.vela"),
    },
    Source {
        name: "mem",
        path: "std/mem.vela",
        text: include_str!("../std/mem.vela"),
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
