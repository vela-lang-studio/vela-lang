use super::{Body, I, I32, I64, ValType, wasm};

pub(super) const BUFFER: u32 = 0;
const VECTOR: u32 = 1;

pub(super) const VECTOR_TYPE: ValType = ValType::Ref(wasm::RefType {
    nullable: true,
    heap_type: wasm::HeapType::Concrete(VECTOR),
});

pub(super) fn declare(types: &mut wasm::TypeSection, vectors: bool) {
    use wasm::{FieldType, StorageType::Val};
    types.ty().array(&Val(I64), true);
    if !vectors {
        return;
    }
    types.ty().struct_([
        FieldType {
            element_type: Val(ValType::Ref(wasm::RefType {
                nullable: false,
                heap_type: wasm::HeapType::Concrete(BUFFER),
            })),
            mutable: true,
        },
        FieldType {
            element_type: Val(I32),
            mutable: true,
        },
    ]);
}

pub(super) const BUFFER_TYPE: ValType = ValType::Ref(wasm::RefType {
    nullable: true,
    heap_type: wasm::HeapType::Concrete(BUFFER),
});

pub(super) const DATA: I<'static> = I::StructGet {
    struct_type_index: VECTOR,
    field_index: 0,
};
const SET_DATA: I<'static> = I::StructSet {
    struct_type_index: VECTOR,
    field_index: 0,
};
const SET_LENGTH: I<'static> = I::StructSet {
    struct_type_index: VECTOR,
    field_index: 1,
};

pub(super) const LENGTH: I<'static> = I::StructGet {
    struct_type_index: VECTOR,
    field_index: 1,
};

impl Body<'_> {
    pub(super) fn clear_vector(&mut self, id: u32) {
        self.seq(&[
            I::RefNull(wasm::HeapType::Concrete(VECTOR)),
            I::LocalSet(id),
        ]);
    }

    pub(super) fn vec_new(&mut self) {
        self.seq(&[
            I::I32Const(0),
            I::ArrayNewDefault(BUFFER),
            I::I32Const(0),
            I::StructNew(VECTOR),
        ]);
    }

    pub(super) fn vec_len(&mut self) {
        self.seq(&[LENGTH, I::I64ExtendI32U]);
    }

    pub(super) fn vec_access(&mut self, pos: usize, set: bool) {
        use I::*;
        let (vector, index, value) = (self.vector_temp, self.temp, self.temp + 1);
        if set {
            self.emit(LocalSet(value));
        }
        self.seq(&[
            LocalSet(index),
            LocalSet(vector),
            LocalGet(index),
            LocalGet(vector),
            LENGTH,
            I64ExtendI32U,
            I64GeU,
        ]);
        self.trap_if(pos, "vector index out of bounds");
        self.seq(&[LocalGet(vector), DATA, LocalGet(index), I32WrapI64]);
        if set {
            self.seq(&[LocalGet(value), ArraySet(BUFFER)]);
        } else {
            self.emit(ArrayGet(BUFFER));
        }
        self.clear_vector(vector);
    }

    pub(super) fn vec_pop(&mut self, pos: usize) {
        use I::*;
        let vector = self.vector_temp;
        self.seq(&[LocalTee(vector), LENGTH, I32Eqz]);
        self.trap_if(pos, "cannot pop an empty vector");
        self.seq(&[
            LocalGet(vector),
            LocalGet(vector),
            LENGTH,
            I32Const(1),
            I32Sub,
            SET_LENGTH,
            LocalGet(vector),
            DATA,
            LocalGet(vector),
            LENGTH,
            ArrayGet(BUFFER),
        ]);
        self.clear_vector(vector);
    }

    pub(super) fn vec_push(&mut self, pos: usize) {
        use I::*;
        let (vector, new_buffer, value) = (self.vector_temp, self.vector_temp + 1, self.temp);
        self.seq(&[
            LocalSet(value),
            LocalSet(vector),
            LocalGet(vector),
            LENGTH,
            LocalGet(vector),
            DATA,
            ArrayLen,
            I32Eq,
            If(wasm::BlockType::Empty),
            LocalGet(vector),
            LENGTH,
            I32Const(0),
            I32LtS,
        ]);
        self.trap_if(pos, "vector capacity exceeded");
        // Capacity grows by 2n+1, including the first push into an empty buffer.
        self.seq(&[
            LocalGet(vector),
            LENGTH,
            I32Const(2),
            I32Mul,
            I32Const(1),
            I32Add,
            ArrayNewDefault(BUFFER),
            LocalTee(new_buffer),
            I32Const(0),
            LocalGet(vector),
            DATA,
            I32Const(0),
            LocalGet(vector),
            LENGTH,
            ArrayCopy {
                array_type_index_dst: BUFFER,
                array_type_index_src: BUFFER,
            },
            LocalGet(vector),
            LocalGet(new_buffer),
            RefAsNonNull,
            SET_DATA,
            RefNull(wasm::HeapType::Concrete(BUFFER)),
            LocalSet(new_buffer),
            End,
            LocalGet(vector),
            DATA,
            LocalGet(vector),
            LENGTH,
            LocalGet(value),
            ArraySet(BUFFER),
            LocalGet(vector),
            LocalGet(vector),
            LENGTH,
            I32Const(1),
            I32Add,
            SET_LENGTH,
        ]);
        self.clear_vector(vector);
    }
}
