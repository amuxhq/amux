//! The pairing window over home: an ask made from here, an ask another
//! device made, and the code a phone scans. Both people compare one number
//! and say yes; the daemon does the pairing, and this says where it is.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ui_view::{PairEnd, pairing_digits};
use wire::answer_ask_request::Answer;

use crate::qr::Code;
use crate::text;
use crate::theme::Theme;

/// What a pairing the app holds open says next.
#[derive(Clone, Debug, PartialEq)]
pub enum PairNews {
    /// The link of the code being shown.
    Code(String),
    /// The device of this name scanned the code, and its person is deciding.
    Joining(String),
    /// Both screens show the number; `token` is what an answer names.
    Compare {
        token: Vec<u8>,
        name: String,
        number: Option<u32>,
    },
    Paired(wire::Peer),
    Ended(PairEnd),
}

/// What the window asks of the app.
#[derive(Clone, Debug, PartialEq)]
pub enum PairAct {
    /// Ask this device to pair.
    Ask(Vec<u8>),
    /// Show a code, for as long as it is held.
    ShowCode,
    /// Answer an ask, in the profile it was made to.
    Answer {
        profile: Vec<u8>,
        token: Vec<u8>,
        answer: Answer,
    },
    /// Withdraw the ask, or put the code away.
    Stop,
}

pub fn peer_name(ask: &wire::WaitingAsk) -> &str {
    match ask.peer.as_ref().map(|peer| peer.name.as_str()) {
        None | Some("") => "A device",
        Some(name) => name,
    }
}

/// Where an ask made from here stands.
#[derive(Debug)]
enum Asked {
    Connecting,
    Compare {
        token: Vec<u8>,
        number: Option<u32>,
    },
    /// This side said yes.
    Waiting,
    Ended(PairEnd),
}

/// Where an ask made to this machine stands.
#[derive(Debug)]
enum Asking {
    Compare,
    /// This side said yes.
    Waiting,
    /// It ended without pairing, and why.
    Ended(String),
}

#[derive(Debug)]
enum Showing {
    Asked {
        host: Vec<u8>,
        name: String,
        at: Asked,
    },
    Asking {
        ask: wire::WaitingAsk,
        at: Asking,
    },
    Code {
        code: Option<Code>,
        joining: Option<String>,
        failed: Option<PairEnd>,
    },
}

/// The window while it is open.
#[derive(Debug)]
pub struct PairWindow {
    showing: Showing,
}

/// What a key did to the window.
#[derive(Debug, PartialEq)]
pub enum Pressed {
    Stays(Option<PairAct>),
    Closes(Option<PairAct>),
}

impl PairWindow {
    /// Asks `host` to pair, or opens its own ask when one waits here.
    pub fn with(host: &[u8], name: &str, asks: &[wire::WaitingAsk]) -> (Self, Option<PairAct>) {
        let theirs = asks
            .iter()
            .find(|ask| ask.peer.as_ref().is_some_and(|peer| peer.host_id == host));
        if let Some(ask) = theirs {
            return (Self::answering(ask.clone()), None);
        }
        let window = PairWindow {
            showing: Showing::Asked {
                host: host.to_vec(),
                name: name.to_owned(),
                at: Asked::Connecting,
            },
        };
        (window, Some(PairAct::Ask(host.to_vec())))
    }

    pub fn answering(ask: wire::WaitingAsk) -> Self {
        let at = if ask.answered {
            Asking::Waiting
        } else {
            Asking::Compare
        };
        PairWindow {
            showing: Showing::Asking { ask, at },
        }
    }

    pub fn code() -> (Self, PairAct) {
        let window = PairWindow {
            showing: Showing::Code {
                code: None,
                joining: None,
                failed: None,
            },
        };
        (window, PairAct::ShowCode)
    }

    pub fn title(&self) -> String {
        match &self.showing {
            Showing::Asked { name, .. } => format!("Pair with {name}"),
            Showing::Asking { ask, .. } => format!("{} wants to pair", peer_name(ask)),
            Showing::Code { .. } => "Add a device".to_owned(),
        }
    }

    /// The pairing this window shows moved on. Pairing closes it, which the
    /// caller does.
    pub fn news(&mut self, news: PairNews) {
        match (&mut self.showing, news) {
            (
                Showing::Asked { name, at, .. },
                PairNews::Compare {
                    token,
                    name: said,
                    number,
                },
            ) => {
                *name = said;
                *at = Asked::Compare { token, number };
            }
            (Showing::Asked { at, .. }, PairNews::Ended(end)) => *at = Asked::Ended(end),
            (
                Showing::Code {
                    code,
                    joining,
                    failed,
                },
                news,
            ) => match news {
                PairNews::Code(link) => {
                    *code = Code::encode(&link);
                    *joining = None;
                    *failed = None;
                }
                PairNews::Joining(name) => *joining = Some(name),
                PairNews::Ended(end) => *failed = Some(end),
                _ => {}
            },
            _ => {}
        }
    }

    /// The asks waiting here changed: the one shown may have been withdrawn
    /// or answered on another client.
    pub fn asks_changed(&mut self, asks: &[wire::WaitingAsk]) {
        if let Showing::Asking { ask, at } = &mut self.showing
            && matches!(at, Asking::Compare)
        {
            match asks.iter().find(|now| now.token == ask.token) {
                Some(now) if now.answered => *at = Asking::Waiting,
                Some(_) => {}
                None => *at = Asking::Ended(format!("{} stopped asking.", peer_name(ask))),
            }
        }
    }

    /// How a yes said here ended. True closes the window: the two paired.
    pub fn answered(&mut self, token: &[u8], ended: Option<&PairEnd>) -> bool {
        let Showing::Asking { ask, at } = &mut self.showing else {
            return false;
        };
        if ask.token != token {
            return false;
        }
        if let Some(end) = ended {
            *at = Asking::Ended(end.words(peer_name(ask)));
        }
        ended.is_none()
    }

    pub fn key(&mut self, key: KeyEvent) -> Pressed {
        match (&mut self.showing, key.code) {
            (Showing::Asking { ask, at }, KeyCode::Char(answer @ ('y' | 'n' | 'i')))
                if matches!(at, Asking::Compare) =>
            {
                let answer = match answer {
                    'y' => Answer::Pair(wire::PairYes {}),
                    no => Answer::No(wire::PairNo { ignore: no == 'i' }),
                };
                let yes = matches!(answer, Answer::Pair(_));
                let act = Some(PairAct::Answer {
                    profile: ask.profile_id.clone(),
                    token: ask.token.clone(),
                    answer,
                });
                if yes {
                    *at = Asking::Waiting;
                    Pressed::Stays(act)
                } else {
                    Pressed::Closes(act)
                }
            }
            // Left without an answer, the ask goes on waiting on home.
            (Showing::Asking { .. }, KeyCode::Esc | KeyCode::Char('q')) => Pressed::Closes(None),
            (Showing::Asked { at, .. }, KeyCode::Char('y')) => match at {
                Asked::Compare { token, .. } => {
                    let act = PairAct::Answer {
                        profile: Vec::new(),
                        token: std::mem::take(token),
                        answer: Answer::Pair(wire::PairYes {}),
                    };
                    *at = Asked::Waiting;
                    Pressed::Stays(Some(act))
                }
                _ => Pressed::Stays(None),
            },
            (Showing::Asked { host, at, .. }, KeyCode::Enter) => match at {
                Asked::Ended(_) => {
                    *at = Asked::Connecting;
                    Pressed::Stays(Some(PairAct::Ask(host.clone())))
                }
                _ => Pressed::Stays(None),
            },
            (_, KeyCode::Esc | KeyCode::Char('q' | 'n')) => Pressed::Closes(Some(PairAct::Stop)),
            _ => Pressed::Stays(None),
        }
    }

    /// The window's lines, for a screen of `area`.
    pub fn draw(&self, area: Rect, theme: Theme) -> Vec<Line<'static>> {
        let room = usize::from(area.width).saturating_sub(8).min(56);
        let mut rows = vec![Line::default()];
        let legend = |keys: &[(&str, &str)]| crate::panel::legend(keys, theme);
        match &self.showing {
            Showing::Asked { name, at, .. } => match at {
                Asked::Connecting => {
                    rows.push(waiting("Getting a number to compare", theme));
                    rows.push(Line::default());
                    rows.push(legend(&[("esc", "cancel")]));
                }
                Asked::Compare { number, .. } => {
                    let question = match number {
                        Some(_) => format!("Does {name} show this number?"),
                        None => format!("Pair with {name}?"),
                    };
                    rows.push(Line::from(Span::styled(question, theme.emphasis())));
                    rows.push(Line::default());
                    if let Some(number) = number {
                        rows.extend(digits(&pairing_digits(*number), theme));
                        rows.push(Line::default());
                    }
                    let grants = "Paired, the two can run agents on each other as you.";
                    rows.extend(wrapped(grants, room, theme));
                    rows.push(Line::default());
                    rows.push(legend(&[("y", "they match"), ("esc", "cancel")]));
                }
                Asked::Waiting => {
                    rows.push(waiting(&format!("Waiting for {name}"), theme));
                    rows.extend(wrapped("Nothing there? Open amux on it.", room, theme));
                    rows.push(Line::default());
                    rows.push(legend(&[("esc", "cancel")]));
                }
                Asked::Ended(end) => {
                    for words in text::wrap(&end.words(name), room) {
                        rows.push(Line::from(Span::styled(words, theme.text())));
                    }
                    rows.push(Line::default());
                    rows.push(legend(&[("enter", "try again"), ("esc", "close")]));
                }
            },
            Showing::Asking { ask, at } => {
                let name = peer_name(ask);
                match at {
                    Asking::Compare => {
                        rows.extend(digits(&pairing_digits(ask.number), theme));
                        rows.push(Line::default());
                        let grants = format!(
                            "Pair only if you just started this on {name} and it shows this \
                             number. It can then run agents here as you."
                        );
                        rows.extend(wrapped(&grants, room, theme));
                        rows.push(Line::default());
                        rows.push(legend(&[
                            ("y", "they match"),
                            ("n", "not now"),
                            ("i", "ignore"),
                            ("esc", "close"),
                        ]));
                    }
                    Asking::Waiting => {
                        rows.push(waiting(&format!("Waiting for {name}"), theme));
                        rows.push(Line::default());
                        rows.push(legend(&[("esc", "close")]));
                    }
                    Asking::Ended(words) => {
                        rows.extend(wrapped(words, room, theme));
                        rows.push(Line::default());
                        rows.push(legend(&[("esc", "close")]));
                    }
                }
            }
            Showing::Code {
                code,
                joining,
                failed,
            } => {
                return code_rows(
                    code.as_ref(),
                    joining.as_deref(),
                    failed.as_ref(),
                    area,
                    theme,
                );
            }
        }
        rows
    }
}

/// The code with the words beside it, or the words alone where the screen
/// has no room for it.
fn code_rows(
    code: Option<&Code>,
    joining: Option<&str>,
    failed: Option<&PairEnd>,
    area: Rect,
    theme: Theme,
) -> Vec<Line<'static>> {
    const GAP: usize = 3;
    const WORDS: usize = 28;
    // The panel's borders and the columns inside them.
    let (across, down) = (
        usize::from(area.width).saturating_sub(4),
        usize::from(area.height).saturating_sub(2),
    );
    let fits = code.filter(|code| {
        let (columns, rows) = code.cells();
        columns + GAP + WORDS <= across && rows <= down
    });
    let room = if fits.is_some() || code.is_none() {
        WORDS
    } else {
        across.min(56)
    };
    let mut words = vec![Line::default()];
    words.push(Line::from(Span::styled("A phone", theme.emphasis())));
    words.extend(wrapped(
        "Scan the code with its camera. It gets amux if the phone doesn’t have it. If it \
         does, they pair.",
        room,
        theme,
    ));
    words.push(Line::default());
    words.push(Line::from(Span::styled("A computer", theme.emphasis())));
    words.extend(wrapped(
        "Run amux there. On the same network it shows up in Devices.",
        room,
        theme,
    ));
    words.push(Line::default());
    match (failed, joining, code) {
        (Some(end), ..) => words.extend(wrapped(&end.words("the phone"), room, theme)),
        (_, Some(name), _) => words.push(waiting(&format!("{name} scanned it"), theme)),
        (_, _, Some(_)) if fits.is_none() => {
            let (columns, rows) = code.map_or((0, 0), Code::cells);
            let make = format!(
                "Make this window {} columns by {} rows to show the code.",
                columns + GAP + WORDS + 4,
                rows + 2
            );
            words.extend(wrapped(&make, room, theme));
        }
        (_, _, Some(_)) => {}
        (_, _, None) => words.push(waiting("Making a code", theme)),
    }
    words.push(Line::default());
    words.push(crate::panel::legend(&[("esc", "close")], theme));
    let Some(code) = fits else {
        return words;
    };
    let dark_ground = crate::theme::luminance(theme.tokens.background.rgb) < 0.18;
    let drawn = code.lines(dark_ground, theme.text());
    let column = code.cells().0 + GAP;
    (0..drawn.len().max(words.len()))
        .map(|at| {
            let mut line = drawn.get(at).cloned().unwrap_or_default();
            if let Some(words) = words.get(at).filter(|words| !words.spans.is_empty()) {
                text::pad_to(&mut line, column);
                line.spans.extend(words.spans.iter().cloned());
            }
            line
        })
        .collect()
}

fn wrapped(words: &str, room: usize, theme: Theme) -> Vec<Line<'static>> {
    text::wrap(words, room)
        .into_iter()
        .map(|words| Line::from(Span::styled(words, theme.muted())))
        .collect()
}

fn waiting(words: &str, theme: Theme) -> Line<'static> {
    Line::from(vec![
        Span::styled("● ", theme.attention()),
        Span::styled(words.to_owned(), theme.muted()),
    ])
}

/// The columns a digit block adds at each side of its digits.
const INSET: usize = 3;

/// Digits or a code to compare or type elsewhere, in a block of their own.
pub fn digits(digits: &str, theme: Theme) -> [Line<'static>; 3] {
    let block = theme.chip_raised().patch(theme.emphasis());
    let blank = " ".repeat(text::str_width(digits) + 2 * INSET);
    let inset = " ".repeat(INSET);
    [blank.clone(), format!("{inset}{digits}{inset}"), blank]
        .map(|row| Line::from(Span::styled(row, block)))
}
