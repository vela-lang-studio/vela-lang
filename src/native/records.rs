use super::{Array, Diagnostic, Emitter, Expr, Program, Record, Ty, c_type};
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

impl Emitter<'_> {
    // Array fields have the C member layout, while Vela temporaries use a
    // by-value wrapper. Both ends have the exact checked element type and extent.
    pub(super) fn assign_field(&mut self, target: &str, ty: Ty, value: &str) {
        if let Ty::Array(a) = ty {
            self.line(format_args!(
                "__builtin_memcpy({target}, {value}.items, {});",
                a.size()
            ));
        } else {
            self.line(format_args!("{target} = {value};"));
        }
    }

    pub(super) fn read_field(&mut self, member: String, ty: Ty) -> String {
        if let Ty::Array(a) = ty {
            let result = self.temp();
            let name = c_type(self.program, ty);
            self.line(format_args!("{name} {result};"));
            self.line(format_args!(
                "__builtin_memcpy({result}.items, {member}, {});",
                a.size()
            ));
            result
        } else {
            member
        }
    }

    pub(super) fn array(&mut self, a: Array, elements: &[Expr]) -> Result<String, Diagnostic> {
        let result = self.temp();
        let ty = c_type(self.program, Ty::Array(a));
        self.line(format_args!("{ty} {result};"));
        if elements.len() == 1 && a.count > 1 {
            let init = self.expr(&elements[0])?;
            let i = self.temp();
            self.line(format_args!(
                "for (size_t {i}=0; {i}<{}; ++{i}) {result}.items[{i}] = {init};",
                a.count
            ));
        } else {
            for (i, expr) in elements.iter().enumerate() {
                let value = self.expr(expr)?;
                self.line(format_args!("{result}.items[{i}] = {value};"));
            }
        }
        Ok(result)
    }

    // A projection reads the inline field directly. Only an array used as a
    // value needs the by-value wrapper and a copy of its elements.
    pub(super) fn array_items(&mut self, base: &Expr) -> Result<String, Diagnostic> {
        if let super::Kind::Field(record, index) = &base.kind {
            let field = self.program.record(record.ty).c_field(*index);
            Ok(format!("{}.{field}", self.expr(record)?))
        } else {
            Ok(format!("{}.items", self.expr(base)?))
        }
    }

    pub(super) fn view(
        &mut self,
        view: &super::View,
        result_ty: Ty,
        pos: usize,
    ) -> Result<String, Diagnostic> {
        let ty = c_type(self.program, view.item());
        let qual = if result_ty.is_exclusive() {
            ""
        } else {
            "const "
        };
        let (data, len) = if let Ty::Array(a) = view.base.ty {
            (self.array_items(&view.base)?, a.count.to_string())
        } else if view.base.ty.is_vector_borrow() {
            let owner = self.expr(&view.base)?;
            (
                format!("(({qual}{ty} *)({owner})->data)"),
                format!("vela_rt_vec_len({owner})"),
            )
        } else {
            let base = self.expr(&view.base)?;
            (
                format!("(({qual}{ty} *){base}.data)"),
                format!("{base}.len"),
            )
        };
        let lo = if let Some(lo) = &view.start {
            self.expr(lo)?
        } else {
            "0".into()
        };
        let hi = if let Some(hi) = &view.end {
            self.expr(hi)?
        } else {
            len.clone()
        };
        if view.start.is_some() || view.end.is_some() {
            self.line(format_args!("if ((uint64_t)({lo}) > (uint64_t)({hi}) || (uint64_t)({hi}) > (uint64_t)({len})) vela_rt_fail({pos}, \"slice out of bounds\");"));
        }
        if let Some(limit) = view.limit() {
            self.line(format_args!("if ((uint64_t)({hi}) - (uint64_t)({lo}) > {limit}) vela_rt_fail({pos}, \"slice out of bounds\");"));
        }
        // An empty vector or a zero-length C buffer may have null data.
        let ptr = if view.start.is_some() {
            format!("({lo}) ? {data} + ({lo}) : {data}")
        } else {
            data
        };
        let result = self.temp();
        self.line(format_args!(
            "{} {result} = {{ {ptr}, ({hi}) - ({lo}) }};",
            c_type(self.program, result_ty)
        ));
        Ok(result)
    }

    pub(super) fn slice_slot(
        &mut self,
        base: &str,
        index: &Expr,
        pos: usize,
        ty: Ty,
        write: bool,
    ) -> Result<String, Diagnostic> {
        let i = self.expr(index)?;
        self.line(format_args!("if ((uint64_t)({i}) >= (uint64_t)({base}).len) vela_rt_fail({pos}, \"array index out of bounds\");"));
        let qual = if write { "" } else { "const " };
        let ty = c_type(self.program, ty);
        Ok(format!("(({qual}{ty} *)({base}).data)[{i}]"))
    }

    pub(super) fn array_index(
        &mut self,
        index: &Expr,
        pos: usize,
        a: Array,
    ) -> Result<String, Diagnostic> {
        let i = self.expr(index)?;
        self.line(format_args!(
            "if ((uint64_t)({i}) >= {}) vela_rt_fail({pos}, \"array index out of bounds\");",
            a.count
        ));
        Ok(i)
    }
}
