//! The tests' made-up screen in a window on the display, to try by hand what
//! no test can press: a real trackpad, an input method, VoiceOver.
//!
//! `scripts/buck2 run //crates/gui-mac:sample`

#[cfg(target_os = "macos")]
#[path = "../tests/windows/sample.rs"]
#[allow(dead_code, reason = "the tests look closer than this does")]
mod sample;

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gui::geom::size;
    use gui_mac::page::{self, Go, NewPage};
    use gui_mac::{App, Opening, Window};

    use crate::sample::{Sample, TITLE_ROW};

    #[derive(Default)]
    pub struct Try {
        windows: RefCell<Vec<Window>>,
    }

    impl App for Try {
        fn name(&self) -> &str {
            "Sample"
        }
        fn started(&self) {
            page::open(
                1,
                NewPage {
                    remembered: None,
                    proxy: None,
                    this_device: true,
                    answered: None,
                    may_go: Rc::new(|_| true),
                    said: Rc::new(|said| println!("{said:?}")),
                },
            );
            page::go(1, Go::To("https://amux.sh/".into()));
            for (name, page) in [("first", Some(1)), ("second", None)] {
                let sample = Sample::new();
                sample.page.set(page);
                sample.breathing.set(page.is_some());
                let how = Opening {
                    name,
                    size: size(900.0, 560.0),
                    title_row: page.map(|_| TITLE_ROW),
                };
                self.windows.borrow_mut().push(Window::open(how, sample));
            }
            self.reopened();
        }
        fn reopened(&self) {
            for window in self.windows.borrow().iter().rev() {
                window.show();
            }
        }
        fn closed(&self, window: &Window) {
            println!("closed {}", window.name());
        }
        fn quitting(&self) {}
        fn woken(&self) {}
    }
}

fn main() {
    #[cfg(target_os = "macos")]
    gui_mac::run(std::rc::Rc::new(mac::Try::default()));
}
