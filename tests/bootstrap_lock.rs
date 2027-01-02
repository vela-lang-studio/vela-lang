use std::fs;

#[path = "bootstrap_project/fixture.rs"]
mod fixture;

fn resolver(entry: &str) -> String {
    let project = fs::read_to_string("bootstrap/project.xeno").unwrap();
    let lock = fs::read_to_string("bootstrap/lock.xeno").unwrap();
    let files = include_str!("bootstrap_project/files.xeno");
    let main = include_str!("bootstrap_project/bundle.xeno").replace("project_bundle", entry);
    format!("{project}\n{lock}\n{files}\n{main}")
}

#[test]
fn tree_lists_only_direct_dependencies_in_the_seed_order() {
    let (input, _) = fixture::offline();
    let graph = fixture::run(&resolver("project_tree"), &input).unwrap();
    assert_eq!(
        graph,
        b"units 1.2.0\nscale 1.0.0 -> units\nanswer 0.1.0 -> scale, units\n"
    );
}
