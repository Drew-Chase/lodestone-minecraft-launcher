//! The root message type: every event the launcher reacts to, from window
//! chrome and navigation to page messages and background-task results.

use crate::app::components::account_menu::Message as AccountMenuMessage;
use crate::app::components::alert::Message as AlertMessage;
use crate::app::components::art_cache::ArtKey;
use crate::app::coop_sync::Message as CoopSyncMessage;
use crate::app::data_folder::FolderKind;
use crate::app::database::Database;
use crate::app::downloads::Message as DownloadsMessage;
use crate::app::export::Message as ExportMessage;
use crate::app::file_actions;
use crate::app::import::Message as ImportMessage;
use crate::app::launch::GameMessage;
use crate::app::mod_actions;
use crate::app::notifications;
use crate::app::pages::Page;
use crate::app::pages::discover::Message as DiscoverMessage;
use crate::app::pages::instance::Message as InstanceMessage;
use crate::app::pages::library::Message as LibraryMessage;
use crate::app::pages::library::instance::Instance;
use crate::app::pages::login::Message as LoginMessage;
use crate::app::pages::news::Message as NewsMessage;
use crate::app::pages::resource::Message as ResourceMessage;
use crate::app::pages::server_pack::Message as ServerPackMessage;
use crate::app::pages::servers::Message as ServersMessage;
use crate::app::pages::settings::Message as SettingsMessage;
use crate::app::pages::setup::Message as SetupMessage;
use crate::app::pages::skins::capes::CapeArt;
use crate::app::pages::skins::previews::Drawn;
use crate::app::pages::skins::{Appearance, Message as SkinsMessage, Scan};
use crate::app::pages::worlds::Message as WorldsMessage;
use crate::app::perf;
use crate::app::portable::Message as PortableMessage;
use crate::app::servers::dialog::Message as ServersDialogMessage;
use crate::app::servers::join::Message as JoinDialogMessage;
use crate::app::shared_library::{ModSource, SharedRecord};
use crate::app::snapshot_actions;
use crate::app::titlebar::TitlebarMessage;
use crate::app::updater::Message as UpdaterMessage;
use crate::app::world_actions::WorldMessage;
use iced::widget::image::Handle;
use iced::window::{Direction, Id};
use iced::{Point, Size};
use lodestone_minecraft_authentication::{AuthProbe, Profile, Session};

#[derive(Debug, Clone)]
pub enum LodestoneAppMessage {
    WindowCreation(Option<Id>),
    WindowStartResize(Direction),
    WindowSizeChanged(Id, Size),
    /// The window was moved to this place on screen.
    WindowMoved(Point),
    TitlebarMessage(TitlebarMessage),
    WindowMaximized(bool),
    /// Pushes `page` onto the router's history — the `useNavigate` of this
    /// framework. Produced by the rail and by any page's `Navigate(Page)`.
    Navigate(Page),
    /// Steps back through the router's history.
    NavBack,
    /// Steps forward through the router's history.
    NavForward,
    Login(LoginMessage),
    /// The setup wizard: its steps, and the folder, import and Discover actions it runs. See `app/setup.rs`.
    Setup(SetupMessage),
    Library(LibraryMessage),
    /// The Discover page: a search, a filter or a layout change, and the answers the root sends back.
    Discover(DiscoverMessage),
    /// The Worlds page: its search, filters and menus, and the saves it reads.
    Worlds(WorldsMessage),
    /// A world's request or result, from the Worlds page or the instance's Worlds tab.
    World(WorldMessage),
    /// The pinned worlds finished loading from the database, as (instance id, save folder) rows.
    WorldPinsLoaded(Result<Vec<(String, String)>, String>),
    /// The resource page: its tabs, its answers, and its actions.
    Resource(ResourceMessage),
    Instance(InstanceMessage),
    /// The Versions tab's actions: a move onto a release, once confirmed, and the update that comes of it.
    PackUpdate(crate::app::pack_update::Message),
    Settings(SettingsMessage),
    /// The download queue: an install's progress or result, and the Downloads popover's controls.
    Downloads(DownloadsMessage),
    /// The notifications the database keeps: the bell's panel, and the reads and writes that answer it.
    Notifications(notifications::Message),
    /// The News page: its refresh, its lists and its reader, and the feed and pictures its work brings back.
    News(NewsMessage),
    /// The Servers page: its tabs and search, its pings and the games heard on the network, and the row actions.
    Servers(ServersMessage),
    /// The Add server or Edit server dialog.
    ServersDialog(ServersDialogMessage),
    /// The Join Server dialog.
    JoinDialog(JoinDialogMessage),
    /// The Co-op Sync dialog.
    CoopSync(CoopSyncMessage),
    /// The Lodestone account's sign-in: what its task reports, and the card's actions the root hands on.
    LodestoneAccount(crate::app::lodestone_account::Message),
    /// What the cloud jobs (links, push, pull and request reviews) report.
    Cloud(crate::app::cloud::Message),
    /// The export dialog: its fields, its folder listing, and the export it starts.
    Export(ExportMessage),
    /// The server pack wizard: its steps, the scan and the export it runs, and the choices it remembers.
    ServerPack(ServerPackMessage),
    /// The migration wizard: its steps, what it loads, and the migration it queues.
    Migrate(crate::app::pages::migrate::Message),
    /// The creator page.
    Creator(crate::app::pages::creator::Message),
    /// Following the latest Minecraft version: the clock, the version list, and what a look at an instance found.
    Follow(crate::app::follow::Message),
    /// The Import Instance dialog: its tabs and fields, the files it is given, and the import it reads and queues.
    Import(ImportMessage),
    /// The portable launcher: its check, its install and its buttons.
    Portable(PortableMessage),
    /// The update check: the release check's answer, the installer's download, and the update button.
    Updater(UpdaterMessage),
    /// One second has passed, so the Network tab takes a speed sample.
    SpeedTick,
    /// The account menu on the player's face: its toggle, its dismissal, a switch to an account, and the add.
    AccountMenu(AccountMenuMessage),
    /// The answer to the question whether to make the change to the profile that was asked for: a skin or a cape.
    ProfileChangeConfirmed(bool),
    /// A change to the profile finished, with the profile it leaves.
    ProfileChanged(Result<Profile, String>),
    /// The Skins page's own messages, and the requests it makes of the root.
    Skins(SkinsMessage),
    /// The skin folders were read.
    SkinsLoaded(Scan),
    /// The capes the account owns were read, each with its front and its picture.
    CapesLoaded(Vec<CapeArt>),
    /// A drawing of the skin previews finished, with the frame it made.
    PreviewsReady(Drawn),
    /// The profile was read again when the Skins page opened.
    ProfileRefreshed(Result<Profile, String>),
    /// A skin file was moved to the trash, or could not be.
    SkinFileMoved(Result<(), String>),
    /// The answer to the question whether to clear the saved settings and the sign-ins.
    LocalDataAnswered(bool),
    /// The question about clearing the caches was answered.
    CacheAnswered(bool),
    /// The caches were cleared, with the bytes freed, or the reason they could not all be.
    CacheCleared(Result<u64, String>),
    /// The Minecraft version list fetched at launch, when Auto-update game versions is on.
    VersionsPrefetched(Result<std::sync::Arc<crate::app::install::catalog::Releases>, String>),
    /// The launcher database finished opening (schema migrations ran).
    DatabaseReady(Result<Database, String>),
    /// The instance list finished loading, with each mod count read from disk.
    InstancesLoaded(Result<Vec<Instance>, String>),
    /// The downloads the Discover page made into the shared folders, as they were recorded.
    SharedLoaded(Result<Vec<SharedRecord>, String>),
    /// The mods the Discover page added to instances, as they were recorded.
    ModSourcesLoaded(Result<Vec<ModSource>, String>),
    /// The packs, datapacks and worlds the Discover page added to instances and worlds, as they were recorded.
    AddedContentLoaded(Result<Vec<crate::app::shared_library::AddedContent>, String>),
    /// The outcome of a pack action on the Content tab: a copy, a removal, or the answer to its confirmation.
    PackActions(crate::app::instance_packs::Message),
    /// The datapack dialog of a world: its reads, the user's choices, and the outcome of each change.
    Datapacks(crate::app::world_datapacks::Message),
    /// What the platforms and the disk answered for the Mods tab.
    ModActions(mod_actions::Message),
    /// A mod snapshot was written, read or rolled back. The answer is for the instance page it was started on.
    Snapshots(snapshot_actions::Message),
    /// What the disk and the clipboard answered for the Files tab of the instance page.
    Files(file_actions::Message),
    /// A mod being added brings a dependency the instance already has at another version. The root asks the user which
    /// version to keep, and the add waits for the answer.
    DependencyConflict(crate::app::install::mods::VersionConflict),
    /// The question about unlocking an instance was answered. The root unlocks the instance `id` when the answer is yes.
    UnlockAnswered {
        id: String,
        confirmed: bool,
    },
    /// The delete alert was answered for `instance`.
    InstanceDeleteAnswered {
        instance: String,
        confirmed: bool,
    },
    /// The instance's folder and row were removed, or the removal failed.
    InstanceDeleted {
        instance: String,
        result: Result<(), String>,
    },
    /// An instance's edited row was written, or the write failed.
    InstanceSaved {
        instance: String,
        result: Result<(), String>,
    },
    /// The reset alert was answered for `instance`. A reset goes ahead only when it is confirmed.
    InstanceResetAnswered {
        instance: String,
        confirmed: bool,
    },
    /// The global defaults were written to the preferences, or the write failed.
    SettingsSaved(Result<(), String>),
    /// The folder picker answered for the folder `kind`, with the folder picked. A cancel sends `None`.
    FolderPicked {
        kind: FolderKind,
        folder: Option<std::path::PathBuf>,
    },
    /// The question whether to move the folder `kind` to `folder` was answered.
    FolderAnswered {
        kind: FolderKind,
        folder: std::path::PathBuf,
        confirmed: bool,
    },
    /// The folder `kind` moved to `folder`, or the move failed, and its files stayed where they were.
    FolderMoved {
        kind: FolderKind,
        folder: std::path::PathBuf,
        result: Result<(), String>,
    },
    /// A reinstall of a version's game files finished, or failed. `job` is its queue entry.
    ReinstallFinished {
        job: u64,
        result: Result<(), String>,
    },
    /// An instance folder was opened in the file manager, or could not be.
    FolderOpened(Result<(), String>),
    /// A modpack's page was opened in the browser, or could not be.
    SourceOpened(Result<(), String>),
    /// A scene picture finished rendering, or failed (`None`).
    ArtReady {
        key: ArtKey,
        handle: Option<Handle>,
    },
    /// TEMPORARY resize-latency probe tick — active only with
    /// `LODESTONE_RESIZE_PROFILE=1`; drives `window::resize` through a
    /// fixed size sequence for screen-recording measurements.
    ResizeProbe,
    /// Tick the auth-services reachability probe.
    AuthProbeTick,
    /// The auth-services probe completed.
    AuthProbeResult(Result<AuthProbe, String>),
    /// A sidebar nav item was pressed. The Library, Discover and Worlds (indices 0 to 2) navigate; the
    /// rest are display-only.
    SidebarNav {
        group: NavGroup,
        index: usize,
    },
    /// The account's skin and cape finished loading, for the sidebar's face and the Skins page's viewer. The uuid names
    /// the Microsoft account it belongs to.
    AppearanceReady(Option<String>, Result<Appearance, String>),
    /// The face of a kept Microsoft account that does not play, by uuid, as expanded avatar RGBA. `None` when it could not be
    /// read.
    AccountFace(String, Option<Vec<u8>>),
    /// The appearance kept on disk for the account restored at boot, read before its sign-in lands. It shows only while no
    /// fetched appearance has.
    CachedAppearance(Option<Appearance>),
    /// A background credential write finished.
    CredentialsSaved(Result<(), String>),
    /// The open alert was answered (see `components::alert`).
    Alert(AlertMessage),
    /// A game session message: a launch, a running game's output or exit, or a stop.
    Game(GameMessage),
    /// The Microsoft session refresh of the account with this session key finished, with the new session or the reason it
    /// failed.
    SessionRefreshed(String, Result<Session, super::auth::RefreshError>),
    /// The performance overlay: its F3 toggle and its one-second refresh. See `perf`.
    Perf(perf::Message),
    /// Another launcher was started while this one runs. It asks this one to show its window.
    FocusRequested,
    /// The window opened, so the present mode's trial passed. Subscribed to only while a trial waits. See `present_mode`.
    PresentModeWorks,
    /// The window was asked to close, by its close button or the titlebar's. A running game asks first.
    CloseRequested(Id),
    /// The answer to "close the launcher while a game runs?".
    CloseAnswered(bool),
    /// The timer that drops pictures and caches nobody has used for a while. See `retention`.
    SweepCaches,
    /// The window's scale factor, as it reports it when it opens and when it moves to a screen of another scale.
    ScaleFactor(f32),
}

/// Which sidebar group a nav selection came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavGroup {
    Top,
    Bottom,
}
