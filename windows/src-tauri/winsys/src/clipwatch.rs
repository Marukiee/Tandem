//! When the clipboard of Linux changes. The X server says it when the clipboard gets a new owner, which is every copy; under Wayland
//! the desktop hands each copy on to its X compatibility layer for the old-style programs, so the same message comes there too. This
//! spares looking at the clipboard every so often, which with a picture on it means reading the whole picture each time.

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, WindowClass};

/// False when there is no X server or it cannot tell, and the caller looks by itself.
pub fn watch(on_change: impl Fn() + Send + Sync + 'static) -> bool {
    let Ok((connection, number)) = x11rb::connect(None) else { return false };
    let Some(root) = connection.setup().roots.get(number).map(|s| s.root) else { return false };
    // The extension has to be asked for its version before it is used.
    if connection.xfixes_query_version(5, 0).ok().and_then(|c| c.reply().ok()).is_none() {
        return false;
    }
    let Some(clipboard) = connection.intern_atom(false, b"CLIPBOARD").ok().and_then(|c| c.reply().ok()).map(|r| r.atom) else { return false };
    let mask = SelectionEventMask::SET_SELECTION_OWNER | SelectionEventMask::SELECTION_WINDOW_DESTROY | SelectionEventMask::SELECTION_CLIENT_CLOSE;
    if connection.xfixes_select_selection_input(root, clipboard, mask).ok().and_then(|c| c.check().ok()).is_none() {
        return false;
    }
    let _ = connection.flush();
    std::thread::Builder::new()
        .name("tandem-clipboard".into())
        .spawn(move || {
            loop {
                match connection.wait_for_event() {
                    Ok(Event::XfixesSelectionNotify(_)) => on_change(),
                    Ok(_) => {}
                    Err(error) => {
                        log::warn!("the clipboard is no longer watched: {error}");
                        return;
                    }
                }
            }
        })
        .is_ok()
}

/// Whether the program that owns the clipboard marks it as a password: it lists `x-kde-passwordManagerHint` among what it offers, as
/// KeePassXC and the password managers of KDE do. Asked of the X server, which under Wayland gets each copy with the same list. False when
/// there is no X server or no answer in time.
pub fn is_secret() -> bool {
    let Ok((connection, number)) = x11rb::connect(None) else { return false };
    let Some(root) = connection.setup().roots.get(number).map(|s| s.root) else { return false };
    let atom = |name: &[u8]| connection.intern_atom(false, name).ok().and_then(|c| c.reply().ok()).map(|r| r.atom);
    let (Some(clipboard), Some(targets), Some(property), Some(hint)) =
        (atom(b"CLIPBOARD"), atom(b"TARGETS"), atom(b"TANDEM_TARGETS"), atom(b"x-kde-passwordManagerHint"))
    else {
        return false;
    };
    let Ok(window) = connection.generate_id() else { return false };
    let made = connection.create_window(0, window, root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new());
    if made.ok().and_then(|c| c.check().ok()).is_none() {
        return false;
    }
    let _ = connection.convert_selection(window, clipboard, targets, property, x11rb::CURRENT_TIME);
    let _ = connection.flush();
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(300);
    let mut secret = false;
    while std::time::Instant::now() < deadline {
        match connection.poll_for_event() {
            Ok(Some(Event::SelectionNotify(notify))) if notify.requestor == window => {
                if notify.property != x11rb::NONE {
                    let reply = connection.get_property(false, window, property, AtomEnum::ATOM, 0, 1024).ok().and_then(|c| c.reply().ok());
                    secret = reply.is_some_and(|r| r.value32().is_some_and(|mut atoms| atoms.any(|a| a == hint)));
                }
                break;
            }
            Ok(Some(_)) => {}
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(5)),
            Err(_) => break,
        }
    }
    let _ = connection.destroy_window(window);
    let _ = connection.flush();
    secret
}
