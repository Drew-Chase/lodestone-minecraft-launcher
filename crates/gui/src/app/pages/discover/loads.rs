//! The pictures of a page that lists projects: those loaded, those that could not be had, and the queue of those the screen still
//! waits for. Discover and the creator page each hold one.

use std::collections::{HashSet, VecDeque};
use std::time::Instant;

use iced::widget::image::Handle;

use super::images::Asset;
use super::types::Artwork;
use crate::app::retention::Retained;

/// How many pictures load at once. A page of results asks for all its pictures together, and decoding them as one burst
/// is what stalls the window when the tabs change, so the rest wait for a place.
pub(super) const ICONS_AT_ONCE: usize = 4;

/// The pictures a page holds and asks for. A picture expires once nothing has used it for a while (see `retention`).
#[derive(Default)]
pub struct Loads {
    /// The pictures loaded, by what each draws.
    pub(super) pictures: Retained<Asset, Handle>,
    /// The pictures that could not be had, so the scene stands in for them.
    failed: HashSet<Asset>,
    /// The pictures already asked for, loaded or not, so none is asked for twice. A picture that expires is forgotten here,
    /// so it is asked for again when it comes back on screen.
    pub(super) requested: HashSet<Asset>,
    /// The pictures the screen needs, waiting for a place among the loads in flight.
    pub(super) queue: VecDeque<Asset>,
    /// How many pictures are loading now.
    loading: usize,
}

impl Loads {
    /// The pictures to start loading now: each of `on_screen` once, and as many as the loads in flight leave room for, from
    /// the front of the queue. The pictures on screen count as used. A queued picture that has left the screen is dropped, and
    /// asked for again if it comes back.
    pub fn wanted(&mut self, on_screen: &[Asset]) -> Vec<Asset> {
        let mut left = Vec::new();
        self.queue.retain(|asset| {
            let keep = on_screen.contains(asset);
            if !keep {
                left.push(asset.clone());
            }
            keep
        });
        for asset in left {
            self.requested.remove(&asset);
        }
        let now = Instant::now();
        for asset in on_screen {
            if self.requested.insert(asset.clone()) {
                self.queue.push_back(asset.clone());
            }
            self.pictures.touch(asset, now);
        }
        let started = ICONS_AT_ONCE.saturating_sub(self.loading).min(self.queue.len());
        self.loading += started;
        self.queue.drain(..started).collect()
    }

    /// A picture finished loading, or could not be had (`None`). Its place in the loads is free for the next one in the queue.
    pub fn ready(&mut self, asset: Asset, handle: Option<Handle>) {
        self.loading = self.loading.saturating_sub(1);
        match handle {
            Some(handle) => self.pictures.insert(asset, handle, Instant::now()),
            None => {
                self.failed.insert(asset);
            }
        }
    }

    /// Counts `on_screen` as used, and drops the pictures nobody has used for [`IDLE`](crate::app::retention::IDLE). What was
    /// asked for of each one dropped is forgotten. Returns how many were dropped.
    pub fn sweep(&mut self, now: Instant, on_screen: &[Asset]) -> usize {
        for asset in on_screen {
            self.pictures.touch(asset, now);
        }
        let dropped = self.pictures.sweep(now);
        for asset in &dropped {
            self.requested.remove(asset);
        }
        dropped.len()
    }

    /// Drops every picture, and what was asked for, so the screen asks again.
    pub fn clear(&mut self) {
        self.pictures.clear();
        self.requested.clear();
        self.failed.clear();
        self.queue.clear();
    }

    /// The art for the picture `asset` makes of `url`: the picture once it has loaded, a placeholder while it loads, and the
    /// generated scene only when there is no picture or it could not be had.
    pub fn art(&self, url: Option<&str>, asset: impl FnOnce(&str) -> Asset) -> Artwork<'_> {
        let Some(url) = url else {
            return Artwork::Scene;
        };
        let asset = asset(url);
        match self.pictures.get(&asset) {
            Some(handle) => Artwork::Loaded(handle),
            None if self.failed.contains(&asset) => Artwork::Scene,
            None => Artwork::Loading,
        }
    }
}
