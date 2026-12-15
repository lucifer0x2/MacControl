//! The icon of a window's app, which has to be drawn first.

use super::super::ask::Ask;
use super::super::context::Context;
use super::super::later::Later;
use crate::stage::Identity;
use std::sync::mpsc::Sender;

pub struct Icon {
    window: Identity,
    asks: Sender<Ask>,
    /// `None` until it is this view's turn.
    drawing: Option<Later<Option<Vec<u8>>>>,
}

impl Icon {
    pub fn new(window: Identity, asks: Sender<Ask>) -> Icon {
        Icon { window, asks, drawing: None }
    }

    /// Goes on with it. `None` until that has come to an end, and then the PNG
    /// if there is one.
    pub fn look(&mut self, context: &Context, view: u16) -> Option<Option<Vec<u8>>> {
        if let Some(drawing) = &self.drawing {
            return drawing.look().map(Option::flatten);
        }
        let turn = context.icons.take(view)?;
        let (stage, window) = (context.stage.clone(), self.window);
        let draw = move || {
            let png = stage.icon(&window);
            drop(turn);
            png
        };
        self.drawing = Some(Later::run("icon", draw, Context::waker(&self.asks)));
        None
    }
}
