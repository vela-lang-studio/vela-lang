use crate::stdlib;

#[derive(Debug)]
pub struct Diagnostic {
    pub offset: Option<usize>,
    pub message: String,
}

impl Diagnostic {
    pub fn render(&self, file: &str, source: &str) -> String {
        match self.offset {
            Some(at) => self.render_at(file, source, at),
            None => format!("error: {}", self.message),
        }
    }

    pub(crate) fn render_at(&self, file: &str, source: &str, offset: usize) -> String {
        let (file, source, offset) = if offset > source.len()
            && let Some((base, lib)) = stdlib::sources(source.len() + 1)
                .find(|(base, lib)| (*base..=*base + lib.text.len()).contains(&offset))
        {
            (lib.path, lib.text, offset - base)
        } else {
            (file, source, offset)
        };
        let at = source.floor_char_boundary(offset.min(source.len()));
        let prefix = &source[..at];
        let number = prefix.bytes().filter(|&c| c == b'\n').count() + 1;
        let start = prefix.rfind('\n').map_or(0, |i| i + 1);
        let line = source[start..].lines().next().unwrap_or("");
        let indent: String = source[start..at]
            .chars()
            .map(|c| if c == '\t' { c } else { ' ' })
            .collect();
        let column = indent.len() + 1;
        format!(
            "{file}:{number}:{column}: error: {}\n{line}\n{indent}^",
            self.message
        )
    }

    pub(crate) fn tool(message: impl Into<String>) -> Self {
        Self {
            offset: None,
            message: message.into(),
        }
    }

    pub(crate) fn new(offset: usize, message: impl Into<String>) -> Self {
        Self {
            offset: Some(offset),
            message: message.into(),
        }
    }
}
