package sh.amux.wire

import sh.amux.push.Said as PushSaid
import sh.amux.push.SandboxStop
import sh.amux.push.Wants

/** Re-exports pure-Kotlin [PushSaid] into `sh.amux.wire` for UniFFI cross-crate imports. */
typealias Said = PushSaid

/** Lifts UniFFI [SaidData] into pure-Kotlin [PushSaid] so `push` stays free of native linkage. */
fun liftSaid(data: SaidData): PushSaid = when (data) {
    is SaidData.Ask -> PushSaid.Ask(
        key = data.key,
        wants = liftWants(data.wants),
        why = data.why,
        more = data.more.toInt(),
    )
    is SaidData.SignedOut -> PushSaid.SignedOut
    is SaidData.UsageLimit -> PushSaid.UsageLimit(resetsAtMs = data.resetsAtMs)
    is SaidData.Failed -> PushSaid.Failed(message = data.message)
    is SaidData.Died -> PushSaid.Died(detail = data.detail)
    is SaidData.SetUpProposed ->
        PushSaid.SetUpProposed(repository = data.repository, changes = data.changes)
    is SaidData.KeyWanted ->
        PushSaid.KeyWanted(
            key = data.key,
            new = data.new,
            changes = data.changes,
            command = data.command,
        )
    is SaidData.SandboxStopped -> PushSaid.SandboxStopped(
        runsOn = data.runsOn,
        why = when (data.why) {
            SandboxStopData.KEY -> SandboxStop.Key
            SandboxStopData.PLAN -> SandboxStop.Plan
            SandboxStopData.REFUSED -> SandboxStop.Refused
            SandboxStopData.NEVER_ANSWERED -> SandboxStop.NeverAnswered
            SandboxStopData.GONE -> SandboxStop.Gone
        },
    )
    is SaidData.TerminalFinished -> PushSaid.TerminalFinished(
        terminal = data.terminal,
        command = data.command,
        exitCode = data.exitCode,
        durationMs = data.durationMs.toLong(),
    )
}

fun lowerSaid(said: PushSaid): SaidData = when (said) {
    is PushSaid.Ask -> SaidData.Ask(
        key = said.key,
        wants = lowerWants(said.wants),
        why = said.why,
        more = said.more.toUInt(),
    )
    is PushSaid.SignedOut -> SaidData.SignedOut
    is PushSaid.UsageLimit -> SaidData.UsageLimit(resetsAtMs = said.resetsAtMs)
    is PushSaid.Failed -> SaidData.Failed(message = said.message)
    is PushSaid.Died -> SaidData.Died(detail = said.detail)
    is PushSaid.SetUpProposed ->
        SaidData.SetUpProposed(repository = said.repository, changes = said.changes)
    is PushSaid.KeyWanted ->
        SaidData.KeyWanted(
            key = said.key,
            new = said.new,
            changes = said.changes,
            command = said.command,
        )
    is PushSaid.SandboxStopped -> SaidData.SandboxStopped(
        runsOn = said.runsOn,
        why = when (said.why) {
            SandboxStop.Key -> SandboxStopData.KEY
            SandboxStop.Plan -> SandboxStopData.PLAN
            SandboxStop.Refused -> SandboxStopData.REFUSED
            SandboxStop.NeverAnswered -> SandboxStopData.NEVER_ANSWERED
            SandboxStop.Gone -> SandboxStopData.GONE
        },
    )
    is PushSaid.TerminalFinished -> SaidData.TerminalFinished(
        terminal = said.terminal,
        command = said.command,
        exitCode = said.exitCode,
        durationMs = said.durationMs.toULong(),
    )
}

private fun liftWants(data: WantsData): Wants = when (data) {
    is WantsData.Run -> Wants.Run(command = data.command)
    is WantsData.Change -> Wants.Change(
        path = data.path,
        files = data.files.toInt(),
        created = data.created,
    )
    is WantsData.Use -> Wants.Use(server = data.server, tool = data.tool)
    is WantsData.Question -> Wants.Question(text = data.text)
    is WantsData.Plan -> Wants.Plan(title = data.title)
    is WantsData.Access -> Wants.Access(reason = data.reason)
    is WantsData.Other -> Wants.Other(server = data.server, text = data.text)
}

private fun lowerWants(wants: Wants): WantsData = when (wants) {
    is Wants.Run -> WantsData.Run(command = wants.command)
    is Wants.Change -> WantsData.Change(
        path = wants.path,
        files = wants.files.toUInt(),
        created = wants.created,
    )
    is Wants.Use -> WantsData.Use(server = wants.server, tool = wants.tool)
    is Wants.Question -> WantsData.Question(text = wants.text)
    is Wants.Plan -> WantsData.Plan(title = wants.title)
    is Wants.Access -> WantsData.Access(reason = wants.reason)
    is Wants.Other -> WantsData.Other(server = wants.server, text = wants.text)
}
