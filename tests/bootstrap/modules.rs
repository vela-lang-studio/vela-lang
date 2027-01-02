use super::Session;
use std::fmt::Write;
use std::path::Path;
use vela::project::{self, LockMode, Project};

fn bundle(project: &Project) -> String {
    let packages = project.packages();
    let mut input = format!("#!vela-project-v1\n{}\n", packages.len());
    for p in packages {
        write!(
            input,
            "{} {} {}",
            p.name,
            p.source.len(),
            p.dependencies.len()
        )
        .unwrap();
        for dep in &p.dependencies {
            let i = packages.iter().position(|q| &q.name == dep).unwrap();
            write!(input, " {i}").unwrap();
        }
        write!(input, "\n{}\n", p.source).unwrap();
    }
    input
}

pub(super) fn check(session: &Session) {
    let project =
        project::resolve(Path::new("examples/offline/Vela.toml"), LockMode::Locked).unwrap();
    let input = bundle(&project);
    let output = session.run("stage2", input.as_bytes());
    assert!(output.status.success(), "{output:?}");
    session.install(&output.stdout, "program");
    let result = session.compare(&input, &project.compile().unwrap(), b"");
    assert_eq!(result.stdout, b"42\n");
}
