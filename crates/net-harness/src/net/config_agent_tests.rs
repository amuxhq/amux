use super::*;

#[test]
fn a_built_in_id_the_config_declares_is_kept_and_the_rest_are_left_out() {
    let (programs, _) = node::agents::programs(&[]);
    let declared = BTreeSet::from(["opencode".to_owned()]);
    let kept: Vec<&str> = programs
        .iter()
        .filter(|program| offered_from_config(program, &declared))
        .map(|program| program.id.as_str())
        .collect();
    assert_eq!(kept, ["opencode"]);
    let added = node::agents::AgentProgram {
        id: "helper".to_owned(),
        name: "Helper".to_owned(),
        command: "/bin/true".to_owned(),
        args: Vec::new(),
        env: BTreeMap::new(),
        built_in: false,
    };
    assert!(offered_from_config(&added, &BTreeSet::new()));
}
