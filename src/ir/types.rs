#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    Record(usize),
    Vector(Integer),
    VectorRef(Borrow),
    Str,
    Unit,
    Int(Integer),
    Array(Array),
    Slice(Borrow),
    Bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Integer {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Borrow {
    pub item: Integer,
    pub exclusive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Array {
    pub item: Integer,
    pub count: u32,
}

impl Array {
    pub fn max_count(element: Ty) -> i64 {
        65_536 / i64::from(element.bits() / 8)
    }

    pub fn element(self) -> Ty {
        Ty::Int(self.item)
    }

    pub fn align(self) -> u32 {
        self.element().bits() / 8
    }

    pub fn size(self) -> u32 {
        self.count * self.align()
    }
}

impl Ty {
    pub const I8: Self = Self::Int(Integer::I8);
    pub const U8: Self = Self::Int(Integer::U8);
    pub const I16: Self = Self::Int(Integer::I16);
    pub const U16: Self = Self::Int(Integer::U16);
    pub const I32: Self = Self::Int(Integer::I32);
    pub const U32: Self = Self::Int(Integer::U32);
    pub const I64: Self = Self::Int(Integer::I64);
    pub const U64: Self = Self::Int(Integer::U64);

    pub fn integer(name: &str) -> Option<Self> {
        Some(match name {
            "i8" => Self::I8,
            "u8" => Self::U8,
            "i16" => Self::I16,
            "u16" => Self::U16,
            "i32" => Self::I32,
            "u32" => Self::U32,
            "i64" => Self::I64,
            "u64" => Self::U64,
            _ => return None,
        })
    }

    pub fn is_integer(self) -> bool {
        matches!(self, Self::Int(_))
    }

    pub fn is_aggregate(self) -> bool {
        matches!(self, Self::Record(_) | Self::Array(_))
    }

    pub fn array(self) -> Array {
        let Self::Array(a) = self else {
            unreachable!("expected fixed array")
        };
        a
    }

    pub fn bits(self) -> u32 {
        match self {
            Self::I8 | Self::U8 => 8,
            Self::I16 | Self::U16 => 16,
            Self::I32 | Self::U32 => 32,
            Self::I64 | Self::U64 => 64,
            _ => unreachable!("expected integer type"),
        }
    }

    pub fn signed(self) -> bool {
        matches!(self, Self::I8 | Self::I16 | Self::I32 | Self::I64)
    }

    pub fn min(self) -> i128 {
        if self.signed() {
            -(1 << (self.bits() - 1))
        } else {
            0
        }
    }

    pub fn max(self) -> i128 {
        (1 << (self.bits() - u32::from(self.signed()))) - 1
    }

    // For these casts, a set high bit changes the sign even when all 64 bits fit.
    pub fn needs_sign_check(self, source: Ty) -> bool {
        (self == Ty::U64 && source.signed()) || (source == Ty::U64 && self.signed())
    }

    pub fn is_exclusive(self) -> bool {
        matches!(self, Self::Slice(b) | Self::VectorRef(b) if b.exclusive)
    }

    pub fn sequence_element(self) -> Self {
        match self {
            Self::Slice(b) | Self::VectorRef(b) => Self::Int(b.item),
            Self::Vector(item) => Self::Int(item),
            Self::Str => Self::I64,
            _ => unreachable!("expected a logical sequence"),
        }
    }

    pub fn is_borrow(self) -> bool {
        matches!(self, Self::Slice(_) | Self::VectorRef(_))
    }

    pub fn is_vector_borrow(self) -> bool {
        matches!(self, Self::VectorRef(_))
    }

    pub fn is_owner(self) -> bool {
        matches!(self, Self::Vector(_))
    }

    pub fn vector_item(self) -> Option<Integer> {
        match self {
            Self::Vector(item) | Self::VectorRef(Borrow { item, .. }) => Some(item),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Record(_) => "struct",
            Self::Array(_) => "array",
            Self::Slice(_) => "slice",
            Self::Vector(_) => "Vec",
            Self::VectorRef(_) => "&Vec",
            Self::Str => "str",
            Self::Unit => "()",
            Self::I8 => "i8",
            Self::U8 => "u8",
            Self::I16 => "i16",
            Self::U16 => "u16",
            Self::I32 => "i32",
            Self::U32 => "u32",
            Self::I64 => "i64",
            Self::U64 => "u64",
            Self::Bool => "bool",
        }
    }
}

impl std::fmt::Display for Ty {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ty::Vector(item) => write!(out, "Vec<{}>", Ty::Int(*item)),
            Ty::VectorRef(b) => {
                let mode = if b.exclusive { "mut " } else { "" };
                write!(out, "&{mode}Vec<{}>", Ty::Int(b.item))
            }
            Ty::Slice(s) => {
                let mode = if s.exclusive { "mut " } else { "" };
                write!(out, "&{mode}[{}]", Ty::Int(s.item).name())
            }
            Ty::Array(a) => write!(out, "[{}; {}]", a.element().name(), a.count),
            ty => out.write_str(ty.name()),
        }
    }
}
