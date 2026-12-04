import AmuxValues

extension AskCard {
    /// Extracts the lean `AskSpec` passed to Rust's shared ask reducer
    /// (`StatelessRequest.askInit` / `.askReduce`), omitting diffs, markdown,
    /// and wire answers.
    public var spec: AskSpec {
        let specBody: AskSpecBody = switch body {
        case .command, .edit, .tool:
            .permission
        case .plan:
            .plan
        case .access:
            .access
        case .link(_, _, _, let localPage):
            .link(localPage: localPage)
        case .question(let questions):
            .question(questions.map { q in
                QuestionSpec(
                    multiSelect: q.multiSelect,
                    allowOther: q.allowOther,
                    secret: q.secret,
                    options: q.options.map { o in
                        QuestionOptionSpec(
                            label: o.label,
                            hasPreview: !o.preview.isEmpty,
                            recommended: o.recommended)
                    })
            })
        case .form(_, _, let fields):
            .form(fields)
        case .unknown:
            .unknown
        }
        return AskSpec(
            key: key,
            body: specBody,
            choices: choices.map {
                ChoiceSpec(outcome: $0.outcome, primary: $0.primary, takesNote: $0.takesNote, refuses: $0.refuses)
            },
            replyInstead: replyInstead,
            defaultToNo: defaultToNo)
    }
}
