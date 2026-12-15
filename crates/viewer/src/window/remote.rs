//! The window's end of the line to the viewer. Frames are decoded here, on the
//! thread that reads them, and answered one by one.

use super::gate::Situation;
use super::identity::Identity;
use super::screen::Screen;
use super::{Handle, Source, Voice};
use crate::display::VideoSink;
use crate::helper::{Invitation, Outgoing, ToWindow, Wire};
use std::io;
use std::os::unix::net::UnixStream;
use std::sync::Arc;

pub(super) struct Remote {
    stream: UnixStream,
    out: Arc<Outgoing>,
}

impl Remote {
    pub fn accept(invitation: Invitation) -> io::Result<Remote> {
        Ok(Remote { stream: invitation.accept()?, out: Arc::default() })
    }
}

impl Source for Remote {
    fn voice(&self) -> Voice {
        Voice::to(self.out.clone())
    }

    /// Ends with the line, however that ended.
    fn run(self, window: Handle, sink: VideoSink) {
        let Remote { mut stream, out } = self;
        let Ok(mut writer) = stream.try_clone() else { return };
        let outgoing = out.clone();
        std::thread::spawn(move || {
            let _ = outgoing.write_to(&mut writer);
        });
        let voice = Voice::to(out.clone());
        // What the main thread knows.
        let mut told = Situation::default();
        let mut screen = Screen::new(sink);
        while let Ok(message) = ToWindow::read(&mut stream) {
            match screen.take(message) {
                Ok(answer) => answer.into_iter().for_each(|(question, outcome)| voice.answer(question, outcome)),
                Err(ToWindow::Who { title, app, host }) => {
                    let [title, app, host] = [title, app, host].map(|name| name.as_str().to_string());
                    window.on_main(move |ui| ui.open(Identity { title, app, host, icon: None }));
                }
                Err(ToWindow::Title(title)) => window.on_main(move |ui| ui.set_title(title.as_str())),
                Err(ToWindow::Icon(icon)) => window.on_main(move |ui| ui.set_icon(icon.png())),
                Err(ToWindow::Menus(key, request, menus)) => {
                    window.on_main(move |ui| ui.take_menus(key, request, menus))
                }
                Err(ToWindow::MenuPressed(key, _, outcome)) => window.on_main(move |ui| ui.menu_pressed(key, outcome)),
                Err(_) => {}
            }
            let situation = screen.situation();
            if situation != told {
                told = situation;
                window.on_main(move |ui| ui.follow(situation));
            }
        }
        // The viewer is gone, and what it showed goes with it.
        screen.clear();
        out.end();
    }
}
