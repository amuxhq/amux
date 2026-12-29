//! Reading what programs print as a person signs in to them. They write for
//! somebody at a terminal and have no output for programs.

/// What a program has drawn so far.
#[derive(Default)]
pub struct Screen {
    drawn: String,
    page: Option<String>,
    /// How much had been drawn when the last answer was typed.
    answered_at: usize,
}

/// How much of what was drawn is kept.
const MOST_KEPT: usize = 256 * 1024;

/// How a program begins what it says of a code it will not take.
const REFUSALS: [&str; 3] = ["That ", "OAuth error", "Invalid code"];

/// What macOS and the programs say where a keychain takes nothing until
/// somebody signs in at the Mac.
const LOCKED: [&str; 3] = [
    "keychain",
    "user interaction is not allowed",
    "errsecinteractionnotallowed",
];

impl Screen {
    pub fn draw(&mut self, bytes: &[u8]) {
        self.drawn.push_str(&String::from_utf8_lossy(bytes));
        if let Some(page) = self.link() {
            self.page = Some(page.to_owned());
        }
        // It redraws while it waits, and a person may take minutes.
        if self.drawn.len() > MOST_KEPT {
            let mut cut = self.drawn.len() - MOST_KEPT / 2;
            while !self.drawn.is_char_boundary(cut) {
                cut += 1;
            }
            self.drawn.drain(..cut);
            self.answered_at = self.answered_at.saturating_sub(cut);
        }
    }

    /// An answer was typed: what is drawn from here on is about it.
    pub fn answered(&mut self) {
        self.answered_at = self.drawn.len();
    }

    /// The page to open.
    pub fn page(&self) -> Option<&str> {
        self.page.as_deref()
    }

    /// The target of the last link drawn, which is whole however the line it
    /// is on wraps. A program that draws none writes the address, beside
    /// shorter ones of its terms or its help.
    fn link(&self) -> Option<&str> {
        let marked = self.drawn.rsplit("\x1b]8;").find_map(|link| {
            let (_, target) = link.split_once(';')?;
            let end = target.find(['\x07', '\x1b'])?;
            Some(&target[..end]).filter(|target| target.starts_with("https://"))
        });
        let written = || {
            let starts = self.drawn.match_indices("https://");
            let whole = starts.filter_map(|(at, _)| {
                let address = &self.drawn[at..];
                let ends = |c: char| c.is_whitespace() || c.is_control();
                Some(&address[..address.find(ends)?])
            });
            whole.max_by_key(|address| address.len())
        };
        marked.or_else(written)
    }

    /// The code its page asks for, which stands alone on the line after the
    /// one that says so.
    pub fn code(&self) -> Option<String> {
        let whole = &self.drawn[..self.drawn.rfind('\n')?];
        let lines = lines(whole);
        let is_code = |line: &&String| {
            line.len() >= 4
                && line.chars().any(|c| c.is_ascii_alphanumeric())
                && (line.chars()).all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-')
        };
        let mut pairs = lines.iter().zip(lines.iter().skip(1));
        let said = pairs
            .find(|(said, code)| said.contains("code") && said.ends_with(':') && is_code(code));
        said.map(|(_, code)| code.clone())
    }

    /// The token, once it is drawn to its end.
    pub fn token(&self) -> Option<&str> {
        self.drawn.match_indices("sk-ant-oat").find_map(|(at, _)| {
            let token = &self.drawn[at..];
            let end = token.find(|c: char| !(c.is_ascii_alphanumeric() || "-_".contains(c)))?;
            // Shorter is the example in its instructions.
            Some(&token[..end]).filter(|token| token.len() > 40)
        })
    }

    /// What it said against the last answer.
    pub fn refused(&self) -> Option<String> {
        lines(&self.drawn[self.answered_at..])
            .into_iter()
            .rev()
            .find(|line| REFUSALS.iter().any(|begins| line.starts_with(begins)))
    }

    /// What to say of its end where it did not sign in: that a keychain is
    /// locked, wherever it said so, or the last thing it said.
    pub fn last_words(&self) -> Option<String> {
        let mut lines = lines(&self.drawn);
        let last = lines.pop();
        let locked = lines.into_iter().find(|line| is_locked_out(line));
        locked.or(last)
    }
}

/// Whether `words` are about a keychain that takes nothing now.
pub fn is_locked_out(words: &str) -> bool {
    let words = words.to_lowercase();
    LOCKED.iter().any(|of| words.contains(of))
}

/// The lines of text in what a terminal was sent. A cursor moved along its
/// line stands for the space it skips.
fn lines(drawn: &str) -> Vec<String> {
    let mut text = String::new();
    let mut rest = drawn.chars().peekable();
    while let Some(c) = rest.next() {
        match c {
            '\x1b' => match rest.next() {
                Some('[') => {
                    let end = rest.by_ref().find(|c| ('\x40'..='\x7e').contains(c));
                    if matches!(end, Some('G' | 'C')) {
                        text.push(' ');
                    }
                }
                Some(']') => {
                    while let Some(c) = rest.next() {
                        if c == '\x07' || (c == '\x1b' && rest.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            c => text.push(c),
        }
    }
    text.split(['\r', '\n'])
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect()
}

/// The page and the code `gh auth login` printed, once it has both.
pub fn github_page(printed: &str) -> Option<(String, String)> {
    let after = |label: &str| {
        let (_, rest) = printed.split_once(label)?;
        let (value, _) = rest.split_once('\n')?;
        Some(value.trim().to_owned())
    };
    let code = after("one-time code: ")?;
    let page = after("in your web browser: ")?;
    Some((page, code))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE: &str = include_str!("../fixtures/claude-setup-token.txt");

    #[test]
    fn claudes_page_is_read_from_its_real_screen() {
        let mut screen = Screen::default();
        let (first, second) = CLAUDE.split_at(CLAUDE.find("XXXX").unwrap());
        screen.draw(first.as_bytes());
        assert_eq!(screen.page(), None, "half a link is not one");
        screen.draw(second.as_bytes());
        assert_eq!(
            screen.page(),
            Some("https://claude.ai/oauth/authorize?XXXXXXXX")
        );
        assert_eq!(screen.token(), None);
        assert_eq!(screen.refused(), None);
    }

    #[test]
    fn claudes_token_is_read_whole_and_its_refusal_as_a_sentence() {
        let mut screen = Screen::default();
        screen.draw(CLAUDE.as_bytes());
        screen.answered();
        screen.draw(b"\x1b[2GThat\x1b[7Gdoesn't\x1b[15Glook like the full code.\r\n");
        assert_eq!(
            screen.refused().as_deref(),
            Some("That doesn't look like the full code.")
        );
        screen.answered();
        assert_eq!(screen.refused(), None);
        let token = format!("sk-ant-oat01-{}_-A", "a1B2".repeat(20));
        screen.draw(token.as_bytes());
        assert_eq!(screen.token(), None, "more of it may be coming");
        screen.draw(b"\x1b[39m\r\n");
        assert_eq!(screen.token(), Some(token.as_str()));
    }

    /// Grok's words are those in its program, 1.0.122; no recording of a
    /// sign-in was made.
    #[test]
    fn a_written_page_and_its_code_are_read_once_they_are_whole() {
        let mut screen = Screen::default();
        screen.draw(b"\r\nTo sign in, open this URL in your browser:\r\n\r\n  https://x.ai/dev");
        assert_eq!((screen.page(), screen.code()), (None, None));
        screen.draw(b"ice?user_code=WXYZ-4821\r\n\r\nConfirm this code in your browser:\r\n\r\n");
        screen.draw(b"  \x1b[1mWXYZ-48");
        assert_eq!(
            screen.page(),
            Some("https://x.ai/device?user_code=WXYZ-4821")
        );
        assert_eq!(screen.code(), None);
        screen
            .draw(b"21\x1b[0m\r\n\r\n\x1b[90mOnly continue with a code you requested.\x1b[0m\r\n");
        assert_eq!(screen.code().as_deref(), Some("WXYZ-4821"));
        screen.draw(b"Couldn't write to the macOS Keychain.\r\nNot signed in.\r\n");
        assert!(is_locked_out(&screen.last_words().unwrap()));
    }

    #[test]
    fn githubs_page_and_code_are_read_from_old_and_new() {
        for printed in [
            include_str!("../fixtures/gh-login-2.45.txt"),
            include_str!("../fixtures/gh-login-2.108.txt"),
        ] {
            let expected = ("https://github.com/login/device", "ABCD-1234");
            let (page, code) = github_page(printed).unwrap();
            assert_eq!((page.as_str(), code.as_str()), expected);
        }
        assert_eq!(github_page("! First copy your one-time code: AB"), None);
    }
}
