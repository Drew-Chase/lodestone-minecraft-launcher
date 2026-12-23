//! The results: the grid, the compact rows or the table, the action each
//! project offers, and the lines that say why there is nothing to show. Only
//! the rows on screen, and a few either side, are built: spacers stand in for
//! the rest, so the page keeps the length of the whole list (see `window`).

use aurora_leaf::Icon;
use iced::mouse;
use iced::widget::{Space, Text, column, container, mouse_area, responsive, row};
use iced::{Background, Border, Element, Fill, Length, Padding, Size, alignment};
use iced_color_extension::rgb;
use lodestone_platforms::{ContentType, SearchResult};

use super::card::{
    CARD_RADIUS, THUMB_SIZE, TITLE_ICON_SIZE, compact_row, glyph, grid_card, panel, skeleton_card, skeleton_row, skeleton_table_row, table_header,
    table_row,
};
use super::window::{self, Rows};
use super::{Discover, DiscoverView, InstallState, Message, Source};
use crate::app::components::button::Variant;
use crate::app::components::hover_scale::HoverScale;
use crate::app::components::hover_track::HoverTrack;
use crate::app::components::{TextButton, anim, grid};
use crate::app::lang;
use crate::app::theme::{color, fonts};

/// The narrowest a grid card may be.
pub const CARD_MIN_WIDTH: f32 = 280.0;
/// The space between cards and rows.
pub const GAP: f32 = 16.0;
/// The width at which compact rows sit two to a line.
pub(super) const COMPACT_TWO_COLUMNS: f32 = 760.0;
/// The height of the table's header row, above its first row. It is an estimate, so the window starts a little low; the
/// rows built above the screen cover the difference.
pub(super) const TABLE_HEADER_HEIGHT: f32 = 34.0;
/// How many rows of placeholders a layout shows while its results load: a screenful, or the rows a page adds.
const SKELETON_ROWS: usize = 3;

/// The results in the chosen layout, with the lines that explain an empty or failed search and a Mods tab with no
/// instance that takes mods. `window` is the window's size, which the rows on screen are counted from.
pub(super) fn view(page: &Discover, window: Size) -> Element<'_, Message> {
    let mut stack = column![].spacing(16).width(Fill);
    if let Some(line) = mods_note(page) {
        stack = stack.push(line);
    }
    if let Some(line) = state_line(page) {
        stack = stack.push(line);
    }
    // A search that is loading shows placeholders where its results will be, beneath any results already on screen.
    if !page.results.hits.is_empty() || page.results.loading {
        // The grid and the compact rows count their columns from the width their column gives them, so they are laid
        // out at that width rather than at the window's.
        let layout: Element<'_, Message> = match page.view {
            DiscoverView::Grid => responsive(move |size| grid_layout(page, size.width, window))
                .height(Length::Shrink)
                .into(),
            DiscoverView::Compact => responsive(move |size| compact_layout(page, size.width, window))
                .height(Length::Shrink)
                .into(),
            DiscoverView::Table => table_layout(page, window),
        };
        stack = stack.push(layout);
    }
    stack.into()
}

/// The line over the Mods tab's results when the instance it adds to cannot take mods: a vanilla instance runs without a
/// loader to take them, and a locked instance takes none until it is unlocked.
fn mods_note(page: &Discover) -> Option<Element<'_, Message>> {
    if page.content != ContentType::Mod {
        return None;
    }
    let line = match page.target() {
        None => return None,
        Some(target) if !target.takes_mods() => lang::t("discover.mods.vanilla"),
        Some(target) if target.locked => lang::t("discover.mods.locked"),
        Some(_) => return None,
    };
    Some(Text::new(line).size(13).font(fonts::Inter::REGULAR).color(color::text_muted()).into())
}

/// The line under the filters: why a platform cannot be searched, the error of a failed
/// search, or that nothing matched.
fn state_line(page: &Discover) -> Option<Element<'_, Message>> {
    if !page.source.enabled() {
        return Some(unavailable(page.source));
    }
    let text = if let Some(error) = &page.results.error {
        lang::t_with("discover.error", &[("error", error.as_str())])
    } else if page.results.loading || !page.results.hits.is_empty() {
        return None;
    } else {
        lang::t("discover.empty").to_string()
    };
    Some(Text::new(text).size(13).font(fonts::Inter::REGULAR).color(color::text_muted()).into())
}

/// The explanation for a platform that cannot be searched here, with a way to its website.
fn unavailable(source: Source) -> Element<'static, Message> {
    let text = match source {
        Source::CurseForge => lang::t("discover.curseforge.no_key"),
        Source::Modrinth | Source::AtLauncher | Source::Technic | Source::Ftb => lang::t("discover.empty"),
    };
    let open = TextButton::content(
        Text::new(lang::t("discover.action.open_site"))
            .size(12)
            .font(fonts::Inter::MEDIUM)
            .color(color::text_default()),
    )
    .variant(Variant::Ghost)
    .padding(Padding::new(0.0).left(12).right(12).top(7).bottom(7))
    .on_press(Message::Open(source.home_url().to_string()));
    row![Text::new(text).size(13).font(fonts::Inter::REGULAR).color(color::text_muted()), open,]
        .spacing(14)
        .align_y(alignment::Vertical::Center)
        .into()
}

/// The grid: as many cards a row as `width` allows, each at least `CARD_MIN_WIDTH` wide. Only the rows on screen are built.
fn grid_layout(page: &Discover, width: f32, window: Size) -> Element<'_, Message> {
    let shape = window::shape(DiscoverView::Grid, width);
    let columns = shape.columns;
    let card_width = (width.max(CARD_MIN_WIDTH) - GAP * (columns as f32 - 1.0)) / columns as f32;
    let cells = page.results.hits.len() + pending(page) * columns;
    let rows = window::rows(
        page.scroll_y,
        window::results_top(page, window.width),
        window.height,
        shape.pitch(),
        cells.div_ceil(columns),
    );
    let built = built_rows(rows, columns, cells, |index| match page.results.hits.get(index) {
        Some(hit) => {
            let card = grid_card(
                &[page.source],
                hit,
                card_width,
                page.artwork(hit.banner_url.as_deref()),
                page.icon_artwork(hit.icon_url.as_deref(), TITLE_ICON_SIZE),
                creator(hit),
                action(page, hit),
            );
            hoverable(card, page, &hit.id)
        }
        None => skeleton_card(card_width),
    });
    windowed(built, rows, shape.pitch(), GAP)
}

/// The compact rows: two to a line when `width` is wide enough, one otherwise. Only the rows on screen are built.
fn compact_layout(page: &Discover, width: f32, window: Size) -> Element<'_, Message> {
    let shape = window::shape(DiscoverView::Compact, width);
    let columns = shape.columns;
    let cells = page.results.hits.len() + pending(page) * columns;
    let rows = window::rows(
        page.scroll_y,
        window::results_top(page, window.width),
        window.height,
        shape.pitch(),
        cells.div_ceil(columns),
    );
    let built = built_rows(rows, columns, cells, |index| match page.results.hits.get(index) {
        Some(hit) => pressable(
            page,
            compact_row(
                page.source,
                hit,
                page.icon_artwork(hit.icon_url.as_deref(), THUMB_SIZE),
                creator(hit),
                action(page, hit),
            ),
            &hit.id,
        ),
        None => skeleton_row(),
    });
    windowed(built, rows, shape.pitch(), GAP)
}

/// The table: a header row, then one row per project. Only the rows on screen are built, under the header.
fn table_layout(page: &Discover, window: Size) -> Element<'_, Message> {
    let shape = window::shape(DiscoverView::Table, 0.0);
    let cells = page.results.hits.len() + pending(page) * 2;
    let rows = window::rows(
        page.scroll_y,
        window::results_top(page, window.width),
        window.height,
        shape.pitch(),
        cells,
    );
    let built: Vec<Element<'_, Message>> = (rows.first..rows.end)
        .map(|index| match page.results.hits.get(index) {
            Some(hit) => pressable(
                page,
                table_row(
                    page.source,
                    hit,
                    page.icon_artwork(hit.icon_url.as_deref(), THUMB_SIZE),
                    creator(hit),
                    action(page, hit),
                ),
                &hit.id,
            ),
            None => skeleton_table_row(),
        })
        .collect();
    container(column![table_header(), windowed(built, rows, shape.pitch(), 0.0)])
        .width(Fill)
        .style(panel)
        .into()
}

/// What a press on a hit's author sends: their page opens.
fn creator(hit: &SearchResult) -> Option<Message> {
    hit.author.is_some().then(|| Message::OpenCreator(hit.id.clone()))
}

/// The rows the window builds, each a line of `columns` cells. `cell` builds the cell at an index, which is a hit, or a
/// placeholder past the last hit.
pub fn built_rows<'a, M: 'a>(rows: Rows, columns: usize, cells: usize, cell: impl Fn(usize) -> Element<'a, M>) -> Vec<Element<'a, M>> {
    (rows.first..rows.end)
        .map(|row_index| {
            let start = row_index * columns;
            let line: Vec<Element<'a, M>> = (start..(start + columns).min(cells)).map(&cell).collect();
            grid::line(line, columns, GAP)
        })
        .collect()
}

/// The built rows with spacers above and below. Together they are as tall as the whole list, so the page's length, its
/// scrollbar and the point where it asks for the next page do not change with the window.
pub fn windowed<'a, M: 'a>(built: Vec<Element<'a, M>>, rows: Rows, pitch: f32, gap: f32) -> Element<'a, M> {
    let mut stack = column![].spacing(gap).width(Fill);
    if let Some(height) = window::top_spacer(rows, pitch, gap) {
        stack = stack.push(Space::new().height(height));
    }
    for line in built {
        stack = stack.push(line);
    }
    if let Some(height) = window::bottom_spacer(rows, pitch, gap) {
        stack = stack.push(Space::new().height(height));
    }
    stack.into()
}

/// How many rows of placeholders the layouts add beneath the results: a few while a search is loading, none otherwise.
fn pending(page: &Discover) -> usize {
    if page.results.loading { SKELETON_ROWS } else { 0 }
}

/// A card or row that opens its project's resource page when it is pressed. While the pointer is over it, it lifts a
/// little, so the row reads as the one a press opens. The buttons inside take their own presses.
fn pressable<'a>(page: &Discover, content: Element<'a, Message>, project_id: &str) -> Element<'a, Message> {
    let hovered = page.is_hovered(project_id);
    let area = HoverTrack::new(
        mouse_area(content)
            .on_press(Message::OpenResource(project_id.to_string()))
            .interaction(mouse::Interaction::Pointer),
        hovered,
        hover_message(project_id, true),
        hover_message(project_id, false),
    );
    container(area).width(Fill).style(move |_| lift(hovered)).into()
}

/// The message that reports the pointer entering (`hovered`) or leaving the card or row of `project_id`.
fn hover_message(project_id: &str, hovered: bool) -> Message {
    Message::Hover {
        project_id: project_id.to_string(),
        hovered,
    }
}

/// The fill of a row under the pointer: a faint white wash, with its corners rounded.
fn lift(hovered: bool) -> container::Style {
    container::Style {
        background: hovered.then_some(Background::Color(rgb!(255, 255, 255, 4%))),
        border: Border {
            radius: 12.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

/// A grid card that opens its project's resource page when it is pressed. While the pointer is over it, it grows and
/// lights a ring as a library card does. The buttons inside take their own presses.
fn hoverable<'a>(card: Element<'a, Message>, page: &Discover, project_id: &str) -> Element<'a, Message> {
    let hovered = page.is_hovered(project_id);
    let pressable = HoverTrack::new(
        mouse_area(card)
            .on_press(Message::OpenResource(project_id.to_string()))
            .interaction(mouse::Interaction::Pointer),
        hovered,
        hover_message(project_id, true),
        hover_message(project_id, false),
    );
    HoverScale::new(pressable, hovered)
        .ring(CARD_RADIUS, anim::fade(color::primary(), 0.6))
        .into()
}

/// The button a project's card shows. A mod is added to the instance the Mods tab picked. A modpack
/// installs, and then opens its instance. Any other project downloads into its shared folder, and then
/// says it is in the library.
fn action<'a>(page: &Discover, hit: &'a SearchResult) -> Element<'a, Message> {
    if page.content == ContentType::Mod {
        return mod_action(page, hit);
    }
    if page.content == ContentType::Modpack {
        return match page.install_of(&hit.id) {
            Some(InstallState::Installed(instance)) => primary(
                lang::t("discover.action.open_instance"),
                Icon::lucide().external_link(),
                Message::OpenInstance(instance.clone()),
            ),
            Some(InstallState::Queued) => disabled(lang::t("discover.action.queued")),
            Some(InstallState::Preparing) => disabled(lang::t("discover.action.preparing")),
            None => primary(
                lang::t("discover.action.install"),
                Icon::lucide().download(),
                Message::Install(hit.id.clone()),
            ),
        };
    }
    if super::target::takes_target(page.content) && page.target().is_some() {
        return place_action(page, hit);
    }
    if page.in_library(&hit.id) {
        return disabled(lang::t("discover.action.in_library"));
    }
    if page.downloading(&hit.id) {
        return disabled(lang::t("discover.action.downloading"));
    }
    primary(
        lang::t("discover.action.download"),
        Icon::lucide().download(),
        Message::Download(hit.id.clone()),
    )
}

/// The button a pack's, a datapack's or a world's card shows once the page has a target: the project is placed there, and
/// the button then says it is there. A datapack goes into a world, so its button waits until one is picked.
fn place_action<'a>(page: &Discover, hit: &'a SearchResult) -> Element<'a, Message> {
    if page.placed_in_target(&hit.id).is_some() {
        return disabled(lang::t("discover.action.added"));
    }
    if page.placing_in_target(&hit.id) {
        return disabled(lang::t("discover.action.adding"));
    }
    if page.destination().is_none() {
        return disabled(lang::t("discover.action.choose_world"));
    }
    let name = match page.content {
        ContentType::DataPack => page.target_world_name().unwrap_or_default(),
        _ => page.target().map_or("", |choice| choice.name.as_str()),
    };
    if page.content == ContentType::World {
        let label = lang::t_with("discover.action.import_to", &[("name", name)]).to_string();
        primary(label, Icon::lucide().download(), Message::Place(hit.id.clone()))
    } else {
        let label = lang::t_with("discover.action.add_to", &[("name", name)]).to_string();
        primary(label, Icon::lucide().plus(), Message::Place(hit.id.clone()))
    }
}

/// The button a mod's card shows: it adds the mod to the instance the Mods tab picked, and then says it is there.
/// Without an instance that takes mods, the button stands dimmed.
fn mod_action<'a>(page: &Discover, hit: &'a SearchResult) -> Element<'a, Message> {
    if page.added_to_target(&hit.id) {
        return disabled(lang::t("discover.action.added"));
    }
    if page.adding_to_target(&hit.id) {
        return disabled(lang::t("discover.action.adding"));
    }
    match page.target() {
        Some(target) if target.accepts_mods() => primary(lang::t("discover.action.add"), Icon::lucide().plus(), Message::AddMod(hit.id.clone())),
        _ => disabled(lang::t("discover.action.add")),
    }
}

/// A filled button with an icon: the action a card is for.
fn primary<'a>(label: impl Into<String>, markup: &'static str, message: Message) -> Element<'a, Message> {
    TextButton::content(
        row![
            glyph(markup, 12.0, color::primary_on()),
            Text::new(label.into()).size(12).font(fonts::Inter::BOLD).color(color::primary_on()),
        ]
        .spacing(6)
        .align_y(alignment::Vertical::Center),
    )
    .variant(Variant::Primary)
    .padding(Padding::new(0.0).left(12).right(12).top(7).bottom(7))
    .on_press(message)
    .into()
}

/// A dimmed label standing in for a button that cannot be pressed now.
fn disabled<'a>(label: impl Into<String>) -> Element<'a, Message> {
    TextButton::content(Text::new(label.into()).size(12).font(fonts::Inter::MEDIUM).color(color::text_muted()))
        .variant(Variant::Ghost)
        .padding(Padding::new(0.0).left(12).right(12).top(7).bottom(7))
        .disabled(true)
        .into()
}
