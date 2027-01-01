use super::{Program, Record, Ty, c_type};
use std::fmt::Write;

impl Record {
    pub(super) fn c_type(&self, id: usize) -> String {
        if self.c_abi {
            format!("struct {}", self.name)
        } else {
            format!("struct vela_rt_s{id}")
        }
    }

    pub(super) fn c_field(&self, index: usize) -> String {
        if self.c_abi {
            self.fields[index].name.clone()
        } else {
            format!("vela_rt_m{index}")
        }
    }
}

impl Program {
    pub(super) fn declare_records(&self, out: &mut String, exported_only: bool) {
        if !exported_only {
            // Vela calls pass arrays by value. C only sees arrays as members.
            for a in &self.arrays {
                let ty = c_type(self, Ty::Array(*a));
                let item = c_type(self, a.element());
                writeln!(out, "{ty} {{ {item} items[{}]; }};", a.count).unwrap();
            }
        }
        for (id, record) in self.records.iter().enumerate() {
            if exported_only && !record.c_abi {
                continue;
            }
            let ty = record.c_type(id);
            // Linked C sources can see this declaration through both a generated
            // header and the driver's implicit include.
            let count = record.fields.len();
            let guard = record
                .c_abi
                .then(|| format!("vela_rt_decl_{}", record.name));
            if let Some(guard) = &guard {
                writeln!(out, "#ifndef {guard}\n#define {guard} {count}").unwrap();
            }
            writeln!(out, "{ty} {{").unwrap();
            for (index, field) in record.fields.iter().enumerate() {
                let member = record.c_field(index);
                if let Ty::Array(a) = field.ty {
                    writeln!(
                        out,
                        "    {} {member}[{}];",
                        c_type(self, a.element()),
                        a.count
                    )
                    .unwrap();
                } else {
                    writeln!(out, "    {} {member};", c_type(self, field.ty)).unwrap();
                }
            }
            writeln!(out, "}};").unwrap();
            if let Some(guard) = guard {
                // A new field can fit entirely within existing tail padding.
                writeln!(
                    out,
                    "#endif\n_Static_assert({guard} == {count}, \"{ty} field count\");"
                )
                .unwrap();
            }
            writeln!(
                out,
                "_Static_assert(sizeof({ty}) == {}, \"{ty} size\");",
                record.size
            )
            .unwrap();
            writeln!(
                out,
                "_Static_assert(_Alignof({ty}) == {}, \"{ty} alignment\");",
                record.align
            )
            .unwrap();
            for (index, field) in record.fields.iter().enumerate() {
                let member = record.c_field(index);
                // Take the address to retain the full extent instead of decaying to a pointer.
                let expected = match field.ty {
                    Ty::Array(a) => format!("{} (*)[{}]", c_type(self, a.element()), a.count),
                    other => format!("{} *", c_type(self, other)),
                };
                writeln!(out, "_Static_assert(_Generic(&(({ty} *)0)->{member}, {expected}: 1, default: 0), \"{ty}.{member} type\");").unwrap();
                writeln!(
                    out,
                    "_Static_assert(offsetof({ty}, {member}) == {}, \"{ty}.{member} offset\");",
                    field.offset
                )
                .unwrap();
            }
        }
    }
}
