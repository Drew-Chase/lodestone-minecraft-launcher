//! The resource page's side effects: its details, releases, pictures and bundled projects, and the actions it asks
//! for. The page decides what it needs. This module turns those requests into tasks, and sends the answers back as
//! messages. An action runs through the Discover page's own methods, so a project's state is the same on both pages.

use iced::Task;

use super::creators::Target;
use super::discover::{bundled_of, details_of, versions_of};
use super::instances::open_source;
use super::pages::Page;
use super::pages::discover::{Effect as DiscoverEffect, InstanceChoice, Project, ProjectStatus, load_icon, load_image};
use super::pages::instance::Tab;
use super::pages::resource::{Action, Effect, Listing, Message};
use super::{LodestoneAppMessage, LodestoneLauncher, lang};

impl LodestoneLauncher {
    /// Opens a project's resource page. The card's data shows at once, and the details and releases are asked for. `origin`
    /// is the instance whose Mods tab opened the page, when one did, and its back step returns there.
    pub(super) fn open_resource(&mut self, listing: Listing, origin: Option<InstanceChoice>) -> Task<LodestoneAppMessage> {
        let visit = self.start_visit(Target::Resource {
            listing: Box::new(listing.clone()),
            origin: origin.clone(),
        });
        let shown = self.show_resource(visit, listing, origin);
        Task::batch([self.navigate(Page::Resource(visit)), shown])
    }

    /// Brings the resource page of `visit` back on screen, as it was left when it still holds that project.
    pub(super) fn reshow_resource(&mut self, visit: u64) -> Task<LodestoneAppMessage> {
        if self.resource.visit() == visit {
            return self.resource_pictures();
        }
        match self.visits.target(visit).cloned() {
            Some(Target::Resource { listing, origin }) => self.show_resource(visit, *listing, origin),
            _ => Task::none(),
        }
    }

    /// Puts a project on the page for `visit`, and asks for its details and releases.
    fn show_resource(&mut self, visit: u64, listing: Listing, origin: Option<InstanceChoice>) -> Task<LodestoneAppMessage> {
        let source = listing.source;
        let content = listing.content;
        let project_id = listing.project_id.clone();
        let effects = self.resource.show(visit, listing, origin);
        let generation = self.resource.generation();
        let details_id = project_id.clone();
        let details = Task::perform(async move { details_of(source, content, &details_id).await }, move |result| {
            LodestoneAppMessage::Resource(Message::Details {
                generation,
                result: result.map(Box::new),
            })
        });
        let releases = Task::perform(async move { versions_of(source, content, &project_id).await }, move |result| {
            LodestoneAppMessage::Resource(Message::Versions { generation, result })
        });
        let mut tasks = vec![details, releases];
        tasks.extend(effects.into_iter().map(|effect| self.resource_effect(effect)));
        Task::batch(tasks)
    }

    /// Opens a resource page from an instance's Mods tab, on that instance. The Discover page takes the instance as its
    /// target, as its Add button does, so the page's instance selector and the actions of its releases read the instance.
    /// The mods the launcher knows came from a platform are read again, so the page shows what the instance holds now.
    pub(super) fn open_resource_from_instance(&mut self, listing: Listing, instance: InstanceChoice) -> Task<LodestoneAppMessage> {
        self.sync_discover_instances();
        self.discover.prepare_mods(instance.clone());
        let sources = self.load_mod_sources();
        Task::batch([self.open_resource(listing, Some(instance)), sources])
    }

    /// Routes one message of the resource page: the page updates, and its effects run.
    pub(super) fn resource_message(&mut self, message: Message) -> Task<LodestoneAppMessage> {
        let effects = self.resource.update(message);
        Task::batch(effects.into_iter().map(|effect| self.resource_effect(effect)))
    }

    /// The status of the project the page shows, as the Discover page knows it.
    pub(super) fn resource_status(&self) -> Option<ProjectStatus> {
        let listing = self.resource.listing()?;
        Some(self.discover.status_of(listing.source, listing.content, &listing.project_id))
    }

    /// Asks again for the pictures the resource page shows, when it comes back on screen. Those the sweep dropped while the page
    /// was away are asked for, and those still held are not.
    pub(super) fn resource_pictures(&mut self) -> Task<LodestoneAppMessage> {
        let effects = self.resource.reshown();
        Task::batch(effects.into_iter().map(|effect| self.resource_effect(effect)))
    }

    /// Carries out one effect of the resource page.
    fn resource_effect(&mut self, effect: Effect) -> Task<LodestoneAppMessage> {
        match effect {
            Effect::Pictures(urls) => Task::batch(urls.into_iter().map(|url| {
                let answer = url.clone();
                Task::perform(load_image(url), move |handle| {
                    LodestoneAppMessage::Resource(Message::Picture { url: answer, handle })
                })
            })),
            Effect::Icons(icons) => Task::batch(icons.into_iter().map(|(url, px)| {
                let answer = url.clone();
                Task::perform(load_icon(url, px), move |handle| {
                    LodestoneAppMessage::Resource(Message::IconLoaded {
                        url: answer.clone(),
                        px,
                        handle,
                    })
                })
            })),
            Effect::Contents { generation, version } => {
                let version_id = version.id.clone();
                Task::perform(async move { bundled_of(&version).await }, move |result| {
                    LodestoneAppMessage::Resource(Message::Contents {
                        generation,
                        version_id,
                        result,
                    })
                })
            }
            Effect::Back => self.back_from_resource(),
            Effect::Act(action) => self.resource_action(action),
            Effect::Open(url) => open_source(url),
            Effect::OpenCreator(creator) => self.open_creator(creator),
        }
    }

    /// Returns from the resource page to the page it was opened from: a creator's page, the instance whose Mods tab opened it, or
    /// Discover.
    fn back_from_resource(&mut self) -> Task<LodestoneAppMessage> {
        if matches!(self.router.back_page(), Some(Page::Creator(_) | Page::Resource(_))) {
            return self.leave_visit(Page::Discover);
        }
        match self.resource.origin().map(|origin| origin.id.clone()) {
            Some(id) => self.back_to_instance(&id),
            None => self.back_to_discover(),
        }
    }

    /// Returns to the instance a resource page was opened from. The instance is shown as it was left when it is the page
    /// before, and is otherwise opened on its Content tab, where the Mods tab is. An instance that is gone returns to the
    /// Library.
    fn back_to_instance(&mut self, id: &str) -> Task<LodestoneAppMessage> {
        let shown = self.instance_page.instance().is_some_and(|instance| instance.id == id);
        if shown && self.router.back_page() == Some(Page::Instance) {
            self.router.go_back();
            return Task::batch([self.rescan_on_return(), self.reshow_pictures()]);
        }
        if self.library.instance(id).is_none() {
            return self.navigate(Page::Library);
        }
        self.open_instance_page(id, Tab::Content)
    }

    /// Returns from the resource page to Discover. When Discover is the page before it, the back step is taken, so Discover
    /// shows as it was left; otherwise Discover is opened.
    fn back_to_discover(&mut self) -> Task<LodestoneAppMessage> {
        if self.router.back_page() == Some(Page::Discover) {
            self.router.go_back();
            return Task::batch([self.rescan_on_return(), self.reshow_pictures()]);
        }
        self.navigate(Page::Discover)
    }

    /// Carries out an action the page asked for on the project it shows, through the Discover page's methods.
    fn resource_action(&mut self, action: Action) -> Task<LodestoneAppMessage> {
        let Some(listing) = self.resource.listing().cloned() else {
            return Task::none();
        };
        // The platform's name, once the details have loaded. A record keeps the name the action gives it.
        let name = self.resource.name().unwrap_or(listing.name.as_str()).to_string();
        // The picture the page shows, which the details supply when the card or the Mods tab gave none.
        let icon_url = self.resource.icon_url().map(str::to_owned);
        let web_url = self.resource.web_url().map(str::to_owned);
        let project = |version_id: Option<String>| Project {
            source: listing.source,
            content: listing.content,
            project_id: listing.project_id.clone(),
            name: name.clone(),
            web_url: web_url.clone(),
            icon_url: icon_url.clone(),
            game_versions: Vec::new(),
            version_id,
        };
        let effects: Vec<DiscoverEffect> = match action {
            Action::Download(version) => self.discover.download(project(version)),
            Action::Install(version) => self.discover.install(project(version)),
            Action::Add(version) => self.discover.add_mod(project(version)),
            Action::Replace(version) => {
                // A game may have the jar open, so the swap is refused while one runs on the instance, as the Mods tab's switch is.
                let target = self.discover.status_of(listing.source, listing.content, &listing.project_id).target;
                if target.is_some_and(|target| self.games.is_active(&target.id)) {
                    vec![DiscoverEffect::Notify(lang::t("instance.mods.running").to_string())]
                } else {
                    self.discover.replace_mod(project(Some(version)))
                }
            }
            Action::OpenInstance(id) => vec![DiscoverEffect::OpenInstance(id)],
            Action::PickInstance(index) => self.discover.select_instance(index),
            Action::Place(version) => self.discover.place_with(project(version)),
            Action::PickWorld(index) => self.discover.select_world(index),
            Action::OpenWeb => web_url.clone().map(DiscoverEffect::Open).into_iter().collect(),
        };
        Task::batch(effects.into_iter().map(|effect| self.discover_effect(effect)))
    }
}
