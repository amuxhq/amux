//! Stateless FFI bridge micro-benchmarks: measures the exact UniFFI binary
//! FFI round-trip cost (`Lower` -> `RustBuffer` -> `Lift` -> `app_bridge::*`
//! -> `Lower` -> `RustBuffer` -> `Lift`) against direct Rust calls for the
//! per-keystroke and UI-update operations clients invoke (`AskReduce`,
//! `CommandMatches`, `FormProblems`, `HighlightBlock`).

use std::hint::black_box;
use std::time::Instant;

use anyhow::Result;
use app_core::{
    AskEvent, AskSpec, AskSpecBody, ChoiceOutcome, ChoiceSpec, CommandView, FormField,
    FormFieldKind, FormValue, QuestionOptionSpec, QuestionSpec, StepAdvance, ask_draft_init,
    ask_reduce, command_matches, form_problems,
};
use test_chats::bench::Recorder;
use uniffi::{Lift, Lower, RustBuffer};

type Tag = app_bridge::UniFfiTag;

#[inline]
fn lower_buf<T: Lower<Tag, FfiType = RustBuffer>>(value: T) -> (RustBuffer, usize) {
    let buf = <T as Lower<Tag>>::lower(value);
    let len = buf.len();
    (buf, len)
}

#[inline]
fn lift_buf<T: Lift<Tag, FfiType = RustBuffer>>(buf: RustBuffer) -> T {
    <T as Lift<Tag>>::try_lift(buf).expect("uniffi lift")
}

const ITERS: usize = 2_000;
const HIGHLIGHT_COLD_ITERS: usize = 50;

pub async fn run(recorder: &mut Recorder) -> Result<()> {
    bench_ask_reduce(recorder)?;
    bench_command_matches(recorder)?;
    bench_form_problems(recorder)?;
    bench_highlight_block(recorder)?;
    Ok(())
}

fn bench_ask_reduce(recorder: &mut Recorder) -> Result<()> {
    let spec = AskSpec {
        key: "ask-bench".into(),
        body: AskSpecBody::Question(vec![
            QuestionSpec {
                multi_select: false,
                allow_other: true,
                secret: false,
                options: (0..4)
                    .map(|i| QuestionOptionSpec {
                        label: format!("Option {i} with a realistic description"),
                        has_preview: i == 0,
                        recommended: i == 1,
                    })
                    .collect(),
            },
            QuestionSpec {
                multi_select: true,
                allow_other: true,
                secret: false,
                options: (0..5)
                    .map(|i| QuestionOptionSpec {
                        label: format!("Choice {i}"),
                        has_preview: false,
                        recommended: false,
                    })
                    .collect(),
            },
            QuestionSpec {
                multi_select: false,
                allow_other: false,
                secret: true,
                options: vec![
                    QuestionOptionSpec {
                        label: "Production".into(),
                        has_preview: false,
                        recommended: true,
                    },
                    QuestionOptionSpec {
                        label: "Staging".into(),
                        has_preview: false,
                        recommended: false,
                    },
                ],
            },
        ]),
        choices: vec![
            ChoiceSpec {
                outcome: ChoiceOutcome::Submit,
                primary: true,
                takes_note: false,
                refuses: false,
            },
            ChoiceSpec {
                outcome: ChoiceOutcome::Decline,
                primary: false,
                takes_note: true,
                refuses: true,
            },
        ],
        reply_instead: true,
        default_to_no: false,
    };
    let init = ask_draft_init(&spec, None, true);
    let event = AskEvent::ToggleOption {
        question: 1,
        option: 2,
        auto_advance: false,
        advance: StepAdvance::Sequential,
    };

    // Direct Rust call
    let direct_start = Instant::now();
    for _ in 0..ITERS {
        black_box(ask_reduce(
            black_box(&spec),
            black_box(&init.draft),
            event.clone(),
        ));
    }
    let direct_us = direct_start.elapsed().as_secs_f64() * 1e6 / ITERS as f64;

    // Full UniFFI binary FFI round-trip
    let mut payload_bytes = 0usize;
    let bridge_start = Instant::now();
    for _ in 0..ITERS {
        let (b1, n1) = lower_buf(black_box(spec.clone()));
        let (b2, n2) = lower_buf(black_box(init.draft.clone()));
        let (b3, n3) = lower_buf(black_box(event.clone()));
        let out = ask_reduce(&lift_buf(b1), &lift_buf(b2), lift_buf(b3));
        let (bout, nout) = lower_buf(out);
        let lifted: app_core::AskTransition = lift_buf(bout);
        payload_bytes = n1 + n2 + n3 + nout;
        black_box(lifted);
    }
    let bridge_us = bridge_start.elapsed().as_secs_f64() * 1e6 / ITERS as f64;

    let case = "bridge ask reduce";
    recorder.add(case, "direct rust", direct_us, "µs");
    recorder.add(case, "json round-trip", bridge_us, "µs");
    recorder.add(case, "payload size", payload_bytes as f64, "bytes");
    Ok(())
}

fn bench_command_matches(recorder: &mut Recorder) -> Result<()> {
    let commands: Vec<CommandView> = (0..30)
        .map(|i| CommandView {
            name: format!("command-{i:02}"),
            description: format!("Runs benchmark action number {i} on the active workspace"),
            argument_hint: "<path> [--force]".into(),
            source: if i % 3 == 0 {
                "plugin".into()
            } else {
                String::new()
            },
            sigil: if i % 5 == 0 { "$".into() } else { "/".into() },
            anywhere: i % 5 == 0,
        })
        .collect();
    let draft = "/com".to_owned();

    let direct_start = Instant::now();
    for _ in 0..ITERS {
        black_box(command_matches(black_box(&commands), black_box(&draft)));
    }
    let direct_us = direct_start.elapsed().as_secs_f64() * 1e6 / ITERS as f64;

    let mut payload_bytes = 0usize;
    let bridge_start = Instant::now();
    for _ in 0..ITERS {
        let (b1, n1) = lower_buf(black_box(commands.clone()));
        let (b2, n2) = lower_buf(black_box(draft.clone()));
        let cmds: Vec<CommandView> = lift_buf(b1);
        let d: String = lift_buf(b2);
        let out = command_matches(&cmds, &d);
        let (bout, nout) = lower_buf(out);
        let lifted: Vec<app_core::CommandMatch> = lift_buf(bout);
        payload_bytes = n1 + n2 + nout;
        black_box(lifted);
    }
    let bridge_us = bridge_start.elapsed().as_secs_f64() * 1e6 / ITERS as f64;

    let case = "bridge command matches";
    recorder.add(case, "direct rust", direct_us, "µs");
    recorder.add(case, "json round-trip", bridge_us, "µs");
    recorder.add(case, "payload size", payload_bytes as f64, "bytes");
    Ok(())
}

fn bench_form_problems(recorder: &mut Recorder) -> Result<()> {
    let fields = vec![
        FormField {
            name: "service".into(),
            title: "Service".into(),
            description: "Target service name".into(),
            required: true,
            kind: FormFieldKind::Text {
                min_length: Some(3),
                max_length: Some(64),
            },
            initial: FormValue::Text(String::new()),
        },
        FormField {
            name: "retries".into(),
            title: "Retries".into(),
            description: "Maximum attempts".into(),
            required: true,
            kind: FormFieldKind::Number {
                integer: true,
                minimum: Some(1.0),
                maximum: Some(10.0),
            },
            initial: FormValue::Text("3".into()),
        },
        FormField {
            name: "dry_run".into(),
            title: "Dry run".into(),
            description: "Preview only".into(),
            required: false,
            kind: FormFieldKind::Toggle,
            initial: FormValue::Toggle(false),
        },
        FormField {
            name: "region".into(),
            title: "Region".into(),
            description: "Deployment region".into(),
            required: true,
            kind: FormFieldKind::Choice {
                options: vec!["us-east".into(), "eu-west".into(), "ap-south".into()],
            },
            initial: FormValue::Choice(Some(0)),
        },
        FormField {
            name: "tags".into(),
            title: "Tags".into(),
            description: "Labels to apply".into(),
            required: false,
            kind: FormFieldKind::Many {
                options: vec!["canary".into(), "strict".into(), "notify".into()],
                min_items: None,
                max_items: Some(2),
            },
            initial: FormValue::Many(vec![0]),
        },
    ];
    let values = vec![
        FormValue::Text("amux-api".into()),
        FormValue::Text("4".into()),
        FormValue::Toggle(true),
        FormValue::Choice(Some(1)),
        FormValue::Many(vec![0, 2]),
    ];

    let direct_start = Instant::now();
    for _ in 0..ITERS {
        black_box(form_problems(black_box(&fields), black_box(&values)));
    }
    let direct_us = direct_start.elapsed().as_secs_f64() * 1e6 / ITERS as f64;

    let mut payload_bytes = 0usize;
    let bridge_start = Instant::now();
    for _ in 0..ITERS {
        let (b1, n1) = lower_buf(black_box(fields.clone()));
        let (b2, n2) = lower_buf(black_box(values.clone()));
        let f: Vec<FormField> = lift_buf(b1);
        let v: Vec<FormValue> = lift_buf(b2);
        let out = form_problems(&f, &v);
        let (bout, nout) = lower_buf(out);
        let lifted: Vec<app_core::FormProblem> = lift_buf(bout);
        payload_bytes = n1 + n2 + nout;
        black_box(lifted);
    }
    let bridge_us = bridge_start.elapsed().as_secs_f64() * 1e6 / ITERS as f64;

    let case = "bridge form problems";
    recorder.add(case, "direct rust", direct_us, "µs");
    recorder.add(case, "json round-trip", bridge_us, "µs");
    recorder.add(case, "payload size", payload_bytes as f64, "bytes");
    Ok(())
}

fn bench_highlight_block(recorder: &mut Recorder) -> Result<()> {
    let base_code: String = (0..50)
        .map(|i| {
            format!(
                "pub fn compute_step_{i}(input: &str, count: usize) -> Result<String, &'static str> {{\n    if count == 0 {{ return Err(\"empty\"); }}\n    Ok(format!(\"{{input}}:{{count}}\"))\n}}\n"
            )
        })
        .collect();

    // Cold highlight (unique code each iteration so cache misses)
    let cold_start = Instant::now();
    let mut cold_bytes = 0usize;
    for i in 0..HIGHLIGHT_COLD_ITERS {
        let code = format!("// iter {i}\n{base_code}");
        let (b1, n1) = lower_buf(code);
        let (b2, n2) = lower_buf("rust".to_owned());
        let out = app_values::highlight_block(lift_buf(b1), lift_buf(b2));
        let (bout, nout) = lower_buf(out);
        let lifted: ui_format::HighlightedCode = lift_buf(bout);
        cold_bytes = n1 + n2 + nout;
        black_box(lifted);
    }
    let cold_us = cold_start.elapsed().as_secs_f64() * 1e6 / HIGHLIGHT_COLD_ITERS as f64;

    // Repeated highlight
    let _ = app_values::highlight_block(base_code.clone(), "rust".into());
    let warm_start = Instant::now();
    for _ in 0..ITERS {
        let (b1, _) = lower_buf(black_box(base_code.clone()));
        let (b2, _) = lower_buf(black_box("rust".to_owned()));
        let out = app_values::highlight_block(lift_buf(b1), lift_buf(b2));
        let (bout, _) = lower_buf(out);
        let lifted: ui_format::HighlightedCode = lift_buf(bout);
        black_box(lifted);
    }
    let warm_us = warm_start.elapsed().as_secs_f64() * 1e6 / ITERS as f64;

    recorder.add(
        "bridge highlight block",
        "cold json round-trip",
        cold_us,
        "µs",
    );
    recorder.add(
        "bridge highlight block",
        "cached json round-trip",
        warm_us,
        "µs",
    );
    recorder.add(
        "bridge highlight block",
        "payload size",
        cold_bytes as f64,
        "bytes",
    );
    Ok(())
}
