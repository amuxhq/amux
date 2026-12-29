//! Menus from the content's plain description of them: the menu bar, with
//! the items only the system has, and the one opened under the pointer.

use gui::window::{Edit, MenuItem};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEventModifierFlags, NSMenu,
    NSMenuItem,
};
use objc2_foundation::NSString;

use crate::keys;

/// Where the system's own items go, by the names every Mac app has for them.
const WINDOW: &str = "Window";
const HELP: &str = "Help";

/// Puts up the menu bar: the app's own menu first, whatever its items, then
/// the ones described, then Window and Help.
///
/// The items described go to `target`, whose `chosen:` reads the number from
/// the item's tag and whose `validateMenuItem:` says which are off.
pub fn put_up(described: &[MenuItem], app: &str, target: &AnyObject, mtm: MainThreadMarker) {
    let application = NSApplication::sharedApplication(mtm);
    let bar = menu("", mtm);
    let under = |name: &str| {
        described.iter().find_map(|item| match item {
            MenuItem::Under { name: is, items } if is == name => Some(items.as_slice()),
            _ => None,
        })
    };

    let own = menu(app, mtm);
    let system =
        |menu: &NSMenu, name: &str, action: Sel, key: &str, flags: NSEventModifierFlags| {
            let item = item(name, Some(action), key, flags, mtm);
            menu.addItem(&item);
        };
    let command = NSEventModifierFlags::Command;
    let line = |menu: &NSMenu| menu.addItem(&NSMenuItem::separatorItem(mtm));
    system(
        &own,
        &format!("About {app}"),
        sel!(orderFrontStandardAboutPanel:),
        "",
        command,
    );
    line(&own);
    if let Some(items) = under(app) {
        fill(&own, items, target, mtm);
        line(&own);
    }
    let services = menu("Services", mtm);
    hang(&own, &services, mtm);
    application.setServicesMenu(Some(&services));
    line(&own);
    system(&own, &format!("Hide {app}"), sel!(hide:), "h", command);
    let others = command | NSEventModifierFlags::Option;
    system(
        &own,
        "Hide Others",
        sel!(hideOtherApplications:),
        "h",
        others,
    );
    system(&own, "Show All", sel!(unhideAllApplications:), "", command);
    line(&own);
    system(&own, &format!("Quit {app}"), sel!(terminate:), "q", command);
    hang(&bar, &own, mtm);

    for item in described {
        if let MenuItem::Under { name, items } = item
            && ![app, WINDOW, HELP].contains(&name.as_str())
        {
            let made = menu(name, mtm);
            fill(&made, items, target, mtm);
            hang(&bar, &made, mtm);
        }
    }

    let window = menu(WINDOW, mtm);
    system(&window, "Minimize", sel!(performMiniaturize:), "m", command);
    system(&window, "Zoom", sel!(performZoom:), "", command);
    let full = command | NSEventModifierFlags::Control;
    system(
        &window,
        "Enter Full Screen",
        sel!(toggleFullScreen:),
        "f",
        full,
    );
    line(&window);
    if let Some(items) = under(WINDOW) {
        fill(&window, items, target, mtm);
        line(&window);
    }
    system(
        &window,
        "Bring All to Front",
        sel!(arrangeInFront:),
        "",
        command,
    );
    hang(&bar, &window, mtm);

    let help = menu(HELP, mtm);
    fill(&help, under(HELP).unwrap_or_default(), target, mtm);
    hang(&bar, &help, mtm);

    application.setMainMenu(Some(&bar));
    // The system adds the list of windows to the one, and a search to the
    // other.
    application.setWindowsMenu(Some(&window));
    application.setHelpMenu(Some(&help));
}

/// A menu to open where the content asks for it.
pub fn standing_alone(
    items: &[MenuItem],
    target: &AnyObject,
    mtm: MainThreadMarker,
) -> Retained<NSMenu> {
    let made = menu("", mtm);
    fill(&made, items, target, mtm);
    made
}

/// The item of this number, wherever it stands.
pub fn find(items: &[MenuItem], wanted: u32) -> Option<&MenuItem> {
    items.iter().find_map(|item| match item {
        MenuItem::Item { number, .. } => (*number == wanted).then_some(item),
        MenuItem::Under { items, .. } => find(items, wanted),
        MenuItem::Line | MenuItem::Title(_) => None,
    })
}

fn fill(into: &NSMenu, items: &[MenuItem], target: &AnyObject, mtm: MainThreadMarker) {
    for described in items {
        match described {
            MenuItem::Line => into.addItem(&NSMenuItem::separatorItem(mtm)),
            MenuItem::Title(said) => {
                let flags = NSEventModifierFlags::empty();
                into.addItem(&item(said, None, "", flags, mtm));
            }
            MenuItem::Under { name, items } => {
                let under = menu(name, mtm);
                fill(&under, items, target, mtm);
                hang(into, &under, mtm);
            }
            MenuItem::Item {
                number,
                name,
                off,
                ticked,
                shortcut,
                edit,
                more,
                ..
            } => {
                let (key, flags) = match shortcut {
                    Some(shortcut) => keys::equivalent(*shortcut),
                    None => (String::new(), NSEventModifierFlags::empty()),
                };
                // With no target the system's own commands go to whatever
                // has the keyboard.
                let (action, target) = match edit {
                    Some(edit) => (command(*edit), None),
                    None => (sel!(chosen:), Some(target)),
                };
                let made = item(name, Some(action), &key, flags, mtm);
                unsafe { made.setTarget(target) };
                made.setTag(*number as isize);
                made.setState(match ticked {
                    true => NSControlStateValueOn,
                    false => NSControlStateValueOff,
                });
                made.setToolTip(off.as_deref().map(NSString::from_str).as_deref());
                // Not on the oldest systems the app runs on.
                if made.respondsToSelector(sel!(setSubtitle:)) {
                    made.setSubtitle(more.as_deref().map(NSString::from_str).as_deref());
                }
                into.addItem(&made);
            }
        }
    }
}

fn command(edit: Edit) -> Sel {
    match edit {
        Edit::Undo => sel!(undo:),
        Edit::Redo => sel!(redo:),
        Edit::Cut => sel!(cut:),
        Edit::Copy => sel!(copy:),
        Edit::Paste => sel!(paste:),
        Edit::Delete => sel!(delete:),
        Edit::SelectAll => sel!(selectAll:),
        Edit::Reveal => sel!(centerSelectionInVisibleArea:),
    }
}

fn menu(name: &str, mtm: MainThreadMarker) -> Retained<NSMenu> {
    NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(name))
}

fn item(
    name: &str,
    action: Option<Sel>,
    key: &str,
    flags: NSEventModifierFlags,
    mtm: MainThreadMarker,
) -> Retained<NSMenuItem> {
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(name),
            action,
            &NSString::from_str(key),
        )
    };
    item.setKeyEquivalentModifierMask(flags);
    item
}

fn hang(on: &NSMenu, menu: &NSMenu, mtm: MainThreadMarker) {
    let item = item(
        &menu.title().to_string(),
        None,
        "",
        NSEventModifierFlags::empty(),
        mtm,
    );
    item.setSubmenu(Some(menu));
    on.addItem(&item);
}
