//! The markdown gallery: every form a reply or a file can take, by name,
//! so each client can draw all of them on one screen and a change to how
//! prose is set is judged everywhere at once (docs/PROSE.md).

use crate::Markdown;

/// Each is a reply unless its name starts `file-`, which is read as a
/// markdown file is.
pub const GALLERY: &[(&str, &str)] = &[
    (
        "table-reply",
        "It works when the frontend reaches the backend through Vite's proxy or through the page's own hostname. It doesn't work when the backend's address is hard-coded as `localhost`.

The page opens as `http://<agent>.localhost:5173`. What happens next depends on how the frontend calls the backend:

| Frontend calls the backend as | Result |
| --- | --- |
| A relative URL (`/api/...`) with Vite proxying it to `localhost:3000` | **Works with no changes.** The browser only talks to 5173. Vite, running on the agent's device, makes the call to 3000 locally. |
| An address built from the page's hostname (`${location.hostname}:3000`) | **Works.** That becomes `<agent>.localhost:3000`, which goes through the preview's proxy to port 3000 on the agent's device. Nothing needs forwarding. |
| A hard-coded address (`http://localhost:3000`, often from `VITE_API_URL`) | **Doesn't work.** The request goes to port 3000 on the phone itself. The preview shows the notice, and the fix is one of the two rows above. |

Your caveat about the backend accepting the name needs to be a little wider for the second row:

- **Origin.** Port 5173 calling port 3000 is a cross-origin request, so the backend must allow the origin `http://<agent>.localhost:5173`. The agent's name isn't known in advance, so the backend has to allow any name under `.localhost`, not one fixed name such as `foo.localhost`.
- **Cookies.** These work without changes. The two ports share cookies, because cookies are scoped by name, not port.

Vite's hot reload uses a websocket back to the page's own host and port, so it works in every case.",
    ),
    (
        "inline",
        "Plain words, **strong words**, *emphasis*, ***both at once***, ~~struck out~~ and `inline code` sit in one paragraph. A link to [the docs](https://amux.sh/docs), a bare address https://amux.sh/docs/guide, and a file, `crates/relay/src/dial.rs:42`, each read differently. **A strong lead with `code` inside it.** *An aside with `code` and a [link](https://amux.sh) in it.*

A long token wraps where it must: `crates/ui-view/src/markdown/tests.rs::a_soft_break_in_a_file_is_a_space`, and so does `${location.hostname}:3000` beside it.",
    ),
    (
        "lines",
        "Agents often write one thing to a line:
Checked the relay logs.
Found the dropped hello at 09:14:07.
Retried with the settle wait; it passes.

A second paragraph comes after a blank line.",
    ),
    (
        "headings",
        "# Grouping the changed files

The overview now lists files under their folders.

## What changed

Folders come after root files.

### Next

Draw the headings.

#### Fourth level

Rarely used, but it happens.

##### Fifth level

###### Sixth level

The end.",
    ),
    (
        "lists",
        "Three steps:

1. Split the read path.
2. Run the spec suite.
3. Land it.

- **Folders** come after root files
- `crates/tui/src/chat/pane.rs` draws the headings
  - nested once
    - nested twice, with a line long enough that it has to wrap onto a second line under its own text
- *Renames* keep their old path

9. Nine
10. Ten
11. Eleven

- [x] Write the parser
- [ ] Port the clients
- [ ] Draw the gallery on every client

A loose list:

- A loose list item with two paragraphs.

  Its second paragraph is part of the same item.

- The next item, with a code block:

  ```sh
  just mac storybook capture --out /tmp/stories
  ```

- And one with a quote:

  > Keep surfaces neutral.",
    ),
    (
        "quotes",
        "> The retry only fires when the socket closes cleanly.
>
> A second paragraph in the quote, with **bold**, `code` and a list:
>
> - one
> - two
>
> > A quote inside the quote.

Oh **really**?",
    ),
    (
        "tables",
        "| Crate | Role | Lines | Tests |
| :--- | :---: | ---: | ---: |
| app-bridge | Shared runtime | 12,480 | 314 |
| app-jni | Android JNI | 2,107 | 41 |
| relay | Packet forwarding | 8,920 | 1,204 |

| Setting | Default | What it does |
| --- | --- | --- |
| `releases_url` | `https://amux.sh/releases` | Where the supervisor looks for a newer amux. A host that cannot reach it keeps the version it has. |
| `channel` | `stable` | Which feed to follow: **stable**, *beta* or ~~nightly~~. |
| `relay` |  | Empty means the account's relay. |

| A | B | C | D | E | F | G |
| --- | --- | --- | --- | --- | --- | --- |
| one | two | three | four | five | six | seven |",
    ),
    (
        "code",
        "A short block:

```rust
fn group(files: &[File]) -> Vec<Folder> {
    todo!(\"sort by folder\")
}
```

One with no language and a line much longer than the column it sits in, which has to scroll sideways rather than wrap:

```
2026-12-07T09:14:07Z relay::link hello 14 sent, waiting for the acknowledgement from the dialling host before the deadline
```

```diff
-      Code::NotFound => \"no such host\",
+      _ => \"could not pair, check the code\",
```

---

A rule above parts this from the blocks before it.",
    ),
    (
        "file-wrapped",
        "# iPhone app

*How the iPhone app is put together.*

The iPhone app is native SwiftUI, iPhone only, with iOS 26.0 as its minimum.

It is a full amux installation in its own process: the daemon runs in the
app, with one profile per account, and the chats and fleet are read from
that in-process runtime through the same services and the same client
library the terminal uses over a socket. The phone runs no agents of its own.
It pairs with the machines that do, reaches them directly on the local network
or through the relay.

A line that ends in a backslash\\
breaks there, as a hard break does.

- A list item written
  over two lines.
- The next item.",
    ),
];

/// The gallery parsed: a reply as a reply is, and a `file-` entry as a
/// markdown file is.
pub fn gallery() -> Vec<(&'static str, Markdown)> {
    GALLERY
        .iter()
        .map(|(name, source)| {
            let markdown = if name.starts_with("file-") {
                Markdown::of_file(source, "/src/amux/docs/IOS.md")
            } else {
                Markdown::parse(source, false)
            };
            (*name, markdown)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    #[test]
    fn each_entry_is_named_once() {
        let mut names = HashSet::new();
        for (name, _) in super::GALLERY {
            assert!(names.insert(name), "named twice: {name:?}");
        }
    }
}
