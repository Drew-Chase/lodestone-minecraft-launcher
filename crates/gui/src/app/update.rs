//! The root `update`: window chrome, navigation, page delegation, the
//! database, and the probes. Sign-in and account messages are routed to
//! `auth.rs`.

use crate::app::components::alert::Alert;
use crate::app::components::floating_dock::CLEARANCE;
use crate::app::components::scrollbar;
use crate::app::database::Database;
use crate::app::lang;
use crate::app::launch::GameMessage;
use crate::app::launch::pidfile;
use crate::app::pages::Page;
use crate::app::pages::instance::Message as InstanceMessage;
use crate::app::pages::instance::Tab;
use crate::app::pages::instance::files;
use crate::app::pages::instance::mods::LogMessage;
use crate::app::pages::instance::settings::Message as InstanceSettingsMessage;
use crate::app::pages::instance::versions;
use crate::app::pages::instance::{browser, logs, mods, screenshots, worlds};
use crate::app::pages::library::Message as LibraryMessage;
use crate::app::pages::library::instance::Instance;
use crate::app::pages::login::Message as LoginMessage;
use crate::app::pages::settings::Message as SettingsMessage;
use crate::app::pages::settings::accounts::AccountAction;
use crate::app::pages::worlds::Message as WorldsMessage;
use crate::app::perf;
use crate::app::preferences::{Preferences, SettingsValues};
use crate::app::window_state;
use crate::app::world_actions::WorldMessage;
use iced::{Size, Task, window};
use iced_borderless_window_resize_handle_widget::drag_resize;
use std::path::PathBuf;
use tracing::{debug, info, warn};

use super::{LodestoneAppMessage, LodestoneLauncher, NavGroup, downloads, lodestone_account, probe_enabled, scale, updater};

impl LodestoneLauncher {
    pub fn update(&mut self, message: LodestoneAppMessage) -> Task<LodestoneAppMessage> {
        let _scope = perf::scope(perf::message_kind(&message));
        let task = self.route(message);
        // The floating bar covers the bottom of every page, so each page scroll keeps that space free at its end.
        let clearance = if self.settings_values.appearance.floating_bottom_bar {
            CLEARANCE
        } else {
            0.0
        };
        scrollbar::set_page_clearance(clearance);
        self.sync_discover_installs();
        Task::batch([task, self.sync_art()])
    }

    /// Keeps the library's scene art rendered for the rows and the hero it shows, and starts the renders it
    /// lacks. The library is on show only on Home, so the art is only counted as used there; the sweep drops
    /// what is left unused once the library is left.
    fn sync_art(&mut self) -> Task<LodestoneAppMessage> {
        if self.router.current() != Page::Library {
            return Task::none();
        }
        let keys = self.library.art_keys(self.window_size);
        self.art.touch(&keys, std::time::Instant::now());
        let missing = self.art.missing(&keys);
        self.art.request(missing, |key, handle| LodestoneAppMessage::ArtReady { key, handle })
    }

    /// Carries out one message and returns the task it starts.
    fn route(&mut self, message: LodestoneAppMessage) -> Task<LodestoneAppMessage> {
        match message {
            LodestoneAppMessage::ArtReady { key, handle } => {
                self.art.finish(key, handle);
                Task::none()
            }
            LodestoneAppMessage::TitlebarMessage(message) => match self.id {
                Some(id) => self.titlebar.update(message, id),
                None => Task::none(),
            },
            LodestoneAppMessage::WindowCreation(id) => {
                info!("Window id acquired: {id:?}");
                self.id = id;
                match id {
                    Some(id) => iced::window::scale_factor(id).map(LodestoneAppMessage::ScaleFactor),
                    None => Task::none(),
                }
            }
            LodestoneAppMessage::ScaleFactor(factor) => {
                scale::set(factor);
                Task::none()
            }
            LodestoneAppMessage::SweepCaches => {
                self.sweep_caches();
                Task::none()
            }
            LodestoneAppMessage::WindowStartResize(direction) => match self.id {
                Some(id) => {
                    debug!("Starting window resize: {direction:?}");
                    drag_resize(id, direction)
                }
                None => Task::none(),
            },
            LodestoneAppMessage::WindowSizeChanged(id, size) => {
                debug!("Window {id} size changed");
                self.window_size = size;
                if probe_enabled() {
                    info!("PROBE resized event: {}x{}", size.width as u32, size.height as u32);
                }
                window::is_maximized(id).map(LodestoneAppMessage::WindowMaximized)
            }
            LodestoneAppMessage::WindowMoved(position) => {
                self.window_position = Some(position);
                Task::none()
            }
            LodestoneAppMessage::WindowMaximized(maximized) => {
                if self.maximized != maximized {
                    info!("Window maximized state changed: {maximized}");
                }
                self.maximized = maximized;
                // While the window is not maximized its size and place are the ones to keep. A maximized window reports its
                // maximized geometry instead, so the last restored geometry is kept until it is restored again.
                if !maximized {
                    self.window_normal = window_state::Geometry {
                        size: self.window_size,
                        position: self.window_position,
                    };
                }
                Task::none()
            }
            LodestoneAppMessage::Navigate(page) => self.navigate(page),
            // The mouse's side buttons and the titlebar's arrows step the Files tab through its folders first, and the page
            // history only once the tab has none left.
            LodestoneAppMessage::NavBack => {
                if let Some(task) = self.files_step(false) {
                    return task;
                }
                if self.step_history(false) {
                    info!("Navigated back to {}", self.router.current().title());
                    return Task::batch([self.rescan_on_return(), self.reshow_pictures()]);
                }
                Task::none()
            }
            LodestoneAppMessage::NavForward => {
                if let Some(task) = self.files_step(true) {
                    return task;
                }
                if self.step_history(true) {
                    info!("Navigated forward to {}", self.router.current().title());
                    return Task::batch([self.rescan_on_return(), self.reshow_pictures()]);
                }
                Task::none()
            }
            // The reload button re-queries the database through the root;
            // every other Library message is pure display state.
            LodestoneAppMessage::Notifications(message) => self.notifications_message(message),
            LodestoneAppMessage::News(message) => self.news_message(message),
            LodestoneAppMessage::Servers(message) => self.servers_message(message),
            LodestoneAppMessage::ServersDialog(message) => self.servers_dialog_message(message),
            LodestoneAppMessage::JoinDialog(message) => self.join_dialog_message(message),
            LodestoneAppMessage::Library(LibraryMessage::Notifications(message)) => self.notifications_message(message),
            LodestoneAppMessage::Library(LibraryMessage::Reload) => self.load_instances(),
            // Play starts the game, or opens the console of one already running.
            LodestoneAppMessage::Library(LibraryMessage::Play(id)) => self.launch_game(&id),
            LodestoneAppMessage::Library(LibraryMessage::LaunchNew(id)) => self.launch_new_game(&id),
            // Kill stops every run of the instance, as the instance page's Kill does. Console opens its log.
            LodestoneAppMessage::Library(LibraryMessage::Kill(id)) => self.kill_game(&id),
            LodestoneAppMessage::Library(LibraryMessage::Console(id)) => self.open_instance_page(&id, Tab::Logs),
            // Opening a card/hero hands the instance to the detail page and
            // pushes the route — the page itself never owns navigation.
            LodestoneAppMessage::Library(LibraryMessage::OpenInstance(id)) => self.open_instance_page(&id, Tab::Content),
            LodestoneAppMessage::Library(LibraryMessage::EditInstance(id)) => self.open_instance_page(&id, Tab::Settings),
            LodestoneAppMessage::Library(LibraryMessage::RevealInstance(id)) => self.reveal_instance(&id),
            LodestoneAppMessage::Library(LibraryMessage::Unlock(id)) => self.ask_unlock(id),
            LodestoneAppMessage::Library(LibraryMessage::InstanceMenu { instance, action }) => self.instance_menu_action(&instance, action),
            LodestoneAppMessage::Library(LibraryMessage::OpenNewInstance) => self.open_new_instance(),
            LodestoneAppMessage::Library(LibraryMessage::OpenImport) => self.open_import(),
            LodestoneAppMessage::Library(LibraryMessage::OpenJoinServer) => self.open_join_dialog(String::new()),
            LodestoneAppMessage::Library(LibraryMessage::OpenCoopSync) => {
                self.coop_sync_open = true;
                Task::none()
            }
            LodestoneAppMessage::CoopSync(crate::app::coop_sync::Message::Close) => {
                self.coop_sync_open = false;
                Task::none()
            }
            LodestoneAppMessage::Library(LibraryMessage::NewInstance(message)) => self.new_instance_message(message),
            // The update button in the header is the updater's to handle.
            LodestoneAppMessage::Library(LibraryMessage::UpdatePressed) => self.updater_message(updater::Message::Pressed),
            LodestoneAppMessage::Downloads(message) => self.downloads_message(message),
            LodestoneAppMessage::Export(message) => self.export_message(message),
            LodestoneAppMessage::ServerPack(message) => self.server_pack_message(message),
            LodestoneAppMessage::Creator(message) => self.creator_message(message),
            LodestoneAppMessage::Migrate(message) => self.migrate_message(message),
            LodestoneAppMessage::Follow(message) => self.follow_message(message),
            LodestoneAppMessage::Import(message) => self.import_message(message),
            LodestoneAppMessage::Portable(message) => self.portable_message(message),
            LodestoneAppMessage::Updater(message) => self.updater_message(message),
            LodestoneAppMessage::Discover(message) => self.discover_message(message),
            LodestoneAppMessage::Resource(message) => self.resource_message(message),
            LodestoneAppMessage::ModSourcesLoaded(Ok(records)) => {
                info!("Loaded {} mod(s) from a platform", records.len());
                self.discover.set_added(&records);
                Task::none()
            }
            LodestoneAppMessage::ModSourcesLoaded(Err(error)) => {
                warn!("Loading the mods from platforms failed: {error}");
                Task::none()
            }
            LodestoneAppMessage::AddedContentLoaded(Ok(records)) => {
                info!("Loaded {} added content record(s)", records.len());
                self.discover.set_placed(&records);
                Task::none()
            }
            LodestoneAppMessage::AddedContentLoaded(Err(error)) => {
                warn!("Loading the added content failed: {error}");
                Task::none()
            }
            LodestoneAppMessage::SharedLoaded(Ok(records)) => {
                info!("Loaded {} shared download(s)", records.len());
                self.discover.set_library(&records);
                Task::none()
            }
            LodestoneAppMessage::SharedLoaded(Err(error)) => {
                warn!("Loading the shared downloads failed: {error}");
                Task::none()
            }
            LodestoneAppMessage::Library(message) => {
                self.library.update(message);
                Task::none()
            }
            LodestoneAppMessage::Instance(InstanceMessage::Navigate(page)) => self.navigate(page),
            LodestoneAppMessage::Instance(InstanceMessage::Back) => {
                if self.router.go_back() {
                    info!("Navigated back to {}", self.router.current().title());
                    return Task::batch([self.rescan_on_return(), self.reshow_pictures()]);
                }
                Task::none()
            }
            // The page's reveal and delete actions need the root's IO and alerts, so they are routed here.
            // The Logs tab's buttons open the instance's latest.log, or show it selected in the file browser.
            LodestoneAppMessage::Instance(InstanceMessage::Logs(logs::Message::OpenLatest)) => self.latest_log(false),
            LodestoneAppMessage::Instance(InstanceMessage::Logs(logs::Message::RevealLatest)) => self.latest_log(true),
            LodestoneAppMessage::Instance(InstanceMessage::Logs(logs::Message::Activity(LogMessage::Clear))) => self.clear_instance_activity(),
            LodestoneAppMessage::Instance(InstanceMessage::Logs(logs::Message::Activity(LogMessage::Monitor))) => self.monitor_from_logs(),
            LodestoneAppMessage::Instance(InstanceMessage::RevealFolder) => self.reveal_current_instance(),
            LodestoneAppMessage::Instance(InstanceMessage::OpenSource) => self.open_current_source(),
            // The Mods tab's Add opens Discover on the instance's mods.
            LodestoneAppMessage::Instance(InstanceMessage::AddMods) => self.add_mods_from_instance(),
            LodestoneAppMessage::Instance(InstanceMessage::Unlock(id)) => self.ask_unlock(id),
            LodestoneAppMessage::Instance(InstanceMessage::Lock(id)) => self.lock_instance(id),
            LodestoneAppMessage::Instance(InstanceMessage::Packs(message)) => self.instance_packs(message),
            LodestoneAppMessage::PackActions(message) => self.pack_actions(message),
            LodestoneAppMessage::Datapacks(message) => self.datapack_message(message),
            LodestoneAppMessage::Instance(InstanceMessage::Menu(action)) => self.current_instance_menu(action),
            LodestoneAppMessage::SourceOpened(result) => self.source_opened(result),
            LodestoneAppMessage::Instance(InstanceMessage::Settings(InstanceSettingsMessage::RevealFolder)) => self.reveal_current_instance(),
            LodestoneAppMessage::Instance(InstanceMessage::Settings(InstanceSettingsMessage::DeleteInstance)) => self.ask_current_instance_delete(),
            // The Settings tab's edits change the instance, which the root applies, saves and hands back to the page.
            LodestoneAppMessage::Instance(InstanceMessage::Settings(InstanceSettingsMessage::Edit(edit))) => self.edit_instance(edit),
            LodestoneAppMessage::Instance(InstanceMessage::Settings(InstanceSettingsMessage::ResetSettings)) => self.ask_instance_reset(),
            LodestoneAppMessage::Instance(InstanceMessage::Versions(versions::Message::Move(release))) => self.review_move(release),
            LodestoneAppMessage::Instance(InstanceMessage::Versions(versions::Message::Record(release))) => self.record_release(release),
            LodestoneAppMessage::PackUpdate(message) => self.pack_update_message(message),
            LodestoneAppMessage::Instance(InstanceMessage::Settings(InstanceSettingsMessage::Reinstall)) => self.reinstall_instance(),
            LodestoneAppMessage::Instance(InstanceMessage::Settings(InstanceSettingsMessage::Migrate)) => self.migrate_shown_instance(),
            LodestoneAppMessage::InstanceSaved { instance, result } => self.instance_saved(instance, result),
            LodestoneAppMessage::InstanceResetAnswered { instance, confirmed } => self.instance_reset_answered(instance, confirmed),
            LodestoneAppMessage::SettingsSaved(result) => self.settings_saved(result),
            LodestoneAppMessage::VersionsPrefetched(result) => self.versions_prefetched(result),
            LodestoneAppMessage::AccountMenu(message) => self.account_menu(message),
            LodestoneAppMessage::ProfileChangeConfirmed(confirmed) => self.profile_change_confirmed(confirmed),
            LodestoneAppMessage::LocalDataAnswered(confirmed) => self.local_data_answered(confirmed),
            LodestoneAppMessage::CacheAnswered(confirmed) => self.cache_answered(confirmed),
            LodestoneAppMessage::CacheCleared(result) => self.cache_cleared(result),
            LodestoneAppMessage::ProfileChanged(result) => self.profile_changed(result),
            LodestoneAppMessage::Skins(message) => self.update_skins(message),
            LodestoneAppMessage::SkinsLoaded(scan) => {
                self.skins.set_scan(scan);
                self.previews_task()
            }
            LodestoneAppMessage::PreviewsReady(drawn) => {
                self.skins.set_previews(drawn);
                // The frame on show may still need drawing, so the next drawing starts now rather than at the next tick.
                self.previews_task()
            }
            LodestoneAppMessage::CapesLoaded(capes) => {
                self.skins.set_capes(capes);
                Task::none()
            }
            LodestoneAppMessage::ProfileRefreshed(result) => self.profile_refreshed(result),
            LodestoneAppMessage::SkinFileMoved(result) => self.skin_file_moved(result),
            LodestoneAppMessage::SpeedTick => {
                // After a pause the bytes moved while the clock was off are not one second's worth, so the meter starts again from
                // the total without taking a sample.
                let total = lodestone_net::bytes_received();
                let now = std::time::Instant::now();
                match self.speed_at.replace(now) {
                    Some(last) if now.duration_since(last) < std::time::Duration::from_secs(3) => self.speed.tick(total),
                    _ => self.speed.resume(total),
                }
                Task::none()
            }
            LodestoneAppMessage::ReinstallFinished { job, result } => self.reinstall_finished(job, result),
            // The page's game controls act on the instance it shows.
            LodestoneAppMessage::Instance(InstanceMessage::Launch) => self.current_game(GameMessage::Launch),
            LodestoneAppMessage::Instance(InstanceMessage::LaunchNew(id)) => self.launch_new_game(&id),
            LodestoneAppMessage::Instance(InstanceMessage::Kill) => self.current_game(GameMessage::Kill),
            LodestoneAppMessage::Instance(InstanceMessage::Restart) => self.current_game(GameMessage::Restart),
            // The Screenshots and Worlds tabs ask the root for their actions, and their results come back here.
            LodestoneAppMessage::Instance(InstanceMessage::Screenshots(screenshots::Message::Menu { path, action })) => {
                self.screenshot_action(path, action)
            }
            LodestoneAppMessage::Instance(InstanceMessage::Screenshots(screenshots::Message::DeleteAnswered { path, confirmed })) => {
                self.answer_screenshot_delete(path, confirmed)
            }
            LodestoneAppMessage::Instance(InstanceMessage::Screenshots(screenshots::Message::Deleted { path, result })) => {
                self.screenshot_deleted(path, result)
            }
            LodestoneAppMessage::Instance(InstanceMessage::Screenshots(screenshots::Message::Copied(result))) => self.screenshot_copied(result),
            LodestoneAppMessage::Instance(InstanceMessage::Screenshots(screenshots::Message::Opened(result))) => self.screenshot_opened(result),
            LodestoneAppMessage::Instance(InstanceMessage::Worlds(worlds::Message::Menu { path, action })) => {
                self.shown_world(|instance| WorldMessage::Menu { instance, path, action })
            }
            LodestoneAppMessage::Instance(InstanceMessage::Worlds(worlds::Message::Import)) => {
                self.shown_world(|instance| WorldMessage::Import { instance })
            }
            LodestoneAppMessage::Instance(InstanceMessage::Worlds(worlds::Message::OpenShared)) => {
                self.shown_world(|instance| WorldMessage::SharedOpen { instance })
            }
            LodestoneAppMessage::Instance(InstanceMessage::Worlds(worlds::Message::AddShared { index })) => {
                self.shown_world(|instance| WorldMessage::SharedAdd { instance, index })
            }
            LodestoneAppMessage::Instance(InstanceMessage::Worlds(worlds::Message::DeleteShared { index })) => {
                self.shown_world(|instance| WorldMessage::SharedDelete { instance, index })
            }
            LodestoneAppMessage::Instance(InstanceMessage::Worlds(worlds::Message::JoinServer(address))) => self.join_shown_server(address),
            LodestoneAppMessage::World(message) => self.world_message(message),
            LodestoneAppMessage::WorldPinsLoaded(rows) => self.world_pins_loaded(rows),
            LodestoneAppMessage::Worlds(WorldsMessage::World(message)) => self.world_message(message),
            LodestoneAppMessage::Worlds(WorldsMessage::Pick { menu, instance }) => {
                self.worlds.update(WorldsMessage::DismissMenu);
                self.picked_instance(menu, instance)
            }
            LodestoneAppMessage::Worlds(message) => {
                self.worlds.update(message);
                Task::none()
            }
            // The Mods tab's folder reads are checked against the platforms here, and its actions are carried out here. The packs'
            // platforms are read here too, for their chips.
            LodestoneAppMessage::Instance(InstanceMessage::Scanned { generation, files }) if generation == self.instance_page.generation() => {
                let apply = self
                    .instance_page
                    .update(InstanceMessage::Scanned { generation, files })
                    .map(LodestoneAppMessage::Instance);
                Task::batch([apply, self.mods_scanned(generation), self.packs_sources(generation)])
            }
            LodestoneAppMessage::Instance(InstanceMessage::TabSelected(tab)) => {
                let select = self
                    .instance_page
                    .update(InstanceMessage::TabSelected(tab))
                    .map(LodestoneAppMessage::Instance);
                let cloud = if tab == Tab::Cloud { self.open_cloud_tab() } else { Task::none() };
                Task::batch([select, self.mods_checks_due(), self.modgrade_due(), self.load_instance_activity(), cloud])
            }
            // An in-place update is writing the mods folder, so the mods cannot be switched or removed until it ends.
            LodestoneAppMessage::Instance(InstanceMessage::Mods(
                mods::Message::Toggle { .. } | mods::Message::Menu { .. } | mods::Message::UpdateAll,
            )) if self.shown_instance_updating() => self.alerts.show(Alert::warn(lang::t("pack_update.busy.working"))).discard(),
            LodestoneAppMessage::Instance(InstanceMessage::Mods(mods::Message::Open(file_name))) => self.mod_row_pressed(file_name),
            LodestoneAppMessage::Instance(InstanceMessage::Mods(mods::Message::Creator(file_name))) => self.mod_creator_pressed(&file_name),
            LodestoneAppMessage::Instance(InstanceMessage::Mods(mods::Message::GradeOpen(url))) => super::instances::open_source(url),
            LodestoneAppMessage::Instance(InstanceMessage::Mods(mods::Message::Toggle { file_name, enabled })) => self.mod_toggle(file_name, enabled),
            LodestoneAppMessage::Instance(InstanceMessage::Mods(mods::Message::Menu { file_name, action })) => {
                self.mod_menu_action(file_name, action)
            }
            LodestoneAppMessage::Instance(InstanceMessage::Mods(mods::Message::UpdateAll)) => self.update_all_mods(),
            LodestoneAppMessage::Instance(InstanceMessage::Mods(mods::Message::Snapshot)) => self.take_manual_snapshot(),
            LodestoneAppMessage::Instance(InstanceMessage::Snapshots(message)) => self.snapshots_page_message(message),
            LodestoneAppMessage::Snapshots(message) => self.snapshot_message(message),
            LodestoneAppMessage::Instance(InstanceMessage::Mods(mods::Message::Dialog(message))) if !message.is_local() => {
                self.mod_dialog_action(message)
            }
            LodestoneAppMessage::ModActions(message) => self.mod_actions_message(message),
            // The Files tab asks the root for whatever writes to the disk or the clipboard, and the answers come back here.
            LodestoneAppMessage::Instance(InstanceMessage::Browser(browser::Message::Request(request))) => self.file_request(request),
            LodestoneAppMessage::Files(message) => self.file_message(message),
            LodestoneAppMessage::DependencyConflict(conflict) => self.ask_dependency_conflict(conflict),
            LodestoneAppMessage::UnlockAnswered { id, confirmed } => self.unlock_answered(id, confirmed),
            LodestoneAppMessage::Instance(InstanceMessage::Cloud(message)) => self.cloud_tab(message),
            LodestoneAppMessage::Cloud(message) => self.cloud(message),
            LodestoneAppMessage::Instance(message) => self.instance_page.update(message).map(LodestoneAppMessage::Instance),
            LodestoneAppMessage::DatabaseReady(Ok(db)) => {
                info!("Launcher database ready");
                let sweep = downloads::sweep_partial_installs(db.clone(), self.paths.instances());
                // An in-place update that an earlier launch left unfinished is finished or rolled back, before the library loads.
                let settle = {
                    let (paths, db) = (self.paths.clone(), db.clone());
                    Task::future(async move {
                        for id in crate::app::install::update::recover(paths, db).await {
                            warn!("an update of instance {id} stopped before it committed, and was rolled back");
                        }
                    })
                    .discard()
                };
                // The Mods tab's index keeps its entries in the database's cache section from now on.
                crate::app::pages::instance::files::mod_index::attach(db.clone());
                self.db = Some(db);
                // The games a previous launcher left running are found through their pid files. Attaching
                // to them sets their state, and then the library loads.
                let reattach = Task::perform(
                    async { tokio::task::spawn_blocking(pidfile::load_live).await.unwrap_or_default() },
                    |records| LodestoneAppMessage::Game(GameMessage::Reattach(records)),
                );
                Task::batch([
                    sweep,
                    settle,
                    reattach,
                    self.load_shared(),
                    self.load_mod_sources(),
                    self.load_kept_checks(),
                    self.load_added_content(),
                    self.load_world_pins(),
                    self.load_cloud_links(),
                    self.load_notifications(),
                    self.portable_database_ready(),
                ])
            }
            LodestoneAppMessage::DatabaseReady(Err(error)) => {
                warn!("Launcher database unavailable: {error}");
                // Without the database the library, the installs and the settings cannot load, so the user is told where it is.
                let path = crate::app::paths::config_dir().map(|dir| dir.join("launcher.db")).unwrap_or_default();
                self.alerts
                    .show(Alert::error(lang::t_with(
                        "database.unavailable",
                        &[("path", path.display().to_string().as_str()), ("error", error.as_str())],
                    )))
                    .discard()
            }
            LodestoneAppMessage::InstancesLoaded(Ok(instances)) => {
                info!("Loaded {} instance(s)", instances.len());
                self.library.set_instances(instances);
                self.refresh_instance_page();
                // The update checks run once the library is known, and then on their clock.
                Task::batch([self.check_updates_if_due(), self.follow_at_start()])
            }
            LodestoneAppMessage::InstancesLoaded(Err(error)) => {
                warn!("Loading instances failed: {error}");
                Task::none()
            }
            LodestoneAppMessage::InstanceDeleteAnswered { instance, confirmed } => self.answer_instance_delete(instance, confirmed),
            LodestoneAppMessage::InstanceDeleted { instance, result } => self.instance_deleted(instance, result),
            LodestoneAppMessage::FolderOpened(result) => self.folder_opened(result),
            // Only `Navigate` exists today; when the page grows more
            // variants, add the delegation arm per the `pages` contract.
            LodestoneAppMessage::Settings(SettingsMessage::Navigate(page)) => self.navigate(page),
            LodestoneAppMessage::Settings(SettingsMessage::Save) => self.save_settings(),
            LodestoneAppMessage::Settings(SettingsMessage::Folder(kind, action)) => self.folder_message(kind, action),
            LodestoneAppMessage::FolderPicked { kind, folder } => self.folder_picked(kind, folder),
            LodestoneAppMessage::FolderAnswered { kind, folder, confirmed } => self.folder_answered(kind, folder, confirmed),
            LodestoneAppMessage::FolderMoved { kind, folder, result } => self.folder_moved(kind, folder, result),
            LodestoneAppMessage::Settings(SettingsMessage::ClearLocalData) => self.ask_clear_local_data(),
            LodestoneAppMessage::Settings(SettingsMessage::ClearCache) => self.ask_clear_cache(),
            LodestoneAppMessage::Settings(SettingsMessage::Account(action)) => match action {
                AccountAction::MakePrimary(index) => self.switch_account(index),
                AccountAction::SignOut(index) => self.remove_account(index),
                AccountAction::Add => self.add_account(),
            },
            LodestoneAppMessage::Settings(SettingsMessage::Lodestone(action)) => self
                .lodestone
                .update(lodestone_account::Message::Action(action))
                .map(LodestoneAppMessage::LodestoneAccount),
            LodestoneAppMessage::LodestoneAccount(message) => self.lodestone.update(message).map(LodestoneAppMessage::LodestoneAccount),
            LodestoneAppMessage::Settings(message) => self.settings.update(message).map(LodestoneAppMessage::Settings),
            // Every page's language picker routes through the same handler.
            LodestoneAppMessage::Login(LoginMessage::SelectLanguage(code)) => select_language(code),
            // Sign-in and account handling lives in `auth.rs`.
            LodestoneAppMessage::Login(message) => self.update_login(message),
            LodestoneAppMessage::Setup(message) => self.setup_message(message),
            LodestoneAppMessage::CredentialsSaved(result) => self.credentials_saved(result),
            LodestoneAppMessage::SidebarNav {
                group: NavGroup::Top,
                index: 0,
            } => self.navigate(Page::Library),
            LodestoneAppMessage::SidebarNav {
                group: NavGroup::Bottom,
                index: 0,
            } => self.navigate(Page::Settings),
            LodestoneAppMessage::SidebarNav { group, index } => {
                debug!("Sidebar nav item {group:?}#{index} has no page yet");
                Task::none()
            }
            LodestoneAppMessage::AppearanceReady(uuid, Ok(appearance)) => self.apply_appearance(appearance, uuid),
            LodestoneAppMessage::CachedAppearance(Some(appearance)) if self.face.is_none() => {
                let uuid = self.playing_uuid();
                self.apply_appearance(appearance, uuid)
            }
            LodestoneAppMessage::AccountFace(uuid, face) => self.account_face_loaded(uuid, face),
            LodestoneAppMessage::CachedAppearance(_) => Task::none(),
            LodestoneAppMessage::AppearanceReady(_, Err(error)) => {
                warn!("Player appearance unavailable: {error}");
                self.face = None;
                Task::none()
            }
            LodestoneAppMessage::ResizeProbe => {
                self.probe_step = self.probe_step.wrapping_add(1);
                const SIZES: [(f32, f32); 6] = [
                    (1200.0, 800.0),
                    (1920.0, 1080.0),
                    (1400.0, 900.0),
                    (1920.0, 1080.0),
                    (1000.0, 700.0),
                    (1920.0, 1080.0),
                ];
                let (w, h) = SIZES[(self.probe_step as usize - 1) % SIZES.len()];
                info!("PROBE resize #{} -> {}x{}", self.probe_step, w, h);
                let apply = match self.id {
                    Some(id) => window::resize(id, Size::new(w, h)),
                    None => Task::none(),
                };
                let tick = Task::perform(
                    async {
                        tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
                    },
                    |_| LodestoneAppMessage::ResizeProbe,
                );
                Task::batch([apply, tick])
            }
            LodestoneAppMessage::AuthProbeTick => {
                let auth = self.auth.clone();
                Task::perform(async move { auth.probe().await.map_err(|error| error.to_string()) }, |result| {
                    LodestoneAppMessage::AuthProbeResult(result)
                })
            }
            LodestoneAppMessage::AuthProbeResult(result) => {
                match &result {
                    Ok(probe) => debug!("Auth services reachable: {}ms", probe.delay_ms),
                    Err(error) => warn!("Auth services unreachable: {error}"),
                }
                self.auth_status = Some(result);
                Task::none()
            }
            // Answering resolves the task `Alerts::show` handed out.
            LodestoneAppMessage::Alert(message) => {
                self.alerts.update(message);
                Task::none()
            }
            LodestoneAppMessage::Game(message) => self.game_message(message),
            LodestoneAppMessage::SessionRefreshed(key, result) => self.session_refreshed(key, result),
            // Another launcher was started: this one shows its window, which may be minimized, and takes focus.
            // A close asked for by the window, or by the titlebar: a running game is asked about first.
            LodestoneAppMessage::CloseRequested(_) => self.close_requested(),
            LodestoneAppMessage::CloseAnswered(close) => self.close_answered(close),
            // The window opened with the trial's present mode, so the marker goes, off the UI thread.
            LodestoneAppMessage::PresentModeWorks => Task::future(async {
                let _ = tokio::task::spawn_blocking(super::present_mode::window_opened).await;
            })
            .discard(),
            LodestoneAppMessage::FocusRequested => match self.id {
                Some(id) => Task::batch([window::minimize(id, false), window::gain_focus(id)]),
                None => Task::none(),
            },
            LodestoneAppMessage::Perf(message) => {
                self.perf.update(message);
                Task::none()
            }
        }
    }

    /// Routes to `page` through the router's history.
    pub(super) fn navigate(&mut self, page: Page) -> Task<LodestoneAppMessage> {
        let from = self.router.current();
        if self.router.push(page) {
            info!("Navigated: {} → {}", from.title(), page.title());
            return self.open_page(page);
        }
        debug!("Navigation ignored: already on {}", page.title());
        Task::none()
    }

    /// Starts what `page` needs once it is on screen: its lists load, and its draft starts from the saved values.
    pub(super) fn open_page(&mut self, page: Page) -> Task<LodestoneAppMessage> {
        match page {
            // Opened from the sidebar, the page starts out with no instance to return to. The Mods tab's Add sets that again
            // once this navigation has run.
            Page::Discover => {
                self.discover.set_origin(None);
                self.open_discover()
            }
            Page::Worlds => self.open_worlds(),
            Page::News => self.open_news(),
            Page::Servers => self.open_servers(),
            Page::Skins => self.open_skins(),
            Page::Settings => self.open_settings(),
            Page::Library
            | Page::Login
            | Page::Setup
            | Page::Instance
            | Page::Resource(_)
            | Page::Creator(_)
            | Page::ServerPack
            | Page::Migrate
            | Page::Friends => Task::none(),
        }
    }

    /// Steps the Files tab of the shown instance through its folders, back or forward, when that tab is on screen and has a folder to
    /// step to. `None` means the page history should move instead.
    fn files_step(&mut self, forward: bool) -> Option<Task<LodestoneAppMessage>> {
        if self.router.current() != Page::Instance || self.instance_page.tab() != Tab::Files {
            return None;
        }
        let browser = self.instance_page.browser_mut();
        let stepped = if forward && browser.can_step_forward() {
            browser.step_forward()
        } else if !forward && browser.can_step_back() {
            browser.step_back()
        } else {
            return None;
        };
        Some(stepped.map(|message| LodestoneAppMessage::Instance(InstanceMessage::Browser(message))))
    }

    /// Loads the instance list from the database.
    pub(super) fn load_instances(&mut self) -> Task<LodestoneAppMessage> {
        let Some(db) = self.db.clone() else {
            return Task::none();
        };
        Task::perform(read_instances(db, self.paths.instances()), LodestoneAppMessage::InstancesLoaded)
    }

    /// Opens the Settings page: its lists load, and its draft starts from the saved values.
    pub(super) fn open_settings(&mut self) -> Task<LodestoneAppMessage> {
        self.settings.sync(&self.settings_values, &self.paths);
        self.settings.open().map(LodestoneAppMessage::Settings)
    }

    /// Commits the Settings page's draft. The values become the saved ones, the palette and the instance pages follow
    /// them, and the write runs in the background.
    pub(super) fn save_settings(&mut self) -> Task<LodestoneAppMessage> {
        let values = self.settings.commit();
        values.apply();
        self.settings_values = values.clone();
        self.library.set_hero_rule(values.hero);
        self.refresh_instance_page();
        // The Modgrade switch takes effect at once: off hides the badges, on asks about the shown mods.
        let grades = self.modgrade_due();
        let write = match self.settings_saves.request(SETTINGS_KEY, values) {
            Some(values) => write_settings(values),
            None => Task::none(),
        };
        Task::batch([write, grades])
    }

    /// Finishes a write of the settings. The newest values that arrived during it are written next. A failed write is
    /// logged, and the values stay as the page shows them.
    pub(super) fn settings_saved(&mut self, result: Result<(), String>) -> Task<LodestoneAppMessage> {
        if let Err(error) = &result {
            warn!("Saving the settings failed: {error}");
        }
        self.settings_saves.complete(&SETTINGS_KEY).map_or_else(Task::none, write_settings)
    }
}

/// The key the settings are saved under. There is one set of values, so one write at a time.
const SETTINGS_KEY: &str = "settings";

/// Writes the settings into the preferences, keeping the language and the Discover platform as the file has them.
fn write_settings(values: SettingsValues) -> Task<LodestoneAppMessage> {
    Task::perform(
        async move {
            match tokio::task::spawn_blocking(move || Preferences::update(|preferences| preferences.settings = values)).await {
                Ok(saved) => saved,
                Err(error) => Err(error.to_string()),
            }
        },
        LodestoneAppMessage::SettingsSaved,
    )
}

/// Makes `code` the active language, then saves the choice. The catalogue switches
/// at once, so the next view is already translated. The save runs on the blocking
/// pool and only logs a failure.
fn select_language(code: &'static str) -> Task<LodestoneAppMessage> {
    if !lang::set_active(code) {
        warn!("Language {code} is not bundled; keeping the current one");
        return Task::none();
    }
    let language = code.to_owned();
    Task::future(async move {
        match tokio::task::spawn_blocking(move || Preferences::update(|preferences| preferences.language = Some(language))).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => warn!("Saving the language choice failed: {error}"),
            Err(error) => warn!("Saving the language choice failed: {error}"),
        }
    })
    .discard()
}

/// Reads the instance rows, makes their file paths absolute, then counts each
/// instance's mods from its `mods/` folder, so the library card and the detail
/// page agree.
async fn read_instances(db: Database, instances_dir: PathBuf) -> Result<Vec<Instance>, String> {
    let _scope = perf::scope("io.instances");
    let mut instances = db.instances().await?;
    tokio::task::spawn_blocking(move || {
        for instance in &mut instances {
            instance.resolve_files(&instances_dir);
            instance.mod_count = files::count_mods(&instances_dir.join(&instance.directory_name)) as u32;
        }
        instances
    })
    .await
    .map_err(|error| error.to_string())
}
