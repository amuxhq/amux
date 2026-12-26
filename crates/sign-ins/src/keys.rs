//! The API keys an agent is started with. A key works anywhere it is copied
//! to, unlike most sign-ins an agent makes for itself.

use std::collections::BTreeMap;

/// The variables each built-in ACP agent reads a key from.
const KNOWN: [(&str, &[&str]); 3] = [
    ("antigravity", &["GEMINI_API_KEY", "GOOGLE_API_KEY"]),
    (
        "opencode",
        &[
            "ANTHROPIC_API_KEY",
            "OPENAI_API_KEY",
            "GEMINI_API_KEY",
            "OPENROUTER_API_KEY",
            "OPENCODE_API_KEY",
        ],
    ),
    ("grok", &["XAI_API_KEY"]),
];

/// The keys the ACP agent `agent` has: those it is known to read, wherever
/// `all` its environment got them, and those a person named in its `own`
/// settings.
pub fn of_agent(
    agent: &str,
    own: &BTreeMap<String, String>,
    all: impl Fn(&str) -> Option<String>,
) -> BTreeMap<String, String> {
    let known = KNOWN.iter().find(|(id, _)| *id == agent);
    let known = known.map_or(&[][..], |(_, names)| names);
    let mut keys: BTreeMap<_, _> = known
        .iter()
        .filter_map(|name| Some(((*name).to_owned(), all(name)?)))
        .collect();
    keys.extend(
        own.iter()
            .filter(|(name, _)| ["_KEY", "_TOKEN"].iter().any(|end| name.ends_with(end)))
            .map(|(name, value)| (name.clone(), value.clone())),
    );
    keys.retain(|_, value| !value.is_empty());
    keys
}

/// Several keys as the one secret the shared list keeps for an agent.
pub fn write(keys: &BTreeMap<String, String>) -> String {
    serde_json::to_string(keys).expect("strings are JSON")
}

pub fn read(secret: &str) -> BTreeMap<String, String> {
    serde_json::from_str(secret).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_gives_its_own_keys_and_no_other_agents() {
        let none = BTreeMap::new();
        let own = BTreeMap::from([
            ("HOUSE_API_KEY".to_owned(), "h".to_owned()),
            ("HOUSE_URL".to_owned(), "https://house".to_owned()),
        ]);
        let all = |name: &str| matches!(name, "XAI_API_KEY" | "OPENAI_API_KEY").then(|| "k".into());
        let names = |agent, own| of_agent(agent, own, all).into_keys().collect::<Vec<_>>();
        assert_eq!(names("grok", &none), ["XAI_API_KEY"]);
        assert_eq!(names("house", &own), ["HOUSE_API_KEY"]);
        let keys = of_agent("house", &own, all);
        assert_eq!(read(&write(&keys)), keys);
    }
}
