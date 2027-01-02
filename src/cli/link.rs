use std::io::Write;
use std::path::PathBuf;
use xeno::NativeTarget;

pub fn run(args: &[String]) -> Result<(), String> {
    let (mut target, mut output) = (None, None);
    let mut inputs = Vec::new();
    let mut flags = args.iter().map(String::as_str);
    while let Some(flag) = flags.next() {
        match flag {
            "--emit" if target.is_none() => {
                target = Some(match super::value(flag, &mut flags)? {
                    "shared" => NativeTarget::Shared,
                    "static" => NativeTarget::Static,
                    "exe" => NativeTarget::Executable,
                    other => return Err(format!("unknown link target '{other}'")),
                });
            }
            "-o" if output.is_none() => {
                output = Some(PathBuf::from(super::value(flag, &mut flags)?))
            }
            "--" => {
                inputs.extend(flags.map(PathBuf::from));
                break;
            }
            input if !input.starts_with('-') => inputs.push(PathBuf::from(input)),
            _ => return Err(format!("unexpected link option '{flag}'")),
        }
    }
    let target = target.ok_or("link requires --emit exe, --emit shared or --emit static")?;
    let output = output.ok_or("link requires -o FILE")?;
    super::output::artifact(&output)?;
    target.link(&inputs, &output).map_err(|e| e.message)?;
    let action = if target == NativeTarget::Static {
        "archived"
    } else {
        "linked"
    };
    let _ = writeln!(std::io::stderr().lock(), "{action} {}", output.display());
    Ok(())
}
