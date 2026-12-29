//! Every call the apps make of a daemon, and which place each belongs to.
//!
//! [`with_calls`] is the one table. The request and answer enums here, the
//! driver's dispatch to the client library and a test's routing to the
//! daemon's own code are all made from it, so a call added to the table is
//! a compile error wherever it is not yet carried.

/// Hands the table of calls to the macro `$then`. Each row is the kind of
/// call, the place it is addressed to, the service and method that answer
/// it, its name here, and its request and answer.
///
/// - `Ask` reads: nothing on the host changes, and nobody minds if it is
///   dropped.
/// - `Change` may change the host, so what became of it must be heard.
/// - `Listen` answers a stream.
/// - `Converse` is a stream each way, opened by its first request.
#[macro_export]
macro_rules! with_calls {
    ($then:path) => {
        $then! {
            Listen Installation InstallationService subscribe_profiles Profiles(wire::SubscribeProfilesRequest) -> wire::SubscribeProfilesResponse;
            Listen Installation InstallationService subscribe_asks PairingAsks(wire::SubscribeAsksRequest) -> wire::SubscribeAsksResponse;
            Listen Installation InstallationService subscribe_onboarding Setup(wire::SubscribeOnboardingRequest) -> wire::SubscribeOnboardingResponse;
            Listen Installation InstallationService sign_in SignIn(wire::SignInRequest) -> wire::SignInResponse;
            Ask Installation InstallationService get_installation GetInstallation(wire::GetInstallationRequest) -> wire::GetInstallationResponse;
            Ask Installation InstallationService get_settings GetSettings(wire::GetSettingsRequest) -> wire::GetSettingsResponse;
            Ask Installation InstallationService web_sign_in_link WebSignInLink(wire::WebSignInLinkRequest) -> wire::WebSignInLinkResponse;
            Change Installation InstallationService shutdown Shutdown(wire::ShutdownRequest) -> wire::ShutdownResponse;
            Change Installation InstallationService answer_ask AnswerAsk(wire::AnswerAskRequest) -> wire::AnswerAskResponse;
            Change Installation InstallationService create_profile CreateProfile(wire::CreateProfileRequest) -> wire::CreateProfileResponse;
            Change Installation InstallationService bind_profile BindProfile(wire::BindProfileRequest) -> wire::BindProfileResponse;
            Change Installation InstallationService rename_profile RenameProfile(wire::RenameProfileRequest) -> wire::RenameProfileResponse;
            Change Installation InstallationService delete_profile DeleteProfile(wire::DeleteProfileRequest) -> wire::DeleteProfileResponse;
            Change Installation InstallationService answer_sign_in AnswerSignIn(wire::AnswerSignInRequest) -> wire::AnswerSignInResponse;
            Change Installation InstallationService update_settings UpdateSettings(wire::UpdateSettingsRequest) -> wire::UpdateSettingsResponse;
            Change Installation InstallationService answer_onboarding AnswerSetup(wire::AnswerOnboardingRequest) -> wire::AnswerOnboardingResponse;

            Listen Profile InventoryService subscribe_inventory Inventory(wire::SubscribeInventoryRequest) -> wire::SubscribeInventoryResponse;
            Listen Profile SessionService subscribe_session Session(wire::SubscribeSessionRequest) -> wire::SubscribeSessionResponse;
            Ask Profile SessionService list_entries ListEntries(wire::ListEntriesRequest) -> wire::ListEntriesResponse;
            Ask Profile SessionService list_items ListItems(wire::ListItemsRequest) -> wire::ListItemsResponse;
            Ask Profile SessionService list_messages ListMessages(wire::ListMessagesRequest) -> wire::ListMessagesResponse;
            Ask Profile SessionService get_item GetItem(wire::GetItemRequest) -> wire::GetItemResponse;
            Ask Profile SessionService get_blob GetBlob(wire::GetBlobRequest) -> wire::GetBlobResponse;
            Ask Profile DraftService get_draft GetDraft(wire::GetDraftRequest) -> wire::GetDraftResponse;
            Ask Profile DraftService list_drafts ListDrafts(wire::ListDraftsRequest) -> wire::ListDraftsResponse;
            Change Profile DraftService update_draft UpdateDraft(wire::UpdateDraftRequest) -> wire::UpdateDraftResponse;

            Listen Profile ProfileAdminService ask_to_pair AskToPair(wire::AskToPairRequest) -> wire::AskToPairResponse;
            Listen Profile ProfileAdminService invite Invite(wire::InviteRequest) -> wire::InviteResponse;
            Listen Profile ProfileAdminService subscribe_sign_in_offers SignInOffers(wire::SubscribeSignInOffersRequest) -> wire::SubscribeSignInOffersResponse;
            Converse Profile ProfileAdminService add_over_ssh AddOverSsh(wire::AddOverSshRequest) -> wire::AddOverSshResponse;
            Ask Profile ProfileAdminService get_device_identity GetDeviceIdentity(wire::GetDeviceIdentityRequest) -> wire::GetDeviceIdentityResponse;
            Ask Profile ProfileAdminService list_ssh_machines ListSshMachines(wire::ListSshMachinesRequest) -> wire::ListSshMachinesResponse;
            Ask Profile ProfileAdminService list_peers ListPeers(wire::ListPeersRequest) -> wire::ListPeersResponse;
            Change Profile ProfileAdminService dump Dump(wire::DumpRequest) -> wire::DumpResponse;
            Change Profile ProfileAdminService submit_report SubmitReport(wire::SubmitReportRequest) -> wire::SubmitReportResponse;
            Change Profile ProfileAdminService report_crash ReportCrash(wire::ReportCrashRequest) -> wire::ReportCrashResponse;
            Change Profile ProfileAdminService send_crash SendCrash(wire::SendCrashRequest) -> wire::SendCrashResponse;
            Change Profile ProfileAdminService sign_out SignOut(wire::SignOutRequest) -> wire::SignOutResponse;
            Change Profile ProfileAdminService redeem_sign_in RedeemSignIn(wire::RedeemSignInRequest) -> wire::RedeemSignInResponse;
            Change Profile ProfileAdminService unpair Unpair(wire::UnpairRequest) -> wire::UnpairResponse;
            Change Profile ProfileAdminService set_device_yours SetDeviceYours(wire::SetDeviceYoursRequest) -> wire::SetDeviceYoursResponse;
            Change Profile ProfileAdminService set_ignored SetIgnored(wire::SetIgnoredRequest) -> wire::SetIgnoredResponse;
            Change Profile ProfileAdminService devices_seen DevicesSeen(wire::DevicesSeenRequest) -> wire::DevicesSeenResponse;
            Change Profile ProfileAdminService offer_sign_in OfferSignIn(wire::OfferSignInRequest) -> wire::OfferSignInResponse;
            Change Profile ProfileAdminService answer_sign_in_offer AnswerSignInOffer(wire::AnswerSignInOfferRequest) -> wire::AnswerSignInOfferResponse;

            Listen Profile SandboxService subscribe_sandboxes Sandboxes(wire::SubscribeSandboxesRequest) -> wire::SubscribeSandboxesResponse;
            Converse Profile SandboxService connect_sandbox_provider ConnectSandboxProvider(wire::ConnectSandboxProviderRequest) -> wire::ConnectSandboxProviderResponse;
            Listen Profile SandboxService want_awake WantAwake(wire::WantAwakeRequest) -> wire::WantAwakeResponse;
            Ask Profile SandboxService find_files FindFiles(wire::FindFilesRequest) -> wire::FindFilesResponse;
            Ask Profile SandboxService list_git_hub_repositories ListGitHubRepositories(wire::ListGitHubRepositoriesRequest) -> wire::ListGitHubRepositoriesResponse;
            Ask Profile SandboxService find_file FindFile(wire::FindFileRequest) -> wire::FindFileResponse;
            Ask Profile SandboxService find_personal FindPersonal(wire::FindPersonalRequest) -> wire::FindPersonalResponse;
            Ask Profile SandboxService read_shared_file ReadSharedFile(wire::ReadSharedFileRequest) -> wire::ReadSharedFileResponse;
            Ask Profile SandboxService preview_delete_sandbox PreviewDeleteSandbox(wire::PreviewDeleteSandboxRequest) -> wire::PreviewDeleteSandboxResponse;
            Change Profile SandboxService disconnect_sandbox_provider DisconnectSandboxProvider(wire::DisconnectSandboxProviderRequest) -> wire::DisconnectSandboxProviderResponse;
            Change Profile SandboxService read_provider_usage ReadProviderUsage(wire::ReadProviderUsageRequest) -> wire::ReadProviderUsageResponse;
            Change Profile SandboxService start_task StartTask(wire::StartTaskRequest) -> wire::StartTaskResponse;
            Change Profile SandboxService answer_set_up AnswerSetUp(wire::AnswerSetUpRequest) -> wire::AnswerSetUpResponse;
            Change Profile SandboxService build_clean_copy BuildCleanCopy(wire::BuildCleanCopyRequest) -> wire::BuildCleanCopyResponse;
            Change Profile SandboxService forget_set_up ForgetSetUp(wire::ForgetSetUpRequest) -> wire::ForgetSetUpResponse;
            Change Profile SandboxService set_repository_size SetRepositorySize(wire::SetRepositorySizeRequest) -> wire::SetRepositorySizeResponse;
            Change Profile SandboxService run_elsewhere RunElsewhere(wire::RunElsewhereRequest) -> wire::RunElsewhereResponse;
            Change Profile SandboxService use_bigger_machine UseBiggerMachine(wire::UseBiggerMachineRequest) -> wire::UseBiggerMachineResponse;
            Change Profile SandboxService sleep_now SleepNow(wire::SleepNowRequest) -> wire::SleepNowResponse;
            Change Profile SandboxService delete_sandbox DeleteSandbox(wire::DeleteSandboxRequest) -> wire::DeleteSandboxResponse;
            Change Profile SandboxService share_files ShareFiles(wire::ShareFilesRequest) -> wire::ShareFilesResponse;
            Change Profile SandboxService save_shared_file SaveSharedFile(wire::SaveSharedFileRequest) -> wire::SaveSharedFileResponse;
            Change Profile SandboxService import_personal ImportPersonal(wire::ImportPersonalRequest) -> wire::ImportPersonalResponse;
            Change Profile SandboxService forget_shared_file ForgetSharedFile(wire::ForgetSharedFileRequest) -> wire::ForgetSharedFileResponse;
            Change Profile SandboxService recover_unknown_machine RecoverUnknownMachine(wire::RecoverUnknownMachineRequest) -> wire::RecoverUnknownMachineResponse;
            Change Profile SandboxService delete_unknown_machine DeleteUnknownMachine(wire::DeleteUnknownMachineRequest) -> wire::DeleteUnknownMachineResponse;

            Listen Profile SecretService subscribe_secrets Secrets(wire::SubscribeSecretsRequest) -> wire::SubscribeSecretsResponse;
            Change Profile SecretService save_secret SaveSecret($crate::secrets::Typed) -> wire::SaveSecretResponse;
            Change Profile SecretService save_secret DescribeSecret(wire::SaveSecretRequest) -> wire::SaveSecretResponse;
            Change Profile SecretService delete_secret DeleteSecret(wire::DeleteSecretRequest) -> wire::DeleteSecretResponse;

            Converse Host HostService sign_in_program SignInProgram(wire::SignInProgramRequest) -> wire::SignInProgramResponse;
            Ask Host HostService check_programs CheckPrograms(wire::CheckProgramsRequest) -> wire::CheckProgramsResponse;
            Listen Host HostService update_program UpdateProgram(wire::UpdateProgramRequest) -> wire::UpdateProgramResponse;
            Listen Host HostService list_start_points ListStartPoints(wire::ListStartPointsRequest) -> wire::ListStartPointsResponse;
            Ask Host HostService get_catalogue GetCatalogue(wire::GetCatalogueRequest) -> wire::GetCatalogueResponse;
            Ask Host HostService get_activity GetActivity(wire::GetActivityRequest) -> wire::GetActivityResponse;
            Change Host HostService pin_folder PinFolder(wire::PinFolderRequest) -> wire::PinFolderResponse;
            Change Host HostService remove_folder RemoveFolder(wire::RemoveFolderRequest) -> wire::RemoveFolderResponse;
            Change Host HostService refresh_limits RefreshLimits(wire::RefreshLimitsRequest) -> wire::RefreshLimitsResponse;
            Change Host HostService redeem_reset RedeemReset(wire::RedeemResetRequest) -> wire::RedeemResetResponse;
            Change Host HostService set_up_sandboxes SetUpSandboxes(wire::SetUpSandboxesRequest) -> wire::SetUpSandboxesResponse;
            Change Host HostService change_sandboxes ChangeSandboxes(wire::ChangeSandboxesRequest) -> wire::ChangeSandboxesResponse;
            Change Host HostService turn_off_sandboxes TurnOffSandboxes(wire::TurnOffSandboxesRequest) -> wire::TurnOffSandboxesResponse;

            Change Host AgentService create_agent CreateAgent(wire::CreateAgentRequest) -> wire::CreateAgentResponse;
            Change Host AgentService send_input SendInput(wire::SendInputRequest) -> wire::SendInputResponse;
            Change Host AgentService rename_agent RenameAgent(wire::RenameAgentRequest) -> wire::RenameAgentResponse;
            Change Host AgentService set_filing SetFiling(wire::SetFilingRequest) -> wire::SetFilingResponse;
            Change Host AgentService mark_seen MarkSeen(wire::MarkSeenRequest) -> wire::MarkSeenResponse;
            Change Host AgentService resume_agent ResumeAgent(wire::ResumeAgentRequest) -> wire::ResumeAgentResponse;
            Change Host AgentService delete_agent DeleteAgent(wire::DeleteAgentRequest) -> wire::DeleteAgentResponse;
            Change Host AgentService put_blob PutBlob(wire::PutBlobRequest) -> wire::PutBlobResponse;

            Change Host ApprovalService answer_approval AnswerApproval($crate::approvals::Answer) -> wire::AnswerApprovalResponse;
            Change Host ApprovalService stop_approvals StopApprovals(wire::StopApprovalsRequest) -> wire::StopApprovalsResponse;

            Ask Host FileService list_folder ListFolder(wire::ListFolderRequest) -> wire::ListFolderResponse;
            Ask Host FileService list_repository_files ListRepositoryFiles(wire::ListRepositoryFilesRequest) -> wire::ListRepositoryFilesResponse;
            Listen Host FileService search_text SearchText(wire::SearchTextRequest) -> wire::SearchTextResponse;
            Listen Host FileService read_file ReadFile(wire::ReadFileRequest) -> wire::ReadFileResponse;

            Change Host ReviewService open_review OpenReview(wire::OpenReviewRequest) -> wire::OpenReviewResponse;
            Change Host ReviewService edit_review EditReview(wire::EditReviewRequest) -> wire::EditReviewResponse;
            Listen Host ReviewService get_review_files GetReviewFiles(wire::GetReviewFilesRequest) -> wire::GetReviewFilesResponse;
            Ask Host ReviewService get_changes GetChanges(wire::GetChangesRequest) -> wire::GetChangesResponse;

            Ask Host AgentService preview_delete PreviewDelete(wire::PreviewDeleteRequest) -> wire::PreviewDeleteResponse;

            Listen Host TerminalService follow_terminals Terminals(wire::FollowTerminalsRequest) -> wire::FollowTerminalsResponse;
            Change Host TerminalService create_terminal CreateTerminal(wire::CreateTerminalRequest) -> wire::CreateTerminalResponse;
            Change Host TerminalService end_terminal EndTerminal(wire::EndTerminalRequest) -> wire::EndTerminalResponse;
            Change Host TerminalService close_terminal CloseTerminal(wire::CloseTerminalRequest) -> wire::CloseTerminalResponse;
            Change Host TerminalService rename_terminal RenameTerminal(wire::RenameTerminalRequest) -> wire::RenameTerminalResponse;
            Change Host TerminalService capture_terminal CaptureTerminal(wire::CaptureTerminalRequest) -> wire::CaptureTerminalResponse;
            Converse Host TerminalService attach_terminal AttachTerminal(wire::AttachTerminalRequest) -> wire::AttachTerminalResponse;
        }
    };
}

/// The daemon's front door, above any profile.
#[derive(Clone, Copy, Debug)]
pub enum Installation {}
/// One profile's own daemon, on this device.
#[derive(Clone, Copy, Debug)]
pub enum Profile {}
/// The host a profile's agents live on, this device or a paired one.
#[derive(Clone, Copy, Debug)]
pub enum Host {}

/// A request some service answers, and how it travels.
pub trait Carried: Sized {
    type Answer: Sized;
    const KIND: Kind;
    fn request(self) -> Request;
    /// The answer, when `response` is this request's.
    fn answer(response: Response) -> Option<Self::Answer>;
}

/// A read at a `Place`.
pub trait Ask<Place>: Carried {}
/// A call at a `Place` that may change the host.
pub trait Change<Place>: Carried {}
/// A stream a `Place` sends.
pub trait Listen<Place>: Carried {}
/// A stream each way with a `Place`.
pub trait Converse<Place>: Carried {}

macro_rules! define {
    ($($how:ident $place:ident $service:ident $method:ident $name:ident($request:ty) -> $answer:ty;)*) => {
        /// Which call, without what it says.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Kind { $($name),* }

        /// A call as the driver carries it.
        #[derive(Clone, Debug, PartialEq)]
        pub enum Request { $($name(Box<$request>)),* }

        /// What came back: a call's answer, or one message of a stream.
        #[derive(Clone, Debug, PartialEq)]
        pub enum Response { $($name(Box<$answer>)),* }

        impl Request {
            pub fn kind(&self) -> Kind {
                match self { $(Request::$name(_) => Kind::$name),* }
            }
        }

        impl Response {
            pub fn kind(&self) -> Kind {
                match self { $(Response::$name(_) => Kind::$name),* }
            }
        }

        $(
            impl Carried for $request {
                type Answer = $answer;
                const KIND: Kind = Kind::$name;
                fn request(self) -> Request { Request::$name(Box::new(self)) }
                fn answer(response: Response) -> Option<$answer> {
                    match response {
                        Response::$name(answer) => Some(*answer),
                        _ => None,
                    }
                }
            }
            impl $how<$place> for $request {}
        )*
    };
}
with_calls!(define);

/// A request that names one agent. Its id is filled in from the address the
/// call is made through, so a call cannot name one agent and go to the host
/// of another.
pub trait OfAgent {
    fn of_agent(&mut self, agent_id: Vec<u8>);
}

macro_rules! of_agent {
    ($($request:ty),* $(,)?) => {
        $(impl OfAgent for $request {
            fn of_agent(&mut self, agent_id: Vec<u8>) { self.agent_id = agent_id; }
        })*
    };
}
of_agent!(
    wire::SubscribeSessionRequest,
    wire::ListEntriesRequest,
    wire::ListItemsRequest,
    wire::ListMessagesRequest,
    wire::GetItemRequest,
    wire::GetBlobRequest,
    wire::GetDraftRequest,
    wire::UpdateDraftRequest,
    wire::SendInputRequest,
    wire::RenameAgentRequest,
    wire::SetFilingRequest,
    wire::MarkSeenRequest,
    wire::ResumeAgentRequest,
    wire::DeleteAgentRequest,
    wire::PutBlobRequest,
    wire::StopApprovalsRequest,
    wire::OpenReviewRequest,
    wire::EditReviewRequest,
    wire::GetReviewFilesRequest,
    wire::GetChangesRequest,
    wire::PreviewDeleteRequest,
    wire::CaptureTerminalRequest,
);
