//! Mods tab — the mod jars in the instance's `mods/` folder as one divided list, with a text filter, a switch and a menu
//! per mod. A mod that came from a platform opens its resource page when pressed, and one that did not opens the search
//! that links it to a project. The list builds only the rows on screen, so a folder of thousands of mods scrolls as
//! smoothly as a short one.
//!
//! The folder is read by [`super::files`]. The root reads each mod's recorded source, checks the mods against their
//! platforms, and carries out the actions the menu and the dialogs ask for. The tab applies what comes back.

mod access_log;
mod dialog;
mod grade;
mod list;
mod menu;
mod toolbar;

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use iced::widget::scrollable::AbsoluteOffset;
use iced::widget::{Id, Text, column, container, image, operation, responsive};
use iced::{Element, Fill, Padding, Task};
use lodestone_platforms::ContentVersion;

pub use super::activity::{AccessLog, LogData, LogMessage, ModActivity, Scored};
pub use dialog::{
    Associate, Dependencies, DependentKind, DependentLine, Dependents, Dialog, Line, Message as DialogMessage, Picked, Switch, scroll_to_release,
};
pub use grade::{FileCheck, Grade};
pub use menu::Action;

use super::GUTTER;
use super::files::ModFile;
use crate::app::components::panel::panel;
use crate::app::components::scrollbar;
use crate::app::lang;
use crate::app::retention::Retained;
use crate::app::shared_library::ModSource;
use crate::app::theme::{color, fonts};

/// The active filter: a case-insensitive match on name or author, the updates chip, which narrows the list to the mods
/// the platforms have a newer release for, the disabled chip, which narrows it to the mods that are switched off, and
/// the duplicates chip, which narrows it to the mods that share a mod id with another jar in the folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModFilter {
    pub query: String,
    pub updates_only: bool,
    pub disabled_only: bool,
    pub duplicates_only: bool,
}

impl ModFilter {
    /// Whether `row` passes the filter.
    pub fn matches(&self, row: &Row) -> bool {
        let entry = &row.file;
        (!self.updates_only || row.update.is_some())
            && (!self.disabled_only || !entry.enabled)
            && (!self.duplicates_only || row.duplicate)
            && (self.query.is_empty()
                || contains_ignore_case(&entry.name, &self.query)
                || entry.author.as_deref().is_some_and(|author| contains_ignore_case(author, &self.query)))
    }
}

fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

/// One mod in the list: its jar, the platform source it was installed from when that is known, the newer release the
/// platform has when there is one, whether another mod in the folder depends on it, and whether another jar in the
/// folder declares the same mod id.
#[derive(Debug)]
pub struct Row {
    pub file: ModFile,
    pub source: Option<ModSource>,
    pub update: Option<ContentVersion>,
    /// Whether another mod in the folder names this one as a dependency, which makes it a library.
    pub library: bool,
    /// Whether another jar in the folder declares this mod's id, whatever its version or file name. Every copy is a
    /// duplicate, switched off or not.
    pub duplicate: bool,
}

/// The Mods tab's state.
#[derive(Debug, Default)]
pub struct State {
    rows: Vec<Row>,
    filter: ModFilter,
    /// Indices into `rows` that pass `filter`, kept current by `refilter`.
    visible: Vec<usize>,
    /// Where the list is scrolled to, from the scroll it reports.
    scroll_y: f32,
    /// The recorded source of each mod, by file name. Kept apart from the rows, so a rescan joins them again.
    sources: HashMap<String, ModSource>,
    /// The newer release of each mod that has one, by file name.
    updates: HashMap<String, ContentVersion>,
    /// The files whose action is in flight. Their menus show nothing until it lands.
    busy: HashSet<String>,
    /// The dialog on top of the tab, when one is open.
    dialog: Option<Dialog>,
    /// Whether a check of these mods against the platforms is in flight. A second check waits for it to end.
    checking: bool,
    /// The picture of each platform project a linked mod came from, by [`project_key`]. It stands in for a jar that
    /// declares none.
    project_icons: Retained<String, image::Handle>,
    /// The projects whose picture has been asked for, so each is asked once. A picture that expires is asked for again.
    icons_asked: HashSet<String>,
    /// The file name of the row under the pointer, if any. The row lifts while it is set.
    hovered: Option<String>,
    /// Whether the instance is locked to its modpack. A locked instance offers no action that changes a mod.
    locked: bool,
    /// Whether the updates Update all started are still running. The button waits while they are.
    updating_all: bool,
    /// Whether the instance keeps snapshots at all. The snapshot button is off while it does not.
    snapshots_enabled: bool,
    /// Whether the instance's update checks are off. While they are, no mod shows an update.
    updates_disabled: bool,
    /// What Modgrade said of each mod, by file name. Empty while the Modgrade checks are off.
    grades: HashMap<String, Grade>,
    /// The file name of the mod whose Modgrade panel is open, if any.
    grade_open: Option<String>,
    /// What each mod did in the instance's monitored runs, by the key its log is kept under.
    activity: HashMap<String, ModActivity>,
}

/// The key of the platform project a record names, by platform and project id.
pub fn project_key(record: &ModSource) -> String {
    format!("{}:{}", record.platform, record.project_id)
}

/// The ids that some mod in `mods` names as a dependency it uses. A mod carrying one of them is a library.
fn libraries_of(mods: &[ModFile]) -> HashSet<String> {
    mods.iter()
        .flat_map(|file| &file.dependencies)
        .filter(|dependency| DependentKind::of(dependency.kind).is_some())
        .map(|dependency| dependency.id.clone())
        .collect()
}

/// The mod ids that more than one jar in `mods` declares. Only the id counts, so versions and file names do not matter,
/// and a jar that declares no id is never a duplicate.
fn duplicated_ids(mods: &[ModFile]) -> HashSet<String> {
    let mut copies: HashMap<&str, usize> = HashMap::new();
    for id in mods.iter().filter_map(|file| file.id.as_deref()) {
        *copies.entry(id).or_default() += 1;
    }
    copies.into_iter().filter(|&(_, count)| count > 1).map(|(id, _)| id.to_string()).collect()
}

/// Messages the Mods tab handles, or passes to the root.
#[derive(Debug, Clone)]
pub enum Message {
    /// The filter text changed.
    Query(String),
    /// The updates chip was pressed. `true` narrows the list to the mods with a newer release.
    Updates(bool),
    /// The disabled chip was pressed. `true` narrows the list to the mods that are switched off.
    Disabled(bool),
    /// The duplicates chip was pressed. `true` narrows the list to the mods that share a mod id with another jar.
    Duplicates(bool),
    /// Update all was pressed. The root installs every newer release, one mod after another.
    UpdateAll,
    /// Snapshot was pressed. The root saves every mod the instance holds, so a rollback can put them back.
    Snapshot,
    /// A mod's switch was flipped, by file name. The root renames the jar and answers with the new name.
    Toggle { file_name: String, enabled: bool },
    /// The pointer entered (`hovered`) or left the row of the mod with this file name.
    Hover { file_name: String, hovered: bool },
    /// Add Mod was pressed. The root opens Discover on the instance's mods.
    Add,
    /// The list scrolled to this offset.
    Scrolled(f32),
    /// A mod's row was pressed, by file name. The root opens its resource page, or the search that links it.
    Open(String),
    /// The author on a mod's row was pressed, by file name. The root opens their page.
    Creator(String),
    /// A row of a mod's menu was picked, by file name. A separator sends `None`. The root carries the action out.
    Menu { file_name: String, action: Option<Action> },
    /// A message of the dialog on top of the tab.
    Dialog(DialogMessage),
    /// A mod's Modgrade badge was pressed, by file name. It opens the badge's panel, or closes it.
    GradeToggle(String),
    /// A press outside the open Modgrade panel, or Escape.
    GradeDismiss,
    /// The panel's link to Modgrade was pressed. The root opens the address.
    GradeOpen(String),
}

impl State {
    /// Replaces the mods with the ones the folder holds, unfiltered. Each is joined to the source and the update
    /// known for it, and what is known of a jar that is gone is forgotten.
    pub fn set_mods(&mut self, mods: Vec<ModFile>) {
        let present: HashSet<String> = mods.iter().map(|file| file.file_name.clone()).collect();
        self.sources.retain(|file_name, _| present.contains(file_name));
        self.updates.retain(|file_name, _| present.contains(file_name));
        let libraries = libraries_of(&mods);
        let duplicates = duplicated_ids(&mods);
        self.rows = mods
            .into_iter()
            .map(|file| {
                let library = file.id.as_ref().is_some_and(|id| libraries.contains(id));
                let duplicate = file.id.as_ref().is_some_and(|id| duplicates.contains(id));
                self.joined(file, library, duplicate)
            })
            .collect();
        self.refilter();
    }

    /// Replaces the recorded sources with the ones the database holds for the instance.
    pub fn apply_sources(&mut self, records: Vec<ModSource>) {
        self.sources = records.into_iter().map(|record| (record.file_name.clone(), record)).collect();
        for row in &mut self.rows {
            row.source = self.sources.get(&row.file.file_name).cloned();
        }
    }

    /// Records the source of one mod, as its record was just written.
    pub fn apply_source(&mut self, record: ModSource) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.file.file_name == record.file_name) {
            row.source = Some(record.clone());
        }
        self.sources.insert(record.file_name.clone(), record);
    }

    /// Forgets the source and the update of a mod whose jar is gone or was replaced.
    pub fn forget_source(&mut self, file_name: &str) {
        self.sources.remove(file_name);
        self.updates.remove(file_name);
        if let Some(row) = self.rows.iter_mut().find(|row| row.file.file_name == file_name) {
            row.source = None;
            row.update = None;
        }
    }

    /// Applies the outcome of a check: the sources recorded for jars the platforms named, and the update each checked
    /// mod has. A checked mod with no entry in `updates` has no update.
    pub fn apply_checks(&mut self, identified: Vec<ModSource>, mut updates: HashMap<String, ContentVersion>, checked: &[String]) {
        // A check still in flight when the updates were turned off brings nothing to show.
        if self.updates_disabled {
            updates.clear();
        }
        for record in identified {
            self.sources.insert(record.file_name.clone(), record);
        }
        for file_name in checked {
            match updates.remove(file_name) {
                Some(release) => self.updates.insert(file_name.clone(), release),
                None => self.updates.remove(file_name),
            };
        }
        for row in &mut self.rows {
            row.source = self.sources.get(&row.file.file_name).cloned();
            row.update = self.updates.get(&row.file.file_name).cloned();
        }
    }

    /// Whether an action on the mod `file_name` is in flight.
    pub fn is_busy(&self, file_name: &str) -> bool {
        self.busy.contains(file_name)
    }

    /// Marks a mod's action as in flight, or done.
    pub fn set_busy(&mut self, file_name: &str, busy: bool) {
        if busy {
            self.busy.insert(file_name.to_string());
        } else {
            self.busy.remove(file_name);
        }
    }

    /// The row of the mod `file_name`, if the folder holds it.
    pub fn row(&self, file_name: &str) -> Option<&Row> {
        self.rows.iter().find(|row| row.file.file_name == file_name)
    }

    /// The dialog's list for the mod `file_name`: each mod in the folder that names it as a dependency it uses, with how
    /// it names it. `None` when the folder does not hold the mod.
    pub fn dependents_of(&self, file_name: &str) -> Option<Dependents> {
        let target = self.row(file_name)?;
        let id = target.file.id.as_deref();
        let lines = self
            .rows
            .iter()
            .filter_map(|row| {
                let kind = row
                    .file
                    .dependencies
                    .iter()
                    .filter(|dependency| Some(dependency.id.as_str()) == id)
                    .find_map(|dependency| DependentKind::of(dependency.kind))?;
                Some(DependentLine {
                    name: row.file.name.clone(),
                    kind,
                    enabled: row.file.enabled,
                })
            })
            .collect();
        Some(Dependents {
            name: target.file.name.clone(),
            lines,
        })
    }

    /// The picture of the platform project a linked mod came from, once it has loaded.
    pub fn project_icon(&self, row: &Row) -> Option<&image::Handle> {
        self.project_icons.get(&project_key(row.source.as_ref()?))
    }

    /// The projects of linked mods whose picture is still needed, each listed once. A mod whose jar declares a picture
    /// needs none, and a project asked for before is not asked again.
    pub fn take_icon_requests(&mut self) -> Vec<ModSource> {
        let mut wanted = Vec::new();
        for row in &self.rows {
            let Some(record) = &row.source else {
                continue;
            };
            let key = project_key(record);
            if row.file.icon.is_some() || self.project_icons.contains(&key) || !self.icons_asked.insert(key) {
                continue;
            }
            wanted.push(record.clone());
        }
        wanted
    }

    /// A project's picture arrived. A project with no picture keeps the package glyph.
    pub fn set_project_icon(&mut self, key: String, handle: image::Handle) {
        self.project_icons.insert(key, handle, Instant::now());
    }

    /// Counts the projects' pictures as used while the page is on show, and drops those nobody has used for a while. A dropped
    /// picture is asked for again when it is needed. Returns how many it dropped.
    pub fn sweep_icons(&mut self, now: Instant, current: bool) -> usize {
        if current {
            self.project_icons.touch_all(now);
        }
        let dropped = self.project_icons.sweep(now);
        let count = dropped.len();
        for key in dropped {
            self.icons_asked.remove(&key);
        }
        count
    }

    /// Drops every project's picture, so the tab asks for them again.
    pub fn clear_icons(&mut self) {
        self.project_icons.clear();
        self.icons_asked.clear();
    }

    /// The dialog on top of the tab, when one is open.
    pub fn dialog(&self) -> Option<&Dialog> {
        self.dialog.as_ref()
    }

    /// The dialog on top of the tab, for the root to fill in.
    pub fn dialog_mut(&mut self) -> Option<&mut Dialog> {
        self.dialog.as_mut()
    }

    /// Opens `dialog` on top of the tab, in place of any open one.
    pub fn open_dialog(&mut self, dialog: Dialog) {
        self.dialog = Some(dialog);
    }

    /// Closes the dialog on top of the tab, if one is open.
    pub fn close_dialog(&mut self) {
        self.dialog = None;
    }

    /// Records whether the instance is locked to its modpack. A locked Mods tab adds, updates, switches and removes no mod.
    pub fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
    }

    /// Records whether the instance keeps snapshots, which the snapshot button needs.
    pub fn set_snapshots_enabled(&mut self, enabled: bool) {
        self.snapshots_enabled = enabled;
    }

    /// Records whether the instance's update checks are off. While they are, no check adds an update, so no Update button, update
    /// row or update count shows, and turning them off forgets the updates already shown.
    pub fn set_updates_disabled(&mut self, disabled: bool) {
        self.updates_disabled = disabled;
        if disabled {
            self.updates.clear();
            for row in &mut self.rows {
                row.update = None;
            }
        }
    }

    /// Whether the instance's update checks are off.
    pub fn updates_disabled(&self) -> bool {
        self.updates_disabled
    }

    /// Whether an Update all is running, which holds the snapshot and the other queued changes back.
    pub fn updating_all(&self) -> bool {
        self.updating_all
    }

    /// Every mod the folder holds, in the order the list shows them.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Whether the folder holds any mod.
    pub fn has_mods(&self) -> bool {
        !self.rows.is_empty()
    }

    /// The file name of every mod the folder holds.
    pub fn file_names(&self) -> Vec<String> {
        self.rows.iter().map(|row| row.file.file_name.clone()).collect()
    }

    /// Whether a check of these mods against the platforms is in flight.
    pub fn checking(&self) -> bool {
        self.checking
    }

    /// Records that a check of these mods against the platforms has started, or has ended.
    pub fn set_checking(&mut self, checking: bool) {
        self.checking = checking;
    }

    /// Moves a mod's row to the name its jar took when it was renamed, and to its new switch position. Its recorded
    /// source and its update move with it, so the mod keeps what is known of it.
    pub fn renamed(&mut self, from: &str, to: &str, enabled: bool) {
        self.busy.remove(from);
        if let Some(mut record) = self.sources.remove(from) {
            record.file_name = to.to_string();
            self.sources.insert(to.to_string(), record);
        }
        if let Some(release) = self.updates.remove(from) {
            self.updates.insert(to.to_string(), release);
        }
        if self.hovered.as_deref() == Some(from) {
            self.hovered = Some(to.to_string());
        }
        if let Some(row) = self.rows.iter_mut().find(|row| row.file.file_name == from) {
            row.file.file_name = to.to_string();
            row.file.enabled = enabled;
            row.source = self.sources.get(to).cloned();
            row.update = self.updates.get(to).cloned();
        }
        // The Disabled chip reads the switch, so a mod switched while it is on joins or leaves the list now.
        self.refilter();
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Query(query) => {
                self.filter.query = query;
                self.filter_changed()
            }
            Message::Updates(updates_only) => {
                self.filter.updates_only = updates_only;
                self.filter_changed()
            }
            Message::Disabled(disabled_only) => {
                self.filter.disabled_only = disabled_only;
                self.filter_changed()
            }
            Message::Duplicates(duplicates_only) => {
                self.filter.duplicates_only = duplicates_only;
                self.filter_changed()
            }
            // The root renames the jar, and the row follows once the rename lands.
            Message::Toggle { .. } => Task::none(),
            Message::Hover { file_name, hovered } => {
                if hovered {
                    self.hovered = Some(file_name);
                } else if self.hovered.as_deref() == Some(file_name.as_str()) {
                    self.hovered = None;
                }
                Task::none()
            }
            Message::Scrolled(offset) => {
                self.scroll_y = offset.max(0.0);
                self.grade_open = None;
                Task::none()
            }
            // The root answers these: a press opens a mod's page or its search, a menu row runs an action, Update all
            // installs the newer releases, and Add opens Discover.
            Message::Add
            | Message::UpdateAll
            | Message::Snapshot
            | Message::Open(_)
            | Message::Creator(_)
            | Message::Menu { .. }
            | Message::GradeOpen(_) => Task::none(),
            Message::GradeToggle(file_name) => {
                self.grade_open = (self.grade_open.as_deref() != Some(file_name.as_str())).then_some(file_name);
                Task::none()
            }
            Message::GradeDismiss => {
                self.grade_open = None;
                Task::none()
            }
            Message::Dialog(message) => {
                match message {
                    DialogMessage::Close => self.dialog = None,
                    other => {
                        if let Some(dialog) = self.dialog.as_mut() {
                            dialog.local(&other);
                        }
                    }
                }
                Task::none()
            }
        }
    }

    /// The row for `file`, joined to what is known of it. `library` says whether another mod in the folder depends on it,
    /// and `duplicate` whether another jar in the folder declares its id.
    fn joined(&self, file: ModFile, library: bool, duplicate: bool) -> Row {
        Row {
            source: self.sources.get(&file.file_name).cloned(),
            update: self.updates.get(&file.file_name).cloned(),
            file,
            library,
            duplicate,
        }
    }

    /// Applies a change of the filter: the list is filtered again, and scrolled back to its top.
    fn filter_changed(&mut self) -> Task<Message> {
        self.refilter();
        self.scroll_y = 0.0;
        operation::scroll_to(Id::new(list::SCROLL_ID), AbsoluteOffset { x: None, y: Some(0.0) })
    }

    fn refilter(&mut self) {
        let visible = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| self.filter.matches(row))
            .map(|(index, _)| index)
            .collect();
        self.visible = visible;
    }

    /// How many mods have a newer release the platforms know of.
    fn update_count(&self) -> usize {
        self.rows.iter().filter(|row| row.update.is_some()).count()
    }

    /// How many mods are switched off.
    fn disabled_count(&self) -> usize {
        self.rows.iter().filter(|row| !row.file.enabled).count()
    }

    /// How many mods share a mod id with another jar in the folder.
    fn duplicate_count(&self) -> usize {
        self.rows.iter().filter(|row| row.duplicate).count()
    }

    /// The file names of the mods Update all installs, in list order: each one with a newer release, a recorded source to
    /// take it from, and no action already in flight.
    pub fn updatable(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter(|row| row.update.is_some() && row.source.is_some() && !self.busy.contains(&row.file.file_name))
            .map(|row| row.file.file_name.clone())
            .collect()
    }

    /// Each mod's file name and recorded source, which the root asks Modgrade about.
    pub fn grade_subjects(&self) -> Vec<(String, Option<ModSource>)> {
        self.rows.iter().map(|row| (row.file.file_name.clone(), row.source.clone())).collect()
    }

    /// Takes what Modgrade said of the mods, by file name, in place of what it said before.
    pub fn set_grades(&mut self, grades: HashMap<String, Grade>) {
        if self.grade_open.as_ref().is_some_and(|open| !grades.contains_key(open)) {
            self.grade_open = None;
        }
        self.grades = grades;
    }

    /// Each mod's display name, by the key its activity is kept under.
    pub fn mod_names(&self) -> HashMap<String, String> {
        self.rows
            .iter()
            .map(|row| {
                let key = crate::app::activity::resolve::key_of(&row.file.file_name, row.file.id.as_deref());
                (key, row.file.name.clone())
            })
            .collect()
    }

    /// Takes what each mod did in the monitored runs, by mod key.
    pub fn set_activity(&mut self, activity: HashMap<String, ModActivity>) {
        self.activity = activity;
    }

    /// What the mod in `file` did in the monitored runs, when its log holds anything.
    pub fn activity_of(&self, file: &ModFile) -> Option<ModActivity> {
        self.activity
            .get(&crate::app::activity::resolve::key_of(&file.file_name, file.id.as_deref()))
            .copied()
    }

    /// What Modgrade said of the mod `file_name`, when it said anything.
    pub fn grade(&self, file_name: &str) -> Option<&Grade> {
        self.grades.get(file_name)
    }

    /// Records whether the updates Update all started are still running.
    pub fn set_updating_all(&mut self, updating: bool) {
        self.updating_all = updating;
    }

    /// The tab: the filter bar, which stays at the top while the list scrolls beneath it, then the list. The list's
    /// height is the room the tab leaves for it, which the list needs to know to build the rows on screen.
    pub fn view(&self, takes_mods: bool) -> Element<'_, Message> {
        let toolbar = container(self.toolbar(takes_mods))
            .width(Fill)
            .padding(Padding::new(0.0).left(GUTTER).right(GUTTER));
        let list = responsive(move |size| self.list_area(size.height));
        column![toolbar, list].spacing(16).width(Fill).height(Fill).into()
    }

    /// The dialog on top of the tab, when one is open. The root stacks it above the window, as it stacks the viewer.
    pub fn dialog_view(&self) -> Option<Element<'_, Message>> {
        self.dialog.as_ref().map(|dialog| dialog.view().map(Message::Dialog))
    }

    /// The list in its scroll. The list builds the rows its height and offset reveal, and the scroll reports its offset.
    fn list_area(&self, height: f32) -> Element<'_, Message> {
        let content: Element<'_, Message> = if self.visible.is_empty() {
            let message = if self.rows.is_empty() {
                lang::t("instance.mods.empty")
            } else {
                lang::t("instance.mods.no_match")
            };
            panel(Text::new(message).size(12).font(fonts::Inter::REGULAR).color(color::text_muted()))
        } else {
            list::view(self, height)
        };
        // The list keeps 40px clear below it, as the page does, so its last row scrolls clear of the bottom edge.
        let padded = container(content)
            .width(Fill)
            .padding(Padding::new(0.0).left(GUTTER).right(GUTTER).bottom(40.0));
        scrollbar::scroll(padded)
            .id(list::SCROLL_ID)
            .on_scroll(|viewport| Message::Scrolled(viewport.absolute_offset().y))
            .width(Fill)
            .height(Fill)
            .into()
    }
}

#[cfg(test)]
#[path = "../../../../../tests/app/pages/instance/mods/mod.rs"]
mod tests;
