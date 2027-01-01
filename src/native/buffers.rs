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
            self.line(format_args!("struct vela_rt_range vela_rt_ranges[{n}];"));
        }
        for (slot, (id, slice)) in slices.enumerate() {
            let limit = Array::max_count(Ty::Int(slice.item));
            let item = c_type(self.program, Ty::Int(slice.item));
            let write = u8::from(slice.exclusive);
            let save = if disjoint {
                format!("vela_rt_ranges[{slot}] = ")
            } else {
                String::new()
            };
            self.line(format_args!(
                "{save}vela_rt_check_buffer(vela_rt_p{id}, vela_rt_n{id}, {limit}, sizeof({item}), _Alignof({item}), {write}, {pos});"
            ));
            let ty = c_type(self.program, Ty::Slice(slice));
            self.line(format_args!(
                "{ty} vela_rt_v{id} = {{ vela_rt_p{id}, (int64_t)vela_rt_n{id} }};"
            ));
        }
        if disjoint {
            self.line(format_args!(
                "vela_rt_disjoint(vela_rt_ranges, {n}, {pos});"
            ));
        }
    }
}
