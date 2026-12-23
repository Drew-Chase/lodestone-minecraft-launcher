//! An author's name that opens their page. It reads as the plain text around it, and lights up under the pointer to say that it can
//! be pressed.

use iced::font::Font;
use iced::widget::{Text, button};
use iced::{Element, Padding};

use crate::app::theme::color;

/// `label` at `size` in `font`, which sends `on_press` when it is pressed. A press on it does not reach the card or row beneath.
pub fn author_link<'a, M: Clone + 'a>(label: impl Into<String>, size: f32, font: Font, on_press: M) -> Element<'a, M> {
    button(Text::new(label.into()).size(size).font(font))
        .padding(Padding::ZERO)
        .style(|_, status| button::Style {
            background: None,
            text_color: match status {
                button::Status::Hovered | button::Status::Pressed => color::primary(),
                button::Status::Active | button::Status::Disabled => color::text_muted(),
            },
            ..button::Style::default()
        })
        .on_press(on_press)
        .into()
}
