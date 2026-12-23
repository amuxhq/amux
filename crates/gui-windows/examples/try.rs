//! A screen to try a window by hand on: what no test can press, such as an
//! input method, a touchpad, Narrator or a second display.
//!
//! `scripts/buck2 run //crates/gui-windows:gui-windows-try [ADDRESS]`
//!
//! It writes what it is told to standard output.

#[cfg(windows)]
mod sample {
    use std::cell::OnceCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::Duration;

    use gui::color::Shade;
    use gui::edit::{Edit, Given, Writing};
    use gui::el::*;
    use gui::field::{Look, field};
    use gui::geom::{Size, size};
    use gui::text::{Type, span};
    use gui::turns::{self, Turns};
    use gui::ui::Theme;
    use gui::window::{Around, Clip, Key, Modifiers, Selection, Shortcut, Time, Window as Asked};
    use gui_windows::page::{self, Answer, Go, NewPage, Said};
    use gui_windows::{App, Opening, SystemFonts, Window, now, quit};

    const GROUND: Shade = Shade::hex(0xF0F0F1, 0x1B1B1D);
    const PANEL: Shade = Shade::hex(0xFCFCFC, 0x101010);
    const RAISED: Shade = Shade::hex(0xFFFFFF, 0x242426);
    const LINE: Shade = Shade::hex(0x000000, 0xFFFFFF).alpha(26, 30);
    const OVER: Shade = Shade::hex(0x000000, 0xFFFFFF).alpha(14, 20);
    const INK: Shade = Shade::hex(0x18181B, 0xF5F5F5);
    const QUIET: Shade = Shade::hex(0x71717A, 0xA1A1AA);
    const BLUE: Shade = Shade::hex(0x2563EB, 0x3E7BEE);
    const ROW: f32 = 48.0;
    const PAGE: u64 = 1;

    #[derive(Clone, Debug, PartialEq)]
    pub enum Do {
        Typed(Edit),
        Took(Clip),
        Sent,
        Breathe,
        Card,
        Page(Turn),
        Quit,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Turn {
        Show,
        Again,
        Back,
        Forward,
    }

    pub enum Out {
        Page(Go),
        Quit,
    }

    struct Screen {
        given: Given,
        said: Vec<String>,
        files: Vec<PathBuf>,
        ready: bool,
        breathes: bool,
        card: bool,
        page: bool,
        at: String,
    }

    fn say(said: impl Into<std::borrow::Cow<'static, str>>, ink: Shade) -> El<Do> {
        words(span(said, Type::words(13.0), ink)).lines(1)
    }

    fn button(name: &'static str, does: Do) -> El<Do> {
        row([say(name, INK)])
            .pad_xy(10.0, 6.0)
            .round(6.0)
            .fill(RAISED)
            .hover(OVER)
            .border(1.0, LINE)
            .stiff()
            .press(Offer::Ready(does))
            .help(name)
    }

    fn key(name: &str, key: char, does: Do) -> Item<Do> {
        Item::Do {
            name: name.into(),
            offer: Offer::Ready(does),
            ticked: false,
            shortcut: Some(Shortcut {
                key: Key::Char(key),
                modifiers: Modifiers {
                    control: true,
                    ..Modifiers::default()
                },
            }),
        }
    }

    impl turns::App for Screen {
        type Action = Do;
        type Effect = Out;

        fn step(&mut self, action: Do, _: Time) -> Vec<Out> {
            println!("{action:?}");
            match action {
                Do::Typed(edit) => {
                    let mut held = Writing::new(self.given.clone());
                    held.select_units(Selection {
                        from: edit.range.start,
                        to: edit.range.end,
                    });
                    held.put(edit.with);
                    self.given.text = held.text().clone();
                }
                Do::Took(clip) => {
                    self.files.extend(clip.files);
                    if let Some(picture) = clip.picture {
                        self.said
                            .push(format!("A picture of {} bytes", picture.len()));
                    }
                }
                Do::Sent => {
                    let words = std::mem::take(&mut self.given.text.words);
                    self.given.rev += 1;
                    self.said.push(words);
                }
                Do::Breathe => self.breathes = !self.breathes,
                Do::Card => self.card = !self.card,
                Do::Page(Turn::Show) => self.page = !self.page,
                Do::Page(Turn::Again) => return vec![Out::Page(Go::Again)],
                Do::Page(Turn::Back) => return vec![Out::Page(Go::Back)],
                Do::Page(Turn::Forward) => return vec![Out::Page(Go::Forward)],
                Do::Quit => return vec![Out::Quit],
            }
            Vec::new()
        }

        fn screen(&self, around: &Around, _: Time) -> El<Do> {
            if !self.ready {
                return nothing();
            }
            let title = row([
                say("A window drawn by us", INK),
                say(self.at.clone(), QUIET),
                space(),
                button("Page", Do::Page(Turn::Show)),
                button("Back", Do::Page(Turn::Back)),
                button("Again", Do::Page(Turn::Again)),
            ])
            .height(ROW)
            .pads([0.0, around.buttons[1] / around.scale + 12.0, 0.0, 14.0])
            .gap(10.0)
            .cross(Align::Middle)
            .moves_window();

            let mut dot = layers([]).size(10.0, 10.0).round(5.0).fill(BLUE);
            if self.breathes {
                dot = dot.breathes(Duration::from_millis(1600));
            }
            let tries = row([
                dot,
                button("Breathe", Do::Breathe),
                button("Card", Do::Card).menu(vec![
                    key("Card", 'k', Do::Card),
                    Item::Line,
                    Item::Under("More".into(), vec![key("Breathe", 'b', Do::Breathe)]),
                ]),
            ])
            .gap(8.0)
            .cross(Align::Middle);

            let lines = (0..200).map(|line| {
                row([say(
                    format!("Line {line}: fi -> != 0O1l ☃ 🦀 日本語 العربية"),
                    INK,
                )])
                .pad_xy(8.0, 3.0)
                .round(6.0)
                .hover(OVER)
                .second_menu(vec![key("Breathe", 'b', Do::Breathe)])
                .id(line)
            });
            let said = self.said.iter().cloned().map(|it| say(it, BLUE));
            let files = self
                .files
                .iter()
                .map(|it| say(it.display().to_string(), QUIET));
            let list = scroll("lines", column(lines.chain(said).chain(files)));

            let look = Look {
                set: Type::words(15.0),
                leading: 0.0,
                ink: INK,
                placeholder: QUIET,
                caret: BLUE,
                wash: BLUE.faded(0.35),
                idle_wash: QUIET.faded(0.3),
            };
            let write = field("write", self.given.clone(), look, Do::Typed)
                .placeholder("Write here")
                .lines(1, 8)
                .on(Key::Enter, Some(Do::Sent))
                .takes(|clip, _| {
                    (clip.text.is_none() || !clip.files.is_empty()).then(|| Do::Took(clip.clone()))
                })
                .el([])
                .name("Message");
            let write = row([write.grow()])
                .pad(10.0)
                .round(10.0)
                .fill(RAISED)
                .border(1.0, LINE);
            let left = column([tries, list, write])
                .gap(10.0)
                .pad(12.0)
                .grow()
                .grow_down();

            let mut panes = vec![left];
            if self.page {
                let mut over = vec![page::<Do>(PAGE)];
                if self.card {
                    over.push(
                        column([
                            say("Over the page", INK),
                            button("Go", Do::Page(Turn::Again)),
                        ])
                        .gap(8.0)
                        .pad(14.0)
                        .round(12.0)
                        .fill(RAISED)
                        .border(1.0, LINE)
                        .shadow(Shadow {
                            color: Shade::hex(0, 0).alpha(60, 160),
                            soft: 12.0,
                            down: 4.0,
                        })
                        .size(220.0, 90.0),
                    );
                }
                panes.push(
                    layers(over)
                        .grow()
                        .grow_down()
                        .cross(Align::Middle)
                        .side(Align::Middle)
                        .round(10.0)
                        .clip(),
                );
            }
            let panel = row(panes)
                .fill(PANEL)
                .border(1.0, LINE)
                .round(10.0)
                .grow()
                .grow_down();
            column([
                title,
                column([panel])
                    .grow()
                    .pads([0.0, 6.0, 6.0, 6.0])
                    .grow_down(),
            ])
            .grow_down()
        }

        fn menus(&self) -> Vec<Item<Do>> {
            vec![Item::Under(
                "Try".into(),
                vec![
                    key("Breathe", 'b', Do::Breathe),
                    key("Card", 'k', Do::Card),
                    key("Quit", 'q', Do::Quit),
                ],
            )]
        }

        fn title(&self) -> String {
            "Try a window".into()
        }

        fn least(&self) -> Size {
            size(480.0, 320.0)
        }

        fn carry_out(&mut self, effect: Out, _: &dyn Asked) {
            match effect {
                Out::Page(go) => page::go(PAGE, go),
                Out::Quit => quit(),
            }
        }
    }

    #[derive(Default)]
    pub struct Try {
        address: String,
        turns: OnceCell<Rc<Turns<Screen>>>,
        window: OnceCell<Rc<dyn Asked>>,
        shown: OnceCell<Window>,
    }

    impl Try {
        pub fn new(address: String) -> Self {
            Self {
                address,
                ..Self::default()
            }
        }
    }

    impl App for Try {
        fn name(&self) -> &str {
            "Try a window"
        }

        fn started(&self) {
            let screen = Screen {
                given: Given::default(),
                said: Vec::new(),
                files: Vec::new(),
                ready: false,
                breathes: false,
                card: false,
                page: false,
                at: String::new(),
            };
            let theme = Theme {
                ground: GROUND,
                ring: BLUE,
                scroll_bar: QUIET.faded(0.6),
                wash: BLUE.faded(0.35),
                idle_wash: QUIET.faded(0.3),
                dim: Shade::hex(0, 0).faded(0.3),
                help: |help| {
                    row([say(help.to_owned(), INK)])
                        .pad_xy(8.0, 5.0)
                        .round(6.0)
                        .fill(RAISED)
                        .border(1.0, LINE)
                },
            };
            let turns = Rc::new(Turns::new(screen, theme));
            if let Ok(fonts) = SystemFonts::new() {
                turns.look(|_, ui| ui.fonts().from_system(fonts));
            }
            turns.raise(
                |screen: &mut Screen| {
                    screen.ready = true;
                    Vec::new()
                },
                now(),
            );
            let how = Opening {
                name: "main",
                size: size(960.0, 620.0),
                title_row: Some(ROW),
            };
            let window = Window::open(how, turns.clone());
            let told = turns.clone();
            let how = NewPage {
                remembered: None,
                proxy: None,
                this_device: true,
                answered: None,
                may_go: Rc::new(|_| true),
                said: Rc::new(move |said| {
                    println!("{said:?}");
                    match said {
                        Said::Stands(standing) => told.raise(
                            move |screen: &mut Screen| {
                                screen.at = standing.address;
                                Vec::new()
                            },
                            now(),
                        ),
                        Said::Asks { request, .. } => page::answer(request, Answer::Missing),
                        _ => {}
                    }
                }),
            };
            page::open(PAGE, how);
            page::go(PAGE, Go::To(self.address.clone()));
            let asked: Rc<dyn Asked> = Rc::new(window.clone());
            turns.in_window(&asked);
            window.show();
            let _ = self.window.set(asked);
            let _ = self.shown.set(window);
            let _ = self.turns.set(turns);
        }

        fn reopened(&self) {
            if let Some(window) = self.shown.get() {
                window.show();
            }
        }

        fn closed(&self, _: &Window) {
            println!("closed");
            quit();
        }

        fn quitting(&self) {
            println!("quitting");
        }

        fn woken(&self) {}
    }
}

fn main() {
    #[cfg(windows)]
    {
        let address = std::env::args().nth(1);
        let address = address.unwrap_or_else(|| "https://example.com/".into());
        gui_windows::run(std::rc::Rc::new(sample::Try::new(address)));
    }
}
