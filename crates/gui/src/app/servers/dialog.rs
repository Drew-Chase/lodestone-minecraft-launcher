//! The Add server and Edit server dialog. Adding a server names it, gives its address and picks the instance whose server
//! list it joins: the server is written to that instance's `servers.dat`, and a Favorite mark also keeps it in the launcher's
//! favorites. Editing a saved server changes the launcher's record only. The address is checked before anything is written,
//! and an address the chosen instance already lists is refused.

use aurora_leaf::Icon;
use iced::widget::{Space, column, row, text, text_input};
use iced::{Element, Fill, Task};
use lodestone_server::address::ServerAddress;

use crate::app::components::modal::Modal;
use crate::app::components::typography;
use crate::app::components::{Select, TextButton, Toggle, input};
use crate::app::database::servers::SavedServer;
use crate::app::lang;
use crate::app::pages::instance::files;
use crate::app::theme::{color, fonts};
use crate::app::{LodestoneAppMessage, LodestoneLauncher};

/// The width of the dialog, which the Settings and New Instance dialogs share.
const WIDTH: f32 = 520.0;

/// The dialog's fields: the saved server it edits, if any, the instance a new server joins, and what is typed into it.
#[derive(Debug, Clone)]
pub struct Dialog {
    /// The saved server being edited. `None` adds a new one.
    pub editing: Option<i64>,
    pub name: String,
    pub address: String,
    pub favorite: bool,
    /// The instances a new server can join, by id and name, in the library's order.
    pub instances: Vec<(String, String)>,
    /// The place in `instances` of the instance a new server joins.
    pub instance: Option<usize>,
    /// Why the last save was refused, until the address or the list changes.
    pub error: Option<String>,
}

/// What the dialog's controls send.
#[derive(Debug, Clone)]
pub enum Message {
    Name(String),
    Address(String),
    Instance(usize),
    Favorite(bool),
    Save,
    Close,
}

impl LodestoneLauncher {
    /// Opens the dialog to edit `server`, or to add one at `address` (empty for a blank dialog). A new server joins the
    /// instance `preferred` names when it is one the library holds, and otherwise the instance played last.
    pub(super) fn open_servers_dialog(
        &mut self,
        server: Option<SavedServer>,
        address: String,
        preferred: Option<String>,
    ) -> Task<LodestoneAppMessage> {
        self.servers_dialog = Some(match server {
            Some(server) => Dialog {
                editing: Some(server.id),
                name: server.name,
                address: server.address,
                favorite: server.favorite,
                instances: Vec::new(),
                instance: None,
                error: None,
            },
            None => {
                let instances: Vec<(String, String)> = self
                    .library
                    .instances()
                    .iter()
                    .map(|instance| (instance.id.clone(), instance.name.clone()))
                    .collect();
                let instance = preferred.and_then(|id| instances.iter().position(|(known, _)| *known == id)).or_else(|| {
                    self.library
                        .instances()
                        .iter()
                        .enumerate()
                        .max_by_key(|(_, instance)| instance.recency())
                        .map(|(index, _)| index)
                });
                Dialog {
                    editing: None,
                    name: String::new(),
                    address,
                    favorite: false,
                    instances,
                    instance,
                    error: None,
                }
            }
        });
        Task::none()
    }

    /// Applies a message from the dialog.
    pub(crate) fn servers_dialog_message(&mut self, message: Message) -> Task<LodestoneAppMessage> {
        let Some(dialog) = self.servers_dialog.as_mut() else {
            return Task::none();
        };
        match message {
            Message::Name(name) => dialog.name = name,
            Message::Address(address) => {
                dialog.address = address;
                dialog.error = None;
            }
            Message::Instance(index) => dialog.instance = Some(index),
            Message::Favorite(favorite) => dialog.favorite = favorite,
            Message::Close => self.servers_dialog = None,
            Message::Save => return self.save_servers_dialog(),
        }
        Task::none()
    }

    /// Checks the dialog's address, then saves: an edited server in the launcher's list, or a new one in the instance the dialog
    /// picked. A refused address keeps the dialog open with the reason.
    fn save_servers_dialog(&mut self) -> Task<LodestoneAppMessage> {
        let Some(dialog) = self.servers_dialog.as_mut() else {
            return Task::none();
        };
        let address = match ServerAddress::parse(&dialog.address) {
            Ok(address) => address.to_string(),
            Err(error) => {
                dialog.error = Some(error.to_string());
                return Task::none();
            }
        };
        let name = dialog.name.trim().to_owned();
        let favorite = dialog.favorite;
        match dialog.editing {
            Some(id) => self.save_edited_server(id, name, address, favorite),
            None => self.add_to_instance(name, address, favorite),
        }
    }

    /// Saves the edited server's name, address and favorite mark in the launcher's list. An address another saved server has
    /// keeps the dialog open.
    fn save_edited_server(&mut self, id: i64, name: String, address: String, favorite: bool) -> Task<LodestoneAppMessage> {
        if self.servers.saved().iter().any(|server| server.address == address && server.id != id) {
            if let Some(dialog) = self.servers_dialog.as_mut() {
                dialog.error = Some(lang::t("servers.dialog.taken").to_owned());
            }
            return Task::none();
        }
        self.servers_dialog = None;
        let name = if name.is_empty() { address.clone() } else { name };
        self.write_server(id, name, address, favorite)
    }

    /// Adds the server to the list of the instance the dialog picked, in that instance's `servers.dat`. An instance that already
    /// lists the address, or whose game is running, keeps the dialog open and says why. The write runs on the blocking pool, and
    /// its answer comes back as `InstanceWritten`.
    fn add_to_instance(&mut self, name: String, address: String, favorite: bool) -> Task<LodestoneAppMessage> {
        let Some(dialog) = self.servers_dialog.as_mut() else {
            return Task::none();
        };
        let Some((id, instance)) = dialog.instance.and_then(|index| dialog.instances.get(index)).cloned() else {
            dialog.error = Some(lang::t("servers.dialog.no_instances").to_owned());
            return Task::none();
        };
        if self
            .servers
            .listed_at(&address)
            .is_some_and(|listed| listed.instances.contains(&instance))
        {
            dialog.error = Some(lang::t_with("servers.dialog.listed_in", &[("instance", instance.as_str())]));
            return Task::none();
        }
        if self.games.is_active(&id) {
            dialog.error = Some(lang::t_with("servers.dialog.running", &[("instance", instance.as_str())]));
            return Task::none();
        }
        let Some(row) = self.library.instance(&id) else {
            self.servers_dialog = None;
            return Task::none();
        };
        let folder = self.paths.instance(&row.directory_name);
        self.servers_dialog = None;
        let name = if name.is_empty() { address.clone() } else { name };
        let (written_name, written_address) = (name.clone(), address.clone());
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || files::add_server(&folder, &name, &address))
                    .await
                    .unwrap_or_else(|error| Err(files::AddServerError::Io(error.to_string())))
            },
            move |result| {
                LodestoneAppMessage::Servers(crate::app::pages::servers::Message::InstanceWritten {
                    instance: instance.clone(),
                    name: written_name.clone(),
                    address: written_address.clone(),
                    favorite,
                    result,
                })
            },
        )
    }
}

/// The dialog on screen: its title, its fields, and the buttons that close it or save it. A new server also names the
/// instance it joins.
pub fn view(dialog: &Dialog) -> Element<'_, Message> {
    let title = if dialog.editing.is_some() {
        lang::t("servers.dialog.edit.title")
    } else {
        lang::t("servers.dialog.add.title")
    };
    let mut fields = column![
        typography::eyebrow(lang::t("servers.dialog.name")),
        text_input(lang::t("servers.dialog.name_placeholder"), &dialog.name)
            .on_input(Message::Name)
            .style(input::style)
            .size(14)
            .padding(12)
            .width(Fill),
        Space::new().height(8.0),
        typography::eyebrow(lang::t("servers.dialog.address")),
        text_input(lang::t("servers.dialog.address_placeholder"), &dialog.address)
            .on_input(Message::Address)
            .style(input::style)
            .font(fonts::JetBrainsMono::REGULAR)
            .size(14)
            .padding(12)
            .width(Fill),
    ]
    .spacing(8);
    if dialog.editing.is_none() {
        fields = fields
            .push(Space::new().height(8.0))
            .push(typography::eyebrow(lang::t("servers.dialog.instance")))
            .push(instance_picker(dialog));
    }
    if let Some(error) = &dialog.error {
        fields = fields.push(text(error.clone()).size(12).font(fonts::Inter::REGULAR).color(color::pink()));
    }
    let favorite = row![
        text(lang::t("servers.dialog.favorite"))
            .size(14)
            .font(fonts::Inter::MEDIUM)
            .color(color::text_headline()),
        Space::new().width(Fill),
        Toggle::new(dialog.favorite).on_toggle(Message::Favorite(!dialog.favorite)),
    ]
    .align_y(iced::alignment::Vertical::Center);
    let body = column![fields, favorite].spacing(18).width(Fill);
    let ready = dialog.editing.is_some() || dialog.instance.is_some();
    let footer = row![
        Space::new().width(Fill),
        TextButton::ghost(lang::t("common.cancel")).on_press(Message::Close),
        TextButton::content(
            text(lang::t("servers.dialog.save"))
                .size(13)
                .font(fonts::Inter::BOLD)
                .color(color::primary_on()),
        )
        .variant(crate::app::components::button::Variant::Primary)
        .disabled(!ready)
        .on_press(Message::Save),
    ]
    .spacing(12)
    .align_y(iced::alignment::Vertical::Center);
    Modal::new(title, body)
        .subtitle(lang::t("servers.dialog.subtitle"))
        .icon(Icon::lucide().server(), color::primary(), color::primary_tint())
        .footer(footer)
        .on_close(Message::Close)
        .width(WIDTH)
        .into()
}

/// The picker of the instance a new server joins, with a line that says where it goes. With no instance to pick, a line says
/// to create one first.
fn instance_picker(dialog: &Dialog) -> Element<'_, Message> {
    if dialog.instances.is_empty() {
        return text(lang::t("servers.dialog.no_instances"))
            .size(13)
            .font(fonts::Inter::REGULAR)
            .color(color::text_muted())
            .into();
    }
    let names: Vec<&str> = dialog.instances.iter().map(|(_, name)| name.as_str()).collect();
    column![
        Select::new(names, dialog.instance).on_select(Message::Instance).width(Fill),
        text(lang::t("servers.dialog.instance_hint"))
            .size(12)
            .font(fonts::Inter::REGULAR)
            .color(color::text_muted()),
    ]
    .spacing(6)
    .into()
}
