//! The Import step: the instances the other launchers keep on this machine, which the player checks to copy into Lodestone. The
//! launchers' rows are the Import dialog's own. The footer's Import button copies the checked instances in, as the dialog's does,
//! and a line says so while they are read.

use iced::widget::{Text, column};
use iced::{Element, Fill};

use super::Message;
use crate::app::import::Message as ImportMessage;
use crate::app::import::launcher_picker::LauncherPicker;
use crate::app::lang;
use crate::app::theme::{color, fonts};

/// The launchers' rows, with a checkbox for each instance that can be imported. While the checked ones are read, a line above
/// the rows says so.
pub fn view<'a>(picker: &'a LauncherPicker, importing: bool) -> Element<'a, Message> {
    let rows = picker.view(importing).map(|message| Message::Import(ImportMessage::Picker(message)));
    if !importing {
        return rows;
    }
    column![
        Text::new(lang::t("setup.import.reading"))
            .size(12)
            .font(fonts::Inter::MEDIUM)
            .color(color::text_muted()),
        rows,
    ]
    .spacing(12)
    .width(Fill)
    .into()
}
