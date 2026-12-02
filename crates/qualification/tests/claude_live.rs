//! Claude under the real provider: `just live -- claude all`.
//! See live/mod.rs for what a run judges and reports.

mod live;

fn main() -> std::process::ExitCode {
    use live::Scenario;
    live::main(live::Driver {
        kind: wire::Kind::Claude,
        command: "claude",
        recording: |scenario| match scenario {
            Scenario::Initialize | Scenario::Respond | Scenario::Resume => {
                Some("recorded_text_turn")
            }
            Scenario::Decide => Some("recorded_permission_callback"),
            Scenario::Interrupt => Some("recorded_interrupted"),
            _ => None,
        },
        replay: interpret::replay::<interpret::claude::Claude>,
    })
}
