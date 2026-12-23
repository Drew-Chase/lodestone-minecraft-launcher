//! The creator page: one creator's projects from every platform they publish on. The account the page was opened on shows first, and
//! the accounts of the same name on the other platforms join it as they are found. A project that two of the accounts publish is one
//! card with both platforms' chips.

mod header;
mod view;

use std::collections::HashSet;
use std::time::Instant;

use iced::Size;
use iced::widget::image::Handle;
use lodestone_platforms::{ContentType, CreatorProfile, SearchResult};

use crate::app::components::page::content_width;
use crate::app::creators::{CreatorRef, project_key, search_names, share_a_project};
use crate::app::lang;
use crate::app::pages::discover::card::TITLE_ICON_SIZE;
use crate::app::pages::discover::window::{self, Rows, Shape};
use crate::app::pages::discover::{Asset, DiscoverView, Loads, Source, TABS};
use crate::app::pages::resource::Listing;
use crate::app::scale;

/// The id of the page's scroll, which the root moves back to where the page was left.
pub const CONTENT_ID: &str = "creator-content";

/// The side of the creator's picture in the header.
const AVATAR_SIZE: f32 = 96.0;

/// How the projects are ordered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sort {
    /// The most downloaded first.
    #[default]
    Downloads,
    /// The newest update first.
    Updated,
    /// By name.
    Name,
}

impl Sort {
    const ALL: [Sort; 3] = [Sort::Downloads, Sort::Updated, Sort::Name];

    fn label(self) -> &'static str {
        match self {
            Sort::Downloads => lang::t("creator.sort.downloads"),
            Sort::Updated => lang::t("creator.sort.updated"),
            Sort::Name => lang::t("creator.sort.name"),
        }
    }
}

/// Where the look-up of a creator's account on one platform stands.
#[derive(Debug, Clone, PartialEq)]
enum Account {
    Loading,
    Found(Box<CreatorProfile>),
    /// The platform has no such account.
    Missing,
    Failed(String),
}

/// How sure it is that an account is the creator's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Relation {
    /// The account the page was opened on.
    Own,
    /// It publishes a project that an account already known to be the creator's publishes too.
    Confirmed,
    /// Only the name is the same, so it can be another person.
    SameName,
}

/// One project of the creator, on every platform that has it.
#[derive(Debug, Clone)]
struct Item {
    /// What the card shows: the first platform's project, with the downloads of all of them added up.
    shown: SearchResult,
    /// The project on each platform, the one a press opens first.
    on: Vec<(Source, SearchResult)>,
}

impl Item {
    /// What names the card among the page's cards.
    fn key(&self) -> (Source, &str) {
        (self.on[0].0, self.on[0].1.id.as_str())
    }
}

/// Messages the creator page handles.
#[derive(Debug, Clone)]
pub enum Message {
    /// The look-up on `source` for the page of `visit` ended.
    Found {
        visit: u64,
        source: Source,
        result: Result<Option<CreatorProfile>, String>,
    },
    /// Try again was pressed beside a platform that failed.
    Retry(Source),
    /// A platform's chip was pressed: its projects are hidden, or shown again.
    Toggle(Source),
    /// A content filter was picked. `None` is every type.
    Content(Option<ContentType>),
    /// The filter text changed.
    Query(String),
    /// A sort was picked, by its index in [`Sort::ALL`].
    SortSelected(usize),
    /// The pointer entered (`hovered`) or left a card.
    Hover { source: Source, id: String, hovered: bool },
    /// A card was pressed: its project opens.
    Open { source: Source, id: String },
    /// The link to the creator's page on a platform was pressed.
    OpenWeb(String),
    /// The page scrolled to this offset.
    Scrolled(f32),
    /// The part above the cards was laid out at this size.
    HeaderSized(Size),
    /// A picture finished loading, or could not be had (`None`).
    PictureReady { asset: Asset, handle: Option<Handle> },
    /// The back control was pressed.
    Back,
}

/// What the root does for the page after an update.
#[derive(Debug, Clone)]
pub enum Effect {
    /// Look up the account the page was opened on.
    FindOwn { visit: u64, creator: CreatorRef },
    /// Look for an account of one of these names on `source`.
    FindNamed { visit: u64, source: Source, names: Vec<String> },
    /// Open a project's page.
    OpenResource(Box<Listing>),
    /// Open an address in the browser.
    OpenWeb(String),
    /// Return to the page before.
    Back,
}

/// The creator page's state.
#[derive(Default)]
pub struct CreatorPage {
    /// The number of the visit on show. An answer for another visit is dropped.
    visit: u64,
    creator: Option<CreatorRef>,
    /// The look-ups, in the order the header shows them: the platform the page was opened on first.
    accounts: Vec<(Source, Account)>,
    /// Every project found.
    items: Vec<Item>,
    /// The projects the filters let through, in order, by their index in `items`.
    listed: Vec<usize>,
    /// The platforms whose projects are hidden.
    hidden: HashSet<Source>,
    content: Option<ContentType>,
    query: String,
    sort: Sort,
    hovered: Option<(Source, String)>,
    scroll_y: f32,
    /// The size of the part above the cards, as it was last laid out. The cards start below it.
    header: Size,
    loads: Loads,
}

impl CreatorPage {
    /// Shows `creator`, forgetting the one before.
    pub fn show(&mut self, visit: u64, creator: CreatorRef) -> Vec<Effect> {
        *self = Self {
            visit,
            accounts: vec![(creator.source, Account::Loading)],
            creator: Some(creator.clone()),
            ..Self::default()
        };
        vec![Effect::FindOwn { visit, creator }]
    }

    /// The visit on show.
    pub fn visit(&self) -> u64 {
        self.visit
    }

    /// The creator's name: as their account gives it once that is known, and as the link named them until then.
    pub fn name(&self) -> &str {
        let Some(creator) = &self.creator else {
            return "";
        };
        self.profile(creator.source).map_or(creator.name.as_str(), |own| own.name.as_str())
    }

    /// How far the page has scrolled.
    pub fn scroll_y(&self) -> f32 {
        self.scroll_y
    }

    /// Carries out one message, and returns what the root does for it.
    pub fn update(&mut self, message: Message) -> Vec<Effect> {
        match message {
            Message::Found { visit, source, result } if visit == self.visit => return self.found(source, result),
            Message::Found { .. } => {}
            Message::Retry(source) => return self.retry(source),
            Message::Toggle(source) => {
                if !self.hidden.remove(&source) {
                    self.hidden.insert(source);
                }
                self.rebuild();
            }
            Message::Content(content) => {
                self.content = content;
                self.list();
            }
            Message::Query(query) => {
                self.query = query;
                self.list();
            }
            Message::SortSelected(index) => {
                self.sort = Sort::ALL.get(index).copied().unwrap_or_default();
                self.list();
            }
            Message::Hover { source, id, hovered } => {
                let card = (source, id);
                if hovered {
                    self.hovered = Some(card);
                } else if self.hovered.as_ref() == Some(&card) {
                    self.hovered = None;
                }
            }
            Message::Open { source, id } => {
                let project = self
                    .items
                    .iter()
                    .flat_map(|item| &item.on)
                    .find(|(on, project)| *on == source && project.id == id);
                return project
                    .map(|(source, project)| Effect::OpenResource(Box::new(listing(*source, project))))
                    .into_iter()
                    .collect();
            }
            Message::OpenWeb(url) => return vec![Effect::OpenWeb(url)],
            Message::Scrolled(offset) => self.scroll_y = offset,
            Message::HeaderSized(size) => self.header = size,
            Message::PictureReady { asset, handle } => self.loads.ready(asset, handle),
            Message::Back => return vec![Effect::Back],
        }
        Vec::new()
    }

    /// Records an answer. The first one, for the account the page was opened on, starts the search of the other platforms. That search
    /// runs when the account could not be read too, by the name that was pressed.
    fn found(&mut self, source: Source, result: Result<Option<CreatorProfile>, String>) -> Vec<Effect> {
        let account = match result {
            Ok(Some(profile)) => Account::Found(Box::new(profile)),
            Ok(None) => Account::Missing,
            Err(error) => Account::Failed(error),
        };
        self.set(source, account);
        let own = self.creator.as_ref().is_some_and(|creator| creator.source == source);
        let mut effects = Vec::new();
        if own && self.accounts.len() == 1 {
            for other in [Source::Modrinth, Source::CurseForge, Source::Ftb] {
                if other != source {
                    self.accounts.push((other, Account::Loading));
                    effects.extend(self.find_named(other));
                }
            }
        }
        self.rebuild();
        effects
    }

    /// Looks a failed platform up again.
    fn retry(&mut self, source: Source) -> Vec<Effect> {
        let Some(creator) = self.creator.clone() else {
            return Vec::new();
        };
        self.set(source, Account::Loading);
        if creator.source == source {
            return vec![Effect::FindOwn { visit: self.visit, creator }];
        }
        self.find_named(source).into_iter().collect()
    }

    /// The search of `source` for the names the creator goes by.
    fn find_named(&self, source: Source) -> Option<Effect> {
        let creator = self.creator.as_ref()?;
        let names = match self.profile(creator.source) {
            Some(own) => search_names(&own.name, own.handle.as_deref()),
            None => search_names(&creator.name, None),
        };
        Some(Effect::FindNamed {
            visit: self.visit,
            source,
            names,
        })
    }

    fn set(&mut self, source: Source, account: Account) {
        if let Some(entry) = self.accounts.iter_mut().find(|(on, _)| *on == source) {
            entry.1 = account;
        }
    }

    /// The account found on `source`.
    fn profile(&self, source: Source) -> Option<&CreatorProfile> {
        self.found_accounts().find(|(on, _)| *on == source).map(|(_, profile)| profile)
    }

    /// The accounts found, in the header's order.
    fn found_accounts(&self) -> impl Iterator<Item = (Source, &CreatorProfile)> {
        self.accounts.iter().filter_map(|(source, account)| match account {
            Account::Found(profile) => Some((*source, &**profile)),
            Account::Loading | Account::Missing | Account::Failed(_) => None,
        })
    }

    /// How sure it is that each account found is the creator's. An account is confirmed by any account confirmed before it, so one that
    /// shares nothing with the first can still be confirmed through another.
    fn relations(&self) -> Vec<(Source, Relation)> {
        let found: Vec<(Source, &CreatorProfile)> = self.found_accounts().collect();
        let own = self.creator.as_ref().map(|creator| creator.source);
        let mut relations: Vec<(Source, Relation)> = found
            .iter()
            .map(|(source, _)| (*source, if Some(*source) == own { Relation::Own } else { Relation::SameName }))
            .collect();
        loop {
            let next = (0..found.len()).find(|&index| {
                relations[index].1 == Relation::SameName
                    && (0..found.len()).any(|known| relations[known].1 != Relation::SameName && share_a_project(found[known].1, found[index].1))
            });
            match next {
                Some(index) => relations[index].1 = Relation::Confirmed,
                None => return relations,
            }
        }
    }

    /// Joins the projects of the accounts on show into cards, and lists them again.
    fn rebuild(&mut self) {
        let mut items: Vec<Item> = Vec::new();
        for (source, profile) in self.found_accounts().filter(|(source, _)| !self.hidden.contains(source)) {
            for project in &profile.projects {
                let key = project_key(project);
                // Two projects of one account stay apart, whatever their names.
                let same = items
                    .iter_mut()
                    .find(|item| !key.0.is_empty() && project_key(&item.shown) == key && item.on.iter().all(|(on, _)| *on != source));
                match same {
                    Some(item) => {
                        item.shown.downloads = item.shown.downloads.saturating_add(project.downloads);
                        if item.shown.updated < project.updated {
                            item.shown.updated.clone_from(&project.updated);
                        }
                        item.on.push((source, project.clone()));
                    }
                    None => items.push(Item {
                        shown: project.clone(),
                        on: vec![(source, project.clone())],
                    }),
                }
            }
        }
        self.items = items;
        if self.content.is_some_and(|content| !self.contents().contains(&content)) {
            self.content = None;
        }
        self.list();
    }

    /// The content types the creator has projects of, in the order Discover lists them.
    fn contents(&self) -> Vec<ContentType> {
        TABS.into_iter()
            .filter(|content| self.items.iter().any(|item| item.shown.content_type == *content))
            .collect()
    }

    /// Lists the projects the filters let through, in the order picked.
    fn list(&mut self) {
        let query = self.query.trim().to_lowercase();
        let mut listed: Vec<usize> = (0..self.items.len())
            .filter(|&index| {
                let shown = &self.items[index].shown;
                self.content.is_none_or(|content| shown.content_type == content)
                    && (query.is_empty() || shown.name.to_lowercase().contains(&query) || shown.description.to_lowercase().contains(&query))
            })
            .collect();
        let of = |index: &usize| &self.items[*index].shown;
        match self.sort {
            Sort::Downloads => listed.sort_by_key(|index| std::cmp::Reverse(of(index).downloads)),
            Sort::Updated => listed.sort_by(|left, right| of(right).updated.cmp(&of(left).updated)),
            Sort::Name => listed.sort_by_cached_key(|index| of(index).name.to_lowercase()),
        }
        self.listed = listed;
    }

    /// The address of the creator's picture: the first account's that has one and is known to be theirs.
    fn avatar_url(&self) -> Option<&str> {
        let relations = self.relations();
        self.found_accounts()
            .filter(|(source, _)| relations.contains(&(*source, Relation::Own)) || relations.contains(&(*source, Relation::Confirmed)))
            .find_map(|(_, profile)| profile.avatar_url.as_deref())
    }

    /// The shape of the grid, and the rows of it that are built, in a window of this size.
    fn grid(&self, window: Size) -> (Shape, Rows) {
        let shape = window::shape(DiscoverView::Grid, content_width(window.width));
        let total = self.listed.len().div_ceil(shape.columns);
        let rows = window::rows(self.scroll_y, self.header.height, window.height, shape.pitch(), total);
        (shape, rows)
    }

    /// The pictures the screen draws: the creator's, then the banner and icon of each card built.
    fn on_screen(&self, window: Size) -> Vec<Asset> {
        let icon = |url: &str, side: f32| Asset::Icon {
            url: url.to_string(),
            px: scale::device_px(side),
        };
        let mut assets: Vec<Asset> = self.avatar_url().map(|url| icon(url, AVATAR_SIZE)).into_iter().collect();
        let (shape, rows) = self.grid(window);
        let end = (rows.end * shape.columns).min(self.listed.len());
        let start = (rows.first * shape.columns).min(end);
        for &index in &self.listed[start..end] {
            let shown = &self.items[index].shown;
            assets.extend(shown.banner_url.clone().map(Asset::Banner));
            assets.extend(shown.icon_url.as_deref().map(|url| icon(url, TITLE_ICON_SIZE)));
        }
        assets
    }

    /// The pictures to start loading now.
    pub fn wanted(&mut self, window: Size) -> Vec<Asset> {
        let on_screen = self.on_screen(window);
        self.loads.wanted(&on_screen)
    }

    /// Drops the pictures nobody has used for a while. Those on screen count as used while the page is the one on show.
    pub fn sweep_pictures(&mut self, now: Instant, window: Size, current: bool) -> usize {
        let on_screen = if current { self.on_screen(window) } else { Vec::new() };
        self.loads.sweep(now, &on_screen)
    }

    /// Drops every picture the page holds.
    pub fn clear_pictures(&mut self) {
        self.loads.clear();
    }
}

/// The project as its resource page opens with it.
fn listing(source: Source, project: &SearchResult) -> Listing {
    Listing {
        source,
        content: project.content_type,
        project_id: project.id.clone(),
        name: project.name.clone(),
        author: project.author.clone(),
        summary: project.description.clone(),
        downloads: project.downloads,
        icon_url: project.icon_url.clone(),
        web_url: project.web_url.clone(),
        updated: project.updated.clone(),
    }
}

#[cfg(test)]
#[path = "../../../../tests/app/pages/creator/mod.rs"]
mod tests;
