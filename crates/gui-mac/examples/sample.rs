//! The tests' made-up screens in windows on the display, to try by hand what
//! no test can press: a real trackpad, an input method, VoiceOver.
//!
//! `scripts/buck2 run //crates/gui-mac:sample`

#[cfg(target_os = "macos")]
#[path = "../tests/windows/sample.rs"]
#[allow(dead_code, reason = "the tests look closer than this does")]
mod sample;
#[cfg(target_os = "macos")]
#[path = "../tests/windows/writing.rs"]
#[allow(dead_code, reason = "the tests look closer than this does")]
mod writing;

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gui::geom::size;
    use gui::web::{NewPage, Visit};
    use gui::window::{Life, Opening};
    use gui_mac::{Window, page};

    use crate::sample::{Sample, TITLE_ROW};
    use crate::writing::Writing;

    #[derive(Default)]
    pub struct Try {
        windows: RefCell<Vec<Window>>,
        /// The window as the field's content asks things of it.
        held: RefCell<Option<Rc<dyn gui::window::Window>>>,
    }

    impl Life for Try {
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
            page::go(1, Visit::To("https://amux.sh/".into()));
            let sample = Sample::new();
            sample.page.set(Some(1));
            sample.breathing.set(true);
            let turns = Writing::new();
            let how = |name, title_row| Opening {
                name,
                size: size(900.0, 560.0),
                title_row,
            };
            let writing = Window::open(how("writing", None), turns.clone());
            let held: Rc<dyn gui::window::Window> = Rc::new(writing.clone());
            turns.in_window(&held);
            self.held.replace(Some(held));
            let sample = Window::open(how("sample", Some(TITLE_ROW)), sample);
            self.windows.replace(vec![writing, sample]);
            self.reopened();
        }
        fn reopened(&self) {
            for window in self.windows.borrow().iter() {
                window.show();
            }
        }
        fn closed(&self, window: &str) {
            println!("closed {window}");
        }
        fn quitting(&self) {}
        fn woken(&self) {}
    }
}

fn main() {
    #[cfg(target_os = "macos")]
    gui_mac::run(std::rc::Rc::new(mac::Try::default()));
}
