//! The commands run in the terminal, from the shell's OSC 133 marks: where
//! each one's prompt, output and end are in the history, its command line,
//! its exit status and how long it ran.

use std::collections::VecDeque;

use ghostty_vt::{MarkId, Prompt, Terminal};
use wire::TerminalCommandMark;

/// Commands kept, oldest dropped first: their marks are what lets a view
/// show a command's status and a capture find its output.
const KEPT: usize = 500;

/// How far above a command's output its prompt is looked for.
const PROMPT_ROWS: u32 = 20;

fn row_text(term: &Terminal, row: u32) -> String {
    let text = term.text_between(row, row).unwrap_or_default();
    text.trim_end().to_owned()
}

#[derive(Debug)]
pub struct Command {
    pub prompt: Option<MarkId>,
    output: Option<MarkId>,
    /// Where its output ended: the row and column the cursor was left on.
    end: Option<(MarkId, u16)>,
    /// Where the command line starts: its row and column.
    input: Option<(MarkId, u16)>,
    /// What the prompt's first row read before anything was typed.
    words: String,
    pub line: String,
    /// The shell's folder when the command started.
    pub cwd: String,
    /// When it started and ended, in milliseconds since the Unix epoch.
    pub started: Option<u64>,
    pub ended: Option<u64>,
    pub exit_code: Option<i32>,
}

impl Command {
    /// One whose prompt is at `prompt` and that has not run.
    fn at(prompt: Option<MarkId>) -> Command {
        Command {
            prompt,
            output: None,
            end: None,
            input: None,
            words: String::new(),
            line: String::new(),
            cwd: String::new(),
            started: None,
            ended: None,
            exit_code: None,
        }
    }

    pub fn duration_ms(&self) -> Option<u64> {
        self.ended?.checked_sub(self.started?)
    }

    pub fn mark(&self) -> TerminalCommandMark {
        TerminalCommandMark {
            command: self.line.clone(),
            exit_code: self.exit_code,
            duration_ms: self.duration_ms(),
        }
    }

    /// Windows draws its screen again after a change of size, and may put a
    /// prompt on another row than the emulator moved it to: as the command
    /// is run, its mark goes to where the prompt is.
    fn find_prompt(&mut self, term: &mut Terminal, below: MarkId) {
        let (Some(prompt), Some(below)) = (self.prompt, term.mark_row(below)) else {
            return;
        };
        let reads = |row| {
            let text = row_text(term, row);
            // Of a narrower screen a row holds only the start.
            !text.is_empty() && (text.starts_with(&self.words) || self.words.starts_with(&text))
        };
        if self.words.is_empty() || term.mark_row(prompt).is_none_or(reads) {
            return;
        }
        let near = below.saturating_sub(PROMPT_ROWS)..below;
        if let Some(row) = near.rev().find(|row| reads(*row))
            && let Ok(found) = term.mark_history_row(row)
        {
            term.unmark(prompt);
            self.prompt = Some(found);
        }
    }

    fn marks(&self) -> impl Iterator<Item = MarkId> + '_ {
        self.prompt
            .iter()
            .chain(&self.output)
            .chain(self.end.as_ref().map(|(m, _)| m))
            .chain(self.input.as_ref().map(|(m, _)| m))
            .copied()
    }
}

#[derive(Default)]
pub struct Commands {
    list: VecDeque<Command>,
    /// A mark ever arrived: the shell has integration.
    pub integrated: bool,
    /// A command's output start ever arrived: the marks say when one runs.
    pub outputs: bool,
    /// Between a command's output starting and its end.
    pub running: bool,
}

impl Commands {
    /// Takes one mark, owning `mark` from here on.
    ///
    /// Each step may be marked more than once: fish marks its own prompts
    /// and commands beside the marks amux's integration adds, and so does a
    /// second integration in the person's own startup files. Marks that
    /// repeat a step are one step.
    pub fn on(
        &mut self,
        term: &mut Terminal,
        prompt: Prompt,
        mark: MarkId,
        x: u16,
        now: u64,
        cwd: String,
    ) {
        self.integrated = true;
        match prompt {
            Prompt::PromptStart => {
                // A command whose end never came (the shell was interrupted
                // before saying) ends where the next prompt starts.
                if self.running {
                    self.finish(None, None, now);
                }
                // A prompt nothing was run at gives way to the next.
                if self.list.back().is_some_and(|c| c.output.is_none()) {
                    for old in self.list.pop_back().iter().flat_map(Command::marks) {
                        term.unmark(old);
                    }
                }
                // Prompts go down the history: a command at or below this one
                // was cleared off the screen, and its mark is on what took
                // its place.
                let at = term.mark_row(mark);
                while let Some(prompt) = self.list.back().and_then(|c| c.prompt)
                    && term.mark_row(prompt).is_some_and(|row| Some(row) >= at)
                {
                    for old in self.list.pop_back().iter().flat_map(Command::marks) {
                        term.unmark(old);
                    }
                }
                self.push(term, Command::at(Some(mark)));
            }
            Prompt::InputStart => match self.list.back_mut() {
                Some(command) if command.output.is_none() => {
                    if let Some((old, _)) = command.input.replace((mark, x)) {
                        term.unmark(old);
                    }
                    let row = command.prompt.and_then(|prompt| term.mark_row(prompt));
                    command.words = row.map_or_else(String::new, |row| row_text(term, row));
                }
                _ => term.unmark(mark),
            },
            Prompt::OutputStart { command } => {
                let line = command.unwrap_or_default().trim().to_string();
                if self.running {
                    term.unmark(mark);
                    if let Some(current) = self.list.back_mut().filter(|c| c.line.is_empty()) {
                        current.line = line;
                    }
                    return;
                }
                if self.list.back().is_none_or(|c| c.output.is_some()) {
                    self.push(term, Command::at(None));
                }
                let current = self.list.back_mut().expect("a command was just made");
                current.find_prompt(term, mark);
                current.output = Some(mark);
                current.line = line;
                current.cwd = cwd;
                current.started = Some(now);
                self.running = true;
                self.outputs = true;
            }
            Prompt::CommandEnd { exit_code } => {
                if self.running {
                    self.finish(Some((mark, x)), exit_code, now);
                } else {
                    term.unmark(mark);
                }
            }
        }
    }

    fn finish(&mut self, end: Option<(MarkId, u16)>, exit_code: Option<i32>, now: u64) {
        self.running = false;
        if let Some(current) = self.list.back_mut() {
            current.end = end;
            current.exit_code = exit_code;
            current.ended = Some(now);
        }
    }

    fn push(&mut self, term: &mut Terminal, command: Command) {
        self.list.push_back(command);
        while self.list.len() > KEPT {
            if let Some(old) = self.list.pop_front() {
                for mark in old.marks() {
                    term.unmark(mark);
                }
            }
        }
    }

    /// The command running, or the last one run.
    pub fn last(&self) -> Option<&Command> {
        self.list.iter().rev().find(|c| c.started.is_some())
    }

    /// The history row of the prompt the shell waits at, if it waits at one.
    pub fn waiting_at(&self, term: &Terminal) -> Option<u32> {
        let command = self.list.back().filter(|c| c.output.is_none())?;
        term.mark_row(command.prompt?)
    }

    /// Where the command line being typed starts, as a history row and
    /// column, while the shell waits at its prompt.
    pub fn input_start(&self, term: &Terminal) -> Option<(u32, u16)> {
        if self.running {
            return None;
        }
        let command = self.list.back()?;
        let (mark, x) = command.input.as_ref()?;
        Some((term.mark_row(*mark)?, *x))
    }

    /// Each command's mark, by the history row its prompt starts on.
    pub fn marks_by_row(&self, term: &Terminal) -> Vec<(u32, TerminalCommandMark)> {
        self.list
            .iter()
            .filter(|c| c.started.is_some())
            .filter_map(|c| Some((term.mark_row(c.prompt?)?, c.mark())))
            .collect()
    }

    /// The command whose prompt starts on history row `row`, and the rows its
    /// output takes, first and last inclusive (None when it printed none).
    pub fn output_of(
        &self,
        term: &Terminal,
        row: u32,
        last_row: u32,
    ) -> Option<(&Command, Option<(u32, u32)>)> {
        let index = self
            .list
            .iter()
            .position(|c| c.prompt.and_then(|m| term.mark_row(m)) == Some(row))?;
        let command = &self.list[index];
        let first = command.output.and_then(|m| term.mark_row(m));
        // The first row after the output: the one the cursor was left on,
        // or the next when the output's last line has no line break and so
        // shares it.
        let end = command
            .end
            .and_then(|(m, x)| Some(term.mark_row(m)? + u32::from(x > 0)))
            .or_else(|| {
                self.list
                    .get(index + 1)?
                    .prompt
                    .and_then(|m| term.mark_row(m))
            });
        let rows = match (first, end) {
            (Some(first), Some(end)) if end > first => Some((first, (end - 1).min(last_row))),
            (Some(_), Some(_)) => None,
            (Some(first), None) => Some((first, last_row)),
            (None, _) => None,
        };
        Some((command, rows))
    }
}

#[cfg(test)]
mod tests {
    use ghostty_vt::Event;

    use super::*;

    fn heard(term: &mut Terminal, commands: &mut Commands, bytes: &str) {
        term.write(bytes.as_bytes());
        for event in term.take_events() {
            if let Event::Prompt { prompt, mark, x } = event {
                commands.on(term, prompt, mark, x, 0, String::new());
            }
        }
    }

    /// What fish 4 writes around a command: its own marks and amux's, in
    /// the order each hook runs.
    const PROMPT: &str = "\x1b]133;A\x07\x1b]133;A;click_events=1\x07$ \x1b]133;B\x07";

    #[test]
    fn a_shell_that_marks_everything_twice_runs_each_command_once() {
        let mut term = Terminal::new(40, 10, 1_000).unwrap();
        let mut commands = Commands::default();
        heard(&mut term, &mut commands, PROMPT);
        heard(
            &mut term,
            &mut commands,
            "false\r\n\x1b]133;C\x07\x1b]133;C;cmdline_url=false\x07oops\r\n",
        );
        assert!(commands.running);
        heard(&mut term, &mut commands, "\x1b]133;D;1\x07\x1b]133;D;1\x07");
        heard(&mut term, &mut commands, PROMPT);
        let marks = commands.marks_by_row(&term);
        assert_eq!(marks.len(), 1, "{marks:?}");
        let (row, mark) = &marks[0];
        assert_eq!(
            (*row, mark.command.as_str(), mark.exit_code),
            (0, "false", Some(1))
        );
        let (command, output) = commands.output_of(&term, 0, 2).unwrap();
        assert_eq!((command.line.as_str(), output), ("false", Some((1, 1))));
        assert_eq!(commands.waiting_at(&term), Some(2));
    }

    /// Enter at an empty prompt draws another: the command run in the end is
    /// marked at the prompt it was typed at, and the rest keep no marks.
    #[test]
    fn prompts_nothing_was_run_at_are_not_kept() {
        let mut term = Terminal::new(40, 10, 1_000).unwrap();
        let mut commands = Commands::default();
        for _ in 0..3 {
            heard(&mut term, &mut commands, &format!("{PROMPT}\r\n"));
        }
        heard(&mut term, &mut commands, PROMPT);
        heard(
            &mut term,
            &mut commands,
            "ls\r\n\x1b]133;C;cmdline_url=ls\x07",
        );
        assert_eq!(commands.list.len(), 1);
        assert_eq!(commands.marks_by_row(&term)[0].0, 3);
        assert_eq!(commands.waiting_at(&term), None);
    }

    /// Windows draws a prompt again two rows further down than the emulator
    /// moved it, as it does after some changes of size, with the mark left
    /// on an empty row.
    #[test]
    fn a_commands_mark_is_beside_its_prompt_though_that_was_drawn_again_elsewhere() {
        let mut term = Terminal::new(40, 10, 1_000).unwrap();
        let mut commands = Commands::default();
        heard(
            &mut term,
            &mut commands,
            "said\r\n\x1b]133;A\x07PS C:\\> \x1b]133;B\x07",
        );
        let again = "\x1b[H\x1b[Ksaid\r\n\x1b[K\r\n\x1b[Kmore\r\n\x1b[KPS C:\\> ";
        heard(&mut term, &mut commands, again);
        let runs = "ls\r\n\x1b]133;C;cmdline_url=ls\x07";
        heard(&mut term, &mut commands, runs);
        assert_eq!(commands.marks_by_row(&term)[0].0, 3);
    }

    /// Prompts go down the history, so one that starts above a command took
    /// its place: a screen cleared row by row, as Windows clears it, leaves
    /// its marks on the empty rows.
    #[test]
    fn commands_cleared_off_the_screen_keep_no_marks() {
        let rows = "\x1b[K\r\n".repeat(9);
        for clear in [
            "\x1b[H\x1b[J".to_owned(),
            format!("\x1b[H{rows}\x1b[K\x1b[H"),
        ] {
            let mut term = Terminal::new(40, 10, 1_000).unwrap();
            let mut commands = Commands::default();
            for said in ["one\r\n", "two\r\n", &clear] {
                heard(&mut term, &mut commands, PROMPT);
                let ran = format!("run\r\n\x1b]133;C;cmdline_url=run\x07{said}\x1b]133;D;0\x07");
                heard(&mut term, &mut commands, &ran);
            }
            assert_eq!(commands.marks_by_row(&term).len(), 3);
            heard(&mut term, &mut commands, PROMPT);
            assert_eq!(commands.marks_by_row(&term), []);
            assert_eq!(commands.waiting_at(&term), Some(0));
        }
    }
}
