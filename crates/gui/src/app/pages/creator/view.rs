//! The creator page's scroll: the header, then the projects as the cards Discover draws. Only the rows on screen are built.

use iced::widget::{Text, column, container, mouse_area, text};
use iced::{Element, Fill, Padding, Size, mouse};

use super::{Account, CONTENT_ID, CreatorPage, Item, Message, header};
use crate::app::components::anim;
use crate::app::components::hover_scale::HoverScale;
use crate::app::components::hover_track::HoverTrack;
use crate::app::components::page::{PAGE_SIDE, content_width};
use crate::app::components::scrollbar;
use crate::app::components::size_track::SizeTrack;
use crate::app::lang;
use crate::app::pages::discover::card::{CARD_RADIUS, TITLE_ICON_SIZE, date_only, grid_card};
use crate::app::pages::discover::results::{CARD_MIN_WIDTH, GAP, built_rows, windowed};
use crate::app::pages::discover::{Asset, Source};
use crate::app::scale;
use crate::app::theme::{color, fonts};

/// The space below the last card.
const BOTTOM: f32 = 40.0;

impl CreatorPage {
    /// The page in a window of this size.
    pub fn view(&self, window: Size) -> Element<'_, Message> {
        let top = SizeTrack::new(header::view(self), self.header, Message::HeaderSized);
        let body = column![top, self.cards(window)].width(Fill);
        scrollbar::scroll(
            container(body)
                .padding(Padding::new(0.0).left(PAGE_SIDE).right(PAGE_SIDE).bottom(BOTTOM))
                .width(Fill),
        )
        .id(CONTENT_ID)
        .on_scroll(|viewport| Message::Scrolled(viewport.absolute_offset().y))
        .width(Fill)
        .height(Fill)
        .into()
    }

    /// The cards, or why there are none.
    fn cards(&self, window: Size) -> Element<'_, Message> {
        if self.listed.is_empty() {
            let searching = self.accounts.iter().any(|(_, account)| *account == Account::Loading);
            let found = self.found_accounts().next().is_some();
            let line = match (self.items.is_empty(), searching, found) {
                (false, _, _) => lang::t("creator.no_match"),
                (true, false, true) if self.hidden.is_empty() => lang::t("creator.no_projects"),
                (true, _, _) => "",
            };
            return Text::new(line).size(13).font(fonts::Inter::REGULAR).color(color::text_muted()).into();
        }
        let (shape, rows) = self.grid(window);
        let columns = shape.columns;
        let width = content_width(window.width).max(CARD_MIN_WIDTH);
        let card_width = (width - GAP * (columns as f32 - 1.0)) / columns as f32;
        let built = built_rows(rows, columns, self.listed.len(), |index| {
            self.card(&self.items[self.listed[index]], card_width)
        });
        windowed(built, rows, shape.pitch(), GAP)
    }

    /// One project's card. A press opens its page.
    fn card<'a>(&'a self, item: &'a Item, width: f32) -> Element<'a, Message> {
        let platforms: Vec<Source> = item.on.iter().map(|(source, _)| *source).collect();
        let shown = &item.shown;
        let updated = text(date_only(shown.updated.as_deref()))
            .size(12)
            .font(fonts::JetBrainsMono::REGULAR)
            .color(color::text_muted());
        let card = grid_card(
            &platforms,
            shown,
            width,
            self.loads.art(shown.banner_url.as_deref(), |url| Asset::Banner(url.to_string())),
            self.loads.art(shown.icon_url.as_deref(), |url| Asset::Icon {
                url: url.to_string(),
                px: scale::device_px(TITLE_ICON_SIZE),
            }),
            None,
            updated.into(),
        );
        let (source, id) = item.key();
        let hovered = self.hovered.as_ref().is_some_and(|(on, card)| *on == source && card == id);
        let hover = |hovered: bool| Message::Hover {
            source,
            id: id.to_string(),
            hovered,
        };
        let pressable = HoverTrack::new(
            mouse_area(card)
                .on_press(Message::Open { source, id: id.to_string() })
                .interaction(mouse::Interaction::Pointer),
            hovered,
            hover(true),
            hover(false),
        );
        HoverScale::new(pressable, hovered)
            .ring(CARD_RADIUS, anim::fade(color::primary(), 0.6))
            .into()
    }
}
