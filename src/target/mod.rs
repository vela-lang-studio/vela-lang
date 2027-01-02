pub(crate) mod linux_x86_64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeTarget {
    Executable,
    ApplicationObject,
    Shared,
    Static,
    Object,
    Freestanding,
}

impl NativeTarget {
    pub(crate) fn has_main(self) -> bool {
        matches!(self, Self::Executable | Self::ApplicationObject)
    }

    pub fn links(self) -> bool {
        matches!(self, Self::Executable | Self::Shared)
    }
}
