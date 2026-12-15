//! One bitrate for all views of a connection, and who gets how much of it.

use super::rate::{Rate, Signals};
use super::shape::Shape;
use super::{Target, START_BITRATE};
use macremote_proto::MaxRes;
use std::collections::BTreeMap;

/// What the views without the focus get together.
const OTHERS_SHARE: f64 = 0.3;
/// No view gets less than this, as long as the one with the focus keeps half.
const LEAST: f64 = 300_000.0;

#[derive(Debug)]
pub struct Budget {
    rate: Rate,
    /// Set from outside and held, for measurements.
    fixed: bool,
    focused: Option<u16>,
    views: BTreeMap<u16, Shape>,
}

impl Budget {
    /// `fixed` holds that bitrate, whatever the path says.
    pub fn new(now_ms: u64, fixed: Option<u32>) -> Budget {
        let rate = Rate::new(now_ms, fixed.unwrap_or(START_BITRATE));
        Budget { rate, fixed: fixed.is_some(), focused: None, views: BTreeMap::new() }
    }

    /// Adapts from this bitrate on.
    #[cfg(test)]
    pub fn starting_at(now_ms: u64, bitrate_bps: u32) -> Budget {
        Budget { rate: Rate::new(now_ms, bitrate_bps), ..Budget::new(now_ms, None) }
    }

    /// For all views together.
    pub fn bitrate_bps(&self) -> u32 {
        self.rate.bitrate().round() as u32
    }

    /// What this view should run at; `None` for one that does not.
    pub fn target(&self, view: u16) -> Option<Target> {
        let (width, height, fps) = self.views.get(&view)?.size();
        Some(Target { bitrate_bps: self.share(view).round() as u32, width, height, fps })
    }

    /// The view begins, and the others make room for it.
    pub fn add(&mut self, now_ms: u64, view: u16, native: (u32, u32)) {
        if self.views.is_empty() {
            // Nothing was sent until now.
            self.rate.resume(now_ms);
        }
        self.change(now_ms, |budget| {
            budget.views.insert(view, Shape::new(native, 0.0));
        });
        // As if it had always been there: there is no size yet to hold on to.
        let share = self.share(view);
        self.views.insert(view, Shape::new(native, share));
    }

    /// The view has ended, and what it had goes to the others.
    pub fn remove(&mut self, now_ms: u64, view: u16) {
        self.change(now_ms, |budget| {
            budget.views.remove(&view);
            budget.focused = budget.focused.filter(|focused| *focused != view);
        });
    }

    /// It counts as soon as the view runs. `None`, as while the viewer's user is
    /// in another app, leaves the shares as they are: they would change back a
    /// moment later, and every size costs a key frame.
    pub fn focus(&mut self, now_ms: u64, view: Option<u16>) {
        if view.is_some() {
            self.change(now_ms, |budget| budget.focused = view);
        }
    }

    fn change(&mut self, now_ms: u64, what: impl FnOnce(&mut Budget)) {
        let before: Vec<(u16, f64)> = self.views.keys().map(|view| (*view, self.share(*view))).collect();
        what(self);
        for (view, share) in before {
            let now = self.share(view);
            if let Some(shape) = self.views.get_mut(&view).filter(|_| now != share) {
                shape.new_share(now_ms);
            }
        }
    }

    pub fn set_ceiling(&mut self, view: u16, cap: MaxRes, view_height: u32) {
        let share = self.share(view);
        if let Some(shape) = self.views.get_mut(&view) {
            shape.set_ceiling(cap, view_height, share);
        }
    }

    /// What the view shows has another size from now on.
    pub fn set_native(&mut self, view: u16, native: (u32, u32)) {
        let share = self.share(view);
        if let Some(shape) = self.views.get_mut(&view) {
            shape.set_native(native, share);
        }
    }

    /// Nothing was sent until now, see `Rate::resume`.
    pub fn resume(&mut self, now_ms: u64) {
        self.rate.resume(now_ms);
        self.views.values_mut().for_each(Shape::forget_waits);
    }

    pub fn update(&mut self, now_ms: u64, signals: Signals) {
        if self.views.is_empty() {
            // As in a pause: a quiet path on which nothing is sent proves nothing.
            return self.rate.resume(now_ms);
        }
        if !self.fixed {
            self.rate.update(now_ms, signals);
        }
        let shares: Vec<f64> = self.views.keys().map(|view| self.share(*view)).collect();
        for (shape, share) in self.views.values_mut().zip(shares) {
            if self.fixed {
                shape.settle(now_ms, share);
            } else {
                shape.step(now_ms, share);
            }
        }
    }

    /// `Signals::used_bps` from what each view used, where that is known: all of
    /// it together. The rate then stays within the same multiple of what the
    /// path really carried as with one view. A still view that has most of the
    /// bitrate so keeps it from rising for the others; they would prove only
    /// their own small part, and the still one can move at any moment.
    pub fn proof(&self, used: &[(u16, Option<u32>)]) -> Option<u32> {
        match used {
            [(_, one)] => *one,
            used => Some(used.iter().filter_map(|(_, used)| *used).fold(0, u32::saturating_add)),
        }
    }

    /// One view alone has it all. The one with the focus gets most of it, and
    /// without a focus they are all alike.
    fn share(&self, view: u16) -> f64 {
        let all = self.rate.bitrate();
        if !self.views.contains_key(&view) {
            return 0.0;
        }
        let others = (self.views.len() - 1) as f64;
        let focused = self.focused.filter(|focused| self.views.contains_key(focused));
        match focused {
            _ if others == 0.0 => all,
            None => all / (others + 1.0),
            Some(focused) => {
                let rest = (all * OTHERS_SHARE).max(LEAST * others).min(all / 2.0);
                if view == focused {
                    all - rest
                } else {
                    rest / others
                }
            }
        }
    }
}
