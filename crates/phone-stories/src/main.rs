//! `phone-stories DIR` writes the phone app's screens to DIR, and
//! `phone-stories DIR PART` only one part's, as its module is named.

fn main() {
    let mut arguments = std::env::args_os().skip(1);
    let to = arguments.next().expect("where to write the screens");
    let only = arguments
        .next()
        .map(|part| part.to_string_lossy().into_owned());
    phone_stories::write(to.into(), only.as_deref());
}
