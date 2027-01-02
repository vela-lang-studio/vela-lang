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

/// The file a compiler produces, independent of the tool used to produce it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtifactFormat {
    Native(NativeTarget),
    Wasm,
    C,
    Header { library: bool },
}

impl ArtifactFormat {
    pub fn file_name(self, stem: &std::ffi::OsStr) -> std::ffi::OsString {
        let (prefix, suffix) = match self {
            Self::Native(kind) => linux_x86_64::file_parts(kind),
            Self::Wasm => ("", ".wasm"),
            Self::C => ("", ".c"),
            // A library named stdint must not shadow a C header.
            Self::Header { library: true } => ("", ".xeno.h"),
            Self::Header { library: false } => ("", ".h"),
        };
        let mut file = std::ffi::OsString::from(prefix);
        file.push(stem);
        file.push(suffix);
        file
    }

    pub(crate) fn cached(name: &str) -> Option<(Self, &'static [u8])> {
        match name {
            "native" => Some((
                Self::Native(NativeTarget::Executable),
                linux_x86_64::CACHE_ID,
            )),
            "object" => Some((Self::Native(NativeTarget::Object), linux_x86_64::CACHE_ID)),
            "wasm" => Some((Self::Wasm, b"wasm-gc")),
            _ => None,
        }
    }
}
