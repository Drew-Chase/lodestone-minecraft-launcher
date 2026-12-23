//! Finds a creator's projects on every platform. A creator is opened from one project, on one platform. That platform's account is
//! read first, and the other platforms are then searched for an account of the same name. The page (`pages/creator`) shows what was
//! found, and says for each account whether a shared project confirms it or only the name matches.

use std::collections::HashMap;

use iced::Task;
use iced::widget::scrollable::AbsoluteOffset;
use iced::widget::{Id, operation};
use lodestone_platforms::{ContentDetails, ContentType, Creator, CreatorKind, CreatorProfile, SearchResult};

use super::discover::{FTB, MODRINTH, curseforge, details_of};
use super::instances::open_source;
use super::pages::Page;
use super::pages::creator::{CONTENT_ID, Effect, Message};
use super::pages::discover::{InstanceChoice, Source};
use super::pages::resource::Listing;
use super::{LodestoneAppMessage, LodestoneLauncher};

/// The names FTB's own team goes by elsewhere. FTB credits every pack to "FTB Team", and its CurseForge account is "FTB".
const FTB_NAMES: [&str; 4] = ["ftb", "ftbteam", "feedthebeast", "teamftb"];

/// The creator a page is opened for: whom, on which platform, and the project they were named on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatorRef {
    /// The platform the creator was pressed on.
    pub source: Source,
    /// The name that was pressed.
    pub name: String,
    /// The creator's id on that platform, when what was pressed knew it.
    pub id: Option<String>,
    /// Whether the id is a person's or an organization's.
    pub kind: CreatorKind,
    /// The project that named the creator. Their account is found through it when there is no id.
    pub project: (ContentType, String),
}

impl CreatorRef {
    /// The author a project's card or page names. `None` when the project names no author, or its platform publishes none.
    pub fn of(listing: &Listing) -> Option<Self> {
        let name = listing.author.clone().filter(|name| !name.trim().is_empty())?;
        (listing.source != Source::AtLauncher).then(|| Self {
            source: listing.source,
            name,
            id: None,
            kind: CreatorKind::User,
            project: (listing.content, listing.project_id.clone()),
        })
    }

    /// One of the creators the details of `listing` name.
    pub fn member(listing: &Listing, creator: &Creator) -> Self {
        Self {
            source: listing.source,
            name: creator.name.clone(),
            id: creator.id.clone(),
            kind: creator.kind,
            project: (listing.content, listing.project_id.clone()),
        }
    }
}

/// `name` without what people write differently from one site to the next: its case, spaces and punctuation. FTB's own names are one.
pub fn plain_name(name: &str) -> String {
    let plain: String = name
        .chars()
        .filter(|letter| letter.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    if FTB_NAMES.contains(&plain.as_str()) {
        "ftbteam".to_string()
    } else {
        plain
    }
}

/// Whether two names are the same name once written plainly. A name with no letters or digits is the same as no other.
fn same_name(left: &str, right: &str) -> bool {
    let left = plain_name(left);
    !left.is_empty() && left == plain_name(right)
}

/// Whether an account goes by one of `names`, as its shown name or the name in its address.
fn goes_by(profile: &CreatorProfile, names: &[String]) -> bool {
    let own = [Some(profile.name.as_str()), profile.handle.as_deref()];
    own.into_iter().flatten().any(|own| names.iter().any(|name| same_name(own, name)))
}

/// What makes a project on one platform the same as one on another: its plain name, and what it is.
pub fn project_key(project: &SearchResult) -> (String, ContentType) {
    (plain_name(&project.name), project.content_type)
}

/// Whether both accounts publish a project of the same name and type, which says that they are one creator's.
pub fn share_a_project(left: &CreatorProfile, right: &CreatorProfile) -> bool {
    left.projects.iter().any(|project| {
        let key = project_key(project);
        !key.0.is_empty() && right.projects.iter().any(|other| project_key(other) == key)
    })
}

/// The creator among those a project names who goes by `name`, or else the first, whom the platform names as the author. A mod's jar
/// writes its author by hand, so the name there often matches nobody.
fn named_among<'a>(creators: &'a [Creator], name: &str) -> Option<&'a Creator> {
    creators
        .iter()
        .find(|creator| same_name(&creator.name, name) || creator.handle.as_deref().is_some_and(|handle| same_name(handle, name)))
        .or_else(|| creators.first())
}

/// The account of a creator on a platform that lists no creators, with the one project they were opened from.
fn single_project(details: ContentDetails, name: &str) -> CreatorProfile {
    let name = details.author.clone().unwrap_or_else(|| name.to_string());
    CreatorProfile {
        id: None,
        handle: None,
        kind: CreatorKind::User,
        avatar_url: None,
        bio: None,
        web_url: None,
        projects: vec![SearchResult {
            id: details.id,
            slug: details.slug,
            name: details.name,
            author: Some(name.clone()),
            description: details.summary,
            downloads: details.downloads,
            icon_url: details.icon_url,
            banner_url: None,
            web_url: details.web_url,
            updated: details.info.updated,
            content_type: details.content_type,
        }],
        name,
    }
}

/// The account the creator was opened on. `None` when the platform no longer has it.
async fn own_account(creator: CreatorRef) -> Result<Option<CreatorProfile>, String> {
    let CreatorRef {
        source,
        mut name,
        mut id,
        mut kind,
        project: (content, project),
    } = creator;
    if source == Source::Technic {
        return Ok(Some(single_project(details_of(source, content, &project).await?, &name)));
    }
    if id.is_none() {
        let details = details_of(source, content, &project).await?;
        if let Some(found) = named_among(&details.info.creators, &name) {
            (name, id, kind) = (found.name.clone(), found.id.clone(), found.kind);
        }
    }
    match (source, id) {
        (Source::Modrinth, Some(id)) => MODRINTH.creator(&id, kind).await.map_err(|error| error.to_string()),
        (Source::CurseForge, Some(id)) => curseforge()?.creator(&id).await.map_err(|error| error.to_string()),
        (source, _) => account_named(source, &[name]).await,
    }
}

/// The account on `source` that goes by one of `names`. `None` when there is none, or the platform cannot be searched for one.
async fn account_named(source: Source, names: &[String]) -> Result<Option<CreatorProfile>, String> {
    match source {
        Source::Modrinth => {
            for address in addresses(names) {
                for kind in [CreatorKind::User, CreatorKind::Organization] {
                    let found = MODRINTH.creator(&address, kind).await.map_err(|error| error.to_string())?;
                    if let Some(found) = found.filter(|found| goes_by(found, names)) {
                        return Ok(Some(found));
                    }
                }
            }
            Ok(None)
        }
        Source::CurseForge => {
            let platform = curseforge()?;
            for name in names {
                let found = platform.creator_named(name).await.map_err(|error| error.to_string())?;
                if found.is_some() {
                    return Ok(found);
                }
            }
            Ok(None)
        }
        // Every pack FTB lists is its own team's, so nobody else is worth reading the whole list for.
        Source::Ftb if names.iter().any(|name| same_name(name, "FTB Team")) => FTB.creator_named("FTB Team").await.map_err(|error| error.to_string()),
        Source::Ftb | Source::Technic | Source::AtLauncher => Ok(None),
    }
}

/// The addresses an account of one of `names` could have on Modrinth: the name without its spaces, and with hyphens for them.
fn addresses(names: &[String]) -> Vec<String> {
    let mut addresses: Vec<String> = Vec::new();
    for name in names {
        let words: Vec<&str> = name.split_whitespace().collect();
        for address in [words.concat(), words.join("-")] {
            if !address.is_empty() && !addresses.iter().any(|known| known.eq_ignore_ascii_case(&address)) {
                addresses.push(address);
            }
        }
    }
    addresses
}

/// The names to search the other platforms for: the one shown, and the one in the address when that is another. FTB's team is searched
/// for by the name of its accounts elsewhere.
pub fn search_names(shown: &str, handle: Option<&str>) -> Vec<String> {
    let mut names = vec![shown.to_string()];
    if let Some(handle) = handle.filter(|handle| !handle.eq_ignore_ascii_case(shown)) {
        names.push(handle.to_string());
    }
    if same_name(shown, "FTB Team") && !names.iter().any(|name| name == "FTB") {
        names.push("FTB".to_string());
    }
    names
}

/// What one visit to a resource page or a creator page shows. The page holds one project or creator at a time, so stepping back to an
/// older visit opens its target again.
#[derive(Debug, Clone)]
pub enum Target {
    Resource { listing: Box<Listing>, origin: Option<InstanceChoice> },
    Creator(CreatorRef),
}

/// The visits in the history, by the number their [`Page`] carries.
#[derive(Debug, Default)]
pub struct Visits {
    last: u64,
    targets: HashMap<u64, Target>,
}

impl Visits {
    /// Starts a visit to `target`, and forgets the visits `kept` says the history no longer holds.
    pub fn start(&mut self, target: Target, kept: impl Fn(u64) -> bool) -> u64 {
        self.targets.retain(|visit, _| kept(*visit));
        self.last += 1;
        self.targets.insert(self.last, target);
        self.last
    }

    /// What the visit shows.
    pub fn target(&self, visit: u64) -> Option<&Target> {
        self.targets.get(&visit)
    }
}

impl LodestoneLauncher {
    /// Starts a visit to `target` in the history the page is about to join.
    pub(super) fn start_visit(&mut self, target: Target) -> u64 {
        let router = &self.router;
        self.visits.start(target, |visit| router.holds_visit(visit))
    }

    /// The name of the creator or project on the page a back step returns to, when it is one of theirs.
    pub(super) fn visit_before(&self) -> Option<&str> {
        let Some(Page::Resource(visit) | Page::Creator(visit)) = self.router.back_page() else {
            return None;
        };
        self.visits.target(visit).map(|target| match target {
            Target::Resource { listing, .. } => listing.name.as_str(),
            // The page's own name for the creator, once it is known, as its header shows it.
            Target::Creator(_) if self.creator.visit() == visit => self.creator.name(),
            Target::Creator(creator) => creator.name.as_str(),
        })
    }

    /// Opens a creator's page.
    pub(super) fn open_creator(&mut self, creator: CreatorRef) -> Task<LodestoneAppMessage> {
        let visit = self.start_visit(Target::Creator(creator.clone()));
        let shown = self.show_creator(visit, creator);
        Task::batch([self.navigate(Page::Creator(visit)), shown])
    }

    /// Puts `creator` on the page for `visit`, and looks up their account.
    fn show_creator(&mut self, visit: u64, creator: CreatorRef) -> Task<LodestoneAppMessage> {
        let effects = self.creator.show(visit, creator);
        self.creator_effects(effects)
    }

    /// Brings the creator page of `visit` back on screen, as it was left when it still holds that creator.
    pub(super) fn reshow_creator(&mut self, visit: u64) -> Task<LodestoneAppMessage> {
        if self.creator.visit() == visit {
            let offset = AbsoluteOffset {
                x: None,
                y: Some(self.creator.scroll_y()),
            };
            return Task::batch([operation::scroll_to(Id::new(CONTENT_ID), offset), self.creator_pictures()]);
        }
        match self.visits.target(visit).cloned() {
            Some(Target::Creator(creator)) => self.show_creator(visit, creator),
            _ => Task::none(),
        }
    }

    /// Routes one message of the creator page: the page updates, its effects run, and the pictures its screen now needs are asked for.
    pub(super) fn creator_message(&mut self, message: Message) -> Task<LodestoneAppMessage> {
        let effects = self.creator.update(message);
        let effects = self.creator_effects(effects);
        Task::batch([effects, self.creator_pictures()])
    }

    fn creator_effects(&mut self, effects: Vec<Effect>) -> Task<LodestoneAppMessage> {
        Task::batch(effects.into_iter().map(|effect| match effect {
            Effect::FindOwn { visit, creator } => {
                let source = creator.source;
                Task::perform(own_account(creator), move |result| {
                    LodestoneAppMessage::Creator(Message::Found { visit, source, result })
                })
            }
            Effect::FindNamed { visit, source, names } => Task::perform(async move { account_named(source, &names).await }, move |result| {
                LodestoneAppMessage::Creator(Message::Found { visit, source, result })
            }),
            Effect::OpenResource(listing) => self.open_resource(*listing, None),
            Effect::OpenWeb(url) => open_source(url),
            Effect::Back => self.leave_visit(Page::Discover),
        }))
    }

    /// Loads the pictures the creator page's screen needs, while it is the page on show.
    fn creator_pictures(&mut self) -> Task<LodestoneAppMessage> {
        if !matches!(self.router.current(), Page::Creator(_)) {
            return Task::none();
        }
        let wanted = self.creator.wanted(self.window_size);
        Self::load_pictures(wanted, |asset, handle| {
            LodestoneAppMessage::Creator(Message::PictureReady { asset, handle })
        })
    }

    /// Steps back from a resource or creator page to the page before it, or opens `otherwise` when there is none.
    pub(super) fn leave_visit(&mut self, otherwise: Page) -> Task<LodestoneAppMessage> {
        if self.step_history(false) {
            return Task::batch([self.rescan_on_return(), self.reshow_pictures()]);
        }
        self.navigate(otherwise)
    }
}

#[cfg(test)]
#[path = "../../tests/app/creators.rs"]
mod tests;
