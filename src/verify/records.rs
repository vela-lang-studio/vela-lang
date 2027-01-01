use super::{Diagnostic, Expr, Field, Proof, State, Ty};

pub(super) fn select(field: &Field, record: &str) -> String {
    let low = field.offset * 8;
    let high = low + field.ty.bits() - 1;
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
            let padding = high - low - field.ty.bits();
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
    index: usize,
    original: String,
    mut update: String,
) -> String {
    let field = &record.fields[index];
    let low = field.offset * 8;
    let high = low + field.ty.bits();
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
