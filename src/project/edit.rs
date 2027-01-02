use std::path::Path;
use toml_edit::{DocumentMut, InlineTable, table, value};

use super::{LockMode, lock::Lock, publish::Change, read_text, resolve, validate_name};

pub enum DependencyEdit<'a> {
    Path {
        dir: &'a Path,
        version: Option<&'a str>,
    },
    Vendor(&'a str),
    Remove,
}

fn requirement(text: &str) -> Result<toml_edit::Value, String> {
    semver::VersionReq::parse(text)
        .map_err(|e| format!("invalid version requirement {text:?}: {e}"))?;
    Ok(text.into())
}

fn comments(text: &str) -> impl Iterator<Item = &str> {
    let source = toml_parser::Source::new(text);
    source
        .lex()
        .filter(|token| token.kind() == toml_parser::lexer::TokenKind::Comment)
        .filter_map(move |token| source.get(token.span()).map(|raw| raw.as_str()))
}

// Removing a TOML key also removes its attached comments. Keep those as notes.
fn render(doc: &DocumentMut, original: &str) -> String {
    let mut text = doc.to_string();
    let mut notes = String::new();
    let mut retained = std::collections::BTreeMap::new();
    for note in comments(&text) {
        *retained.entry(note).or_insert(0) += 1;
    }
    for comment in comments(original) {
        if let Some(n) = retained.get_mut(comment)
            && *n > 0
        {
            *n -= 1;
        } else {
            notes.push_str(comment);
            notes.push('\n');
        }
    }
    if original.starts_with('\u{feff}') && !text.starts_with('\u{feff}') {
        text.insert(0, '\u{feff}');
    }
    if !notes.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&notes);
    if !original.ends_with('\n') && text.ends_with('\n') {
        text.pop();
    }
    if original.contains("\r\n") {
        // Multiline string tokens can retain CRLF even when table separators use LF.
        text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    text
}

pub fn edit_dependency(
    manifest: &Path,
    name: &str,
    edit: DependencyEdit<'_>,
) -> Result<(), String> {
    validate_name(name)?;
    let root = resolve::project_root(manifest)?;
    #[cfg(unix)]
    let _guard = super::lock_directory(&root, LockMode::Default)?;
    let manifest = root.join("Vela.toml");
    let lock_path = root.join("Vela.lock");
    let previous = Lock::read(&lock_path, LockMode::Default)?;
    let original = read_text(&manifest)?;
    resolve::Manifest::parse(&manifest, &original)?;
    let mut doc = original
        .parse::<DocumentMut>()
        .map_err(|e| format!("{}: {e}", manifest.display()))?;
    let dependencies = doc
        .entry("dependencies")
        .or_insert_with(table)
        .as_table_like_mut()
        .ok_or("expected a dependencies table")?;
    match edit {
        DependencyEdit::Remove => {
            dependencies
                .remove(name)
                .ok_or_else(|| format!("no direct dependency named {name}"))?;
        }
        _ if dependencies.contains_key(name) => {
            return Err(format!("direct dependency {name} already exists"));
        }
        DependencyEdit::Path { dir, version } => {
            let dir = resolve::directory(&root.join(dir))?;
            let mut spec = InlineTable::new();
            spec.insert("path", resolve::relative(&root, &dir)?.into());
            if let Some(req) = version {
                spec.insert("version", requirement(req)?);
            }
            dependencies.insert(name, value(spec));
        }
        DependencyEdit::Vendor(req) => {
            dependencies.insert(name, value(requirement(req)?));
        }
    };
    let edited = render(&doc, &original);
    let (_, next) = resolve::plan(
        &root,
        &edited,
        super::Entry::Auto,
        previous.as_ref().map(|old| &old.lock),
        LockMode::Default,
    )?;
    let lock = next.prepare(&lock_path, previous.as_ref(), LockMode::Default)?;
    let replacement = Change::stage(&manifest, Some(&original), &edited)?;
    let Some(lock) = lock else {
        return replacement.publish();
    };
    let backup = Change::stage(&manifest, Some(&edited), &original)?;
    replacement.publish()?;
    if let Err(error) = lock.publish() {
        backup
            .restore()
            .map_err(|e| format!("{error}, cannot restore manifest: {e}"))?;
        return Err(error);
    }
    Ok(())
}
