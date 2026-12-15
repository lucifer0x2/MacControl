//! What the host says about views on the ordered stream, video included if it
//! sends that there too.

use super::{Link, Session, Ui, View, WindowNews};
use crate::net::decode::{Config, Picture};
use macremote_proto::{Message, StopReason, ViewKey};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Instant;

/// The reader thread's: the format that came last, which is that of the view's
/// next frame. `None` is the one picture of a session without views.
pub(in crate::net) type Configs = BTreeMap<Option<ViewKey>, Config>;

impl Link {
    /// Does nothing about what a host without views has no business to say.
    pub(in crate::net) fn on_view_message(&self, message: Message, configs: &mut Configs, ui: &dyn Ui, epoch: Instant) {
        if self.session() != Session::Views {
            return;
        }
        match message {
            Message::ViewStarted { key, pixels } if key.is_desktop() => {
                if self.views().desktop_started(key) {
                    ui.hello(pixels.width(), pixels.height());
                    ui.views();
                }
            }
            Message::ViewStarted { key, pixels } => self.views().window_started(key, pixels),
            Message::ViewStopped { key, reason } if key.is_desktop() => {
                if self.views().desktop_stopped(key, reason) {
                    eprintln!("the host stopped Desktop: {reason:?}");
                    self.clipboard_follows();
                    ui.views();
                }
            }
            Message::ViewStopped { key, reason } => {
                let ended = self.views().window_stopped(key, reason);
                if let Some(end) = ended {
                    eprintln!("the host stopped a window: {reason:?}");
                    if reason == StopReason::SourceClosed {
                        self.notice("The window was closed on the other Mac");
                    }
                    ui.window_ended(end);
                }
            }
            Message::Windows { request, locked, windows } => {
                if self.views().list.answered(request, locked, windows) {
                    ui.views();
                }
            }
            Message::View { key, message } => match *message {
                Message::WindowState(state) => self.views().window_state(key, state),
                Message::AppIcon(icon) => self.views().window_icon(key, icon),
                Message::WindowTitle(title) => self.views().window_title(key, title),
                Message::Menus { request, menus } => {
                    self.views().window_news(key, WindowNews::Menus(key, request, menus));
                }
                Message::MenuPressed { request, outcome } => {
                    self.views().window_news(key, WindowNews::MenuPressed(key, request, outcome));
                }
                message => self.on_streamed_video(Some(key), message, configs, epoch),
            },
            _ => {}
        }
    }

    /// `message` is a `VideoConfig` or a `VideoFrame`; any other is ignored.
    pub(in crate::net) fn on_streamed_video(
        &self,
        key: Option<ViewKey>,
        message: Message,
        configs: &mut Configs,
        epoch: Instant,
    ) {
        let Some(view) = self.view_of(key) else { return };
        match message {
            Message::VideoConfig { width, height, parameter_sets, .. } => {
                // Those of earlier generations are of no use any more.
                configs.retain(|other, _| other.map(|other| other.view) != key.map(|key| key.view));
                configs.insert(key, Config { width, height, parameter_sets });
            }
            Message::VideoFrame { number, capture_us, keyframe, data } => {
                self.video_elsewhere.store(true, Relaxed);
                let config = configs.remove(&key);
                // A view's new generation after a pause says the same by itself.
                if key.is_none() && self.first_frame().is_none_or(|first| number < first) {
                    return;
                }
                view.arrived(capture_us, epoch, data.len());
                let picture = Picture { number, config, capture_us, keyframe, restarts: keyframe, data, confirm: None };
                view.decoding.push(key, picture);
            }
            _ => {}
        }
    }

    /// The view whose video this is; `None` if it does not run any more.
    fn view_of(&self, key: Option<ViewKey>) -> Option<Arc<View>> {
        match key {
            None => Some(self.desktop.clone()),
            Some(key) => self.views().run(key).map(|run| run.view.clone()),
        }
    }
}
