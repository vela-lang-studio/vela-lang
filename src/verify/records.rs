use super::{Diagnostic, Expr, Field, Proof, State, Ty};

pub(super) fn select(field: &Field, record: &str) -> String {
    extract(record, field.offset, field.size)
}

pub(super) fn extract(record: &str, offset: u32, size: u32) -> String {
    let low = offset * 8;
    let high = low + size * 8 - 1;
    format!("((_ extract {high} {low}) {record})")
}

impl Proof<'_> {
    pub(super) fn construct(
        &mut self,
        state: &mut State,
        ty: Ty,
        fields: &[(usize, Expr)],
    ) -> Result<String, Diagnostic> {
        // Evaluate in source order before packing from the highest address down.
        let mut values = vec![String::new(); fields.len()];
        for (index, expr) in fields {
            values[*index] = self.expr(state, expr)?;
        }
        let record = self.program.record(ty);
        let mut high = record.size * 8;
        let mut parts = vec![];
        for (field, value) in record.fields.iter().zip(values).rev() {
            let low = field.offset * 8;
            let padding = high - low - field.size * 8;
            if padding != 0 {
                parts.push(format!("(_ bv0 {padding})"));
            }
            parts.push(value);
            high = low;
        }
        let packed = parts
            .into_iter()
            .reduce(|hi, lo| format!("(concat {hi} {lo})"))
            .expect("nonempty struct");
        Ok(self.bind(ty, packed))
    }
}

pub(super) fn replace(
    record: &super::Record,
    path: &super::FieldPath,
    original: String,
    mut update: String,
) -> String {
    let low = path.offset * 8;
    let high = low + path.size * 8;
    if low > 0 {
        update = format!("(concat {update} ((_ extract {} 0) {original}))", low - 1);
    }
    if high < record.size * 8 {
        update = format!(
            "(concat ((_ extract {} {high}) {original}) {update})",
            record.size * 8 - 1
        );
    }
    update
}

pub(super) fn inputs(
    records: &[super::Record],
    ty: Ty,
    base: u32,
    prefix: &str,
    term: &str,
    out: &mut Vec<(String, Ty, String)>,
    remaining: &mut usize,
) -> bool {
    if let Ty::Array(a) = ty {
        for i in 0..a.count {
            if *remaining == 0 {
                return true;
            }
            *remaining -= 1;
            out.push((
                format!("{prefix}[{i}]"),
                a.element(),
                extract(term, base + i * a.align(), a.align()),
            ));
        }
        return false;
    }
    let Ty::Record(id) = ty else {
        unreachable!("expected aggregate")
    };
    for field in &records[id].fields {
        if *remaining == 0 {
            return true;
        }
        let name = format!("{prefix}.{}", field.name);
        let offset = base + field.offset;
        if matches!(field.ty, Ty::Array(_) | Ty::Record(_)) {
            if inputs(records, field.ty, offset, &name, term, out, remaining) {
                return true;
            }
        } else {
            *remaining -= 1;
            out.push((name, field.ty, extract(term, offset, field.size)));
        }
    }
    false
}
