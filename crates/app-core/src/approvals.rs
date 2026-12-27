//! What a person answers when something asks for a key it must not see.

/// The answer to one request. A saved key is named here and never held: the
/// driver, which can open it, puts it in as the answer leaves.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub request_id: Vec<u8>,
    /// A key for each secret the request takes; None refuses it.
    pub allowed: Option<Vec<Given>>,
    /// What the person is asked to allow, where this takes opening a vault.
    pub why: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Given {
    /// The secret of the request it is for, by its placeholder.
    pub placeholder: String,
    pub key: GivenKey,
}

#[derive(Clone, PartialEq)]
pub enum GivenKey {
    /// The key of the saved secret with this id.
    Saved(Vec<u8>),
    /// One the person typed, for this answer alone.
    Typed { name: String, key: String },
}

/// Without the key.
impl std::fmt::Debug for GivenKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Saved(_) => "Saved",
            Self::Typed { .. } => "Typed",
        })
    }
}
