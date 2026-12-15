//! Writes every message. The layout of the larger ones is in modules of their
//! own.

use super::*;
use crate::message::NoClipboard;
use input::encode_input;

impl Message {
    /// Type and body. A message inside a `View` is written right behind the
    /// view it is about, so that a video frame's bytes are copied only once.
    pub(super) fn put(&self, out: &mut Vec<u8>) {
        match self {
            Message::Hello { version, width, height, locked } => {
                out.push(T_HELLO);
                out.extend(version.to_be_bytes());
                out.extend(width.to_be_bytes());
                out.extend(height.to_be_bytes());
                out.push(*locked as u8);
            }
            Message::VideoConfig { width, height, fps, parameter_sets } => {
                out.push(T_VIDEO_CONFIG);
                out.extend(width.to_be_bytes());
                out.extend(height.to_be_bytes());
                out.push(*fps);
                out.push(parameter_sets.len() as u8);
                for set in parameter_sets {
                    out.extend((set.len() as u16).to_be_bytes());
                    out.extend(set);
                }
            }
            Message::VideoFrame { number, capture_us, keyframe, data } => {
                out.reserve(14 + data.len());
                out.push(T_VIDEO_FRAME);
                out.extend(number.to_be_bytes());
                out.extend(capture_us.to_be_bytes());
                out.push(*keyframe as u8);
                out.extend(data);
            }
            Message::State { locked, bitrate_bps } => {
                out.push(T_STATE);
                out.push(*locked as u8);
                out.extend(bitrate_bps.to_be_bytes());
            }
            Message::Paused { first_frame, clipboard_sent, locked, lock_failed } => {
                out.push(T_PAUSED);
                out.extend(first_frame.to_be_bytes());
                out.extend(clipboard_sent.to_be_bytes());
                out.extend([*locked as u8, *lock_failed as u8]);
            }
            Message::Resumed { locked } => out.extend([T_RESUMED, *locked as u8]),
            Message::Input(event) => {
                out.push(T_INPUT);
                encode_input(event, out);
            }
            Message::MaxResolution { cap, view_width, view_height } => {
                out.push(T_MAX_RESOLUTION);
                out.push(cap.to_wire());
                out.extend(view_width.to_be_bytes());
                out.extend(view_height.to_be_bytes());
            }
            Message::Feedback(fb) => {
                out.push(T_FEEDBACK);
                out.extend(fb.frames.to_be_bytes());
                out.extend(fb.delay_p50_ms.to_be_bytes());
                out.extend(fb.delay_p95_ms.to_be_bytes());
                out.extend(fb.delay_max_ms.to_be_bytes());
                out.extend(fb.bytes.to_be_bytes());
                out.extend(fb.lost.to_be_bytes());
                out.extend(fb.repaired.to_be_bytes());
            }
            Message::RequestKeyframe => out.push(T_REQUEST_KEYFRAME),
            Message::Resend { frame, fragments } => {
                out.push(T_RESEND);
                out.extend(frame.to_be_bytes());
                out.extend((fragments.len() as u16).to_be_bytes());
                for index in fragments {
                    out.extend(index.to_be_bytes());
                }
            }
            Message::Recover { from } => {
                out.push(T_RECOVER);
                out.extend(from.to_be_bytes());
            }
            Message::Confirm { frame } => {
                out.push(T_CONFIRM);
                out.extend(frame.to_be_bytes());
            }
            Message::RequestClipboard => out.push(T_REQUEST_CLIPBOARD),
            Message::WatchClipboard { on } => out.extend([T_WATCH_CLIPBOARD, *on as u8]),
            Message::ClipboardComing => out.push(T_CLIPBOARD_COMING),
            Message::Pause { lock_screen } => out.extend([T_PAUSE, *lock_screen as u8]),
            Message::Resume => out.push(T_RESUME),
            Message::NoClipboard(why) => out.extend([
                T_NO_CLIPBOARD,
                match why {
                    NoClipboard::Nothing => 0,
                    NoClipboard::TooLong => 1,
                    NoClipboard::Denied => 2,
                },
            ]),
            Message::Clipboard { text } => {
                out.push(T_CLIPBOARD);
                out.extend(text.as_bytes());
            }
            Message::StartView(start) => view::put_start(start, out),
            Message::StopView(key) => {
                out.push(T_STOP_VIEW);
                out.extend(key.prefix());
            }
            Message::FocusView(key) => view::put_focus(*key, out),
            Message::ListWindows { request } => {
                out.push(T_LIST_WINDOWS);
                out.extend(request.to_be_bytes());
            }
            Message::ViewStarted { key, pixels } => {
                out.push(T_VIEW_STARTED);
                out.extend(key.prefix());
                window::put_size(*pixels, out);
            }
            Message::ViewStopped { key, reason } => view::put_stopped(*key, *reason, out),
            Message::Windows { request, locked, windows } => window::put_windows(*request, *locked, windows, out),
            Message::View { key, message } => {
                out.push(T_VIEW);
                out.extend(key.prefix());
                message.put(out);
            }
            Message::WindowInput(input) => input::put_window_input(input, out),
            Message::ResizeWindow { request, points } => {
                out.push(T_RESIZE_WINDOW);
                out.extend(request.to_be_bytes());
                window::put_size(*points, out);
            }
            Message::WindowState(state) => window::put_state(state, out),
            Message::AppIcon(icon) => {
                out.push(T_APP_ICON);
                out.extend(icon.png());
            }
            Message::WindowTitle(title) => window::put_title(title, out),
            Message::ListMenus { request } => menu::put_list(*request, out),
            Message::Menus { request, menus } => menu::put_menus(*request, menus, out),
            Message::PressMenu { request, path, title } => menu::put_press(*request, path, title, out),
            Message::MenuPressed { request, outcome } => menu::put_pressed(*request, *outcome, out),
        }
    }
}
