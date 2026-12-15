//! What a remote window is called.

use crate::clean::{clean, isolated, joined};

/// Which window it is. The parts come from the other Mac and are never logged,
/// so there is no `Debug`.
#[derive(Clone, PartialEq, Eq, Default)]
pub(crate) struct Identity {
    /// The window's title there, often that of a document.
    pub title: String,
    pub app: String,
    pub host: String,
    /// The app's icon, a PNG. It may be missing or anything else.
    pub icon: Option<Vec<u8>>,
}

impl Identity {
    /// For the title bar: document, app and host.
    pub fn title(&self) -> String {
        joined(&[&self.title, &self.app, &self.host])
    }

    /// For the Dock and the ⌘Tab switcher, where the same app of this Mac is
    /// listed as well.
    pub fn name(&self) -> String {
        joined(&[&self.app, &self.host])
    }

    /// For sentences that name the other Mac. What it is called was chosen here.
    pub fn host(&self) -> String {
        Some(clean(&self.host)).filter(|host| !host.is_empty()).unwrap_or("the other Mac".into())
    }

    /// For sentences that name the app.
    pub fn app(&self) -> String {
        if clean(&self.app).is_empty() {
            "the App".into()
        } else {
            isolated(&self.app)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(title: &str, app: &str, host: &str) -> Identity {
        Identity { title: title.into(), app: app.into(), host: host.into(), icon: None }
    }

    #[test]
    fn the_title_names_document_app_and_host() {
        let notes = identity("Notes.txt", "TextEdit", "studio");
        assert_eq!(notes.title(), "\u{2068}Notes.txt\u{2069} — \u{2068}TextEdit\u{2069} — \u{2068}studio\u{2069}");
        assert_eq!(notes.name(), "\u{2068}TextEdit\u{2069} — \u{2068}studio\u{2069}");
        assert_eq!((notes.app(), notes.host()), ("\u{2068}TextEdit\u{2069}".into(), "studio".into()));
    }

    #[test]
    fn who_has_no_name_is_called_something() {
        let nameless = identity("", "\u{202e}\n", " ");
        assert_eq!((nameless.app(), nameless.host()), ("the App".into(), "the other Mac".into()));
    }
}
