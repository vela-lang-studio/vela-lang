//! A C caller passes pointers and counts. Check them before evaluating contracts.
use super::{Array, Emitter, Ty, c_type};

impl Emitter<'_> {
    pub(super) fn bind_buffers(&mut self) {
        let f = self.function;
        let pos = f.pos;
        let slices = f.locals[..f.params]
            .iter()
            .enumerate()
            .filter_map(|(id, p)| match p.ty {
                Ty::Slice(s) => Some((id, s)),
                _ => None,
            });
        let n = slices.clone().count();
        let disjoint = n > 1 && slices.clone().any(|(_, s)| s.exclusive);
        if disjoint {
            self.line(format_args!("struct xeno_rt_range xeno_rt_ranges[{n}];"));
        }
        for (slot, (id, slice)) in slices.enumerate() {
            let limit = Array::max_count(Ty::Int(slice.item));
            let item = c_type(self.program, Ty::Int(slice.item));
            let write = u8::from(slice.exclusive);
            let save = if disjoint {
                format!("xeno_rt_ranges[{slot}] = ")
            } else {
                String::new()
            };
            self.line(format_args!(
                "{save}xeno_rt_check_buffer(xeno_rt_p{id}, xeno_rt_n{id}, {limit}, sizeof({item}), _Alignof({item}), {write}, {pos});"
            ));
            let ty = c_type(self.program, Ty::Slice(slice));
            self.line(format_args!(
                "{ty} xeno_rt_v{id} = {{ xeno_rt_p{id}, (int64_t)xeno_rt_n{id} }};"
            ));
        }
        if disjoint {
            self.line(format_args!(
                "xeno_rt_disjoint(xeno_rt_ranges, {n}, {pos});"
            ));
        }
    }
}
