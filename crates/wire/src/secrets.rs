//! How the messages that carry secrets print: without them, so one that
//! reaches a log line or a panic says nothing it should not.

impl std::fmt::Debug for crate::SharedValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedValue")
            .field("name", &self.name)
            .field("stamp", &self.stamp)
            .field("bytes", &self.value.as_ref().map(Vec::len))
            .finish()
    }
}

/// Which kind it is, and nothing of it.
impl std::fmt::Debug for crate::shared_sign_in::SignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Token(_) => "Token",
            Self::ApiKey(_) => "ApiKey",
            Self::Pass(_) => "Pass",
            Self::Variables(_) => "Variables",
        })
    }
}

/// Messages whose secret is most of what they say print as their names.
macro_rules! named_only {
    ($($message:ident),* $(,)?) => {$(
        impl std::fmt::Debug for crate::$message {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($message)).finish_non_exhaustive()
            }
        }
    )*};
}

named_only!(
    SharedSignIn,
    SharedSandboxProvider,
    SharedFile,
    AddedToFile,
    SharedSecret,
    SealedVault,
    CloudToken,
    GivenSecret,
    ConnectSandboxProviderRequest,
    ReadSharedFileResponse,
    FoundText,
    SaveSharedFileRequest,
    SetUpSandboxServerRequest,
    SignInProgramRequest,
);
