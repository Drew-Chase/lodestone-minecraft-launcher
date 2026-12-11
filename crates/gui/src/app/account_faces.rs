//! The face of every Microsoft account the launcher keeps, for the account menu, Settings › Accounts and the instance
//! account picker. The face of the account that plays comes from its appearance, as the sidebar's always has. The others
//! come from the appearance kept on disk for each account, and an account with no kept copy reads its public skin from
//! Mojang's sessionserver, which needs no sign-in, so no refresh token is spent.

use iced::Task;
use iced::widget::image::Handle;
use lodestone_minecraft_authentication::Authentication;
use tracing::warn;

use crate::app::appearance_cache;
use crate::app::face;
use crate::app::pages::skins::Appearance;
use crate::app::storage::StoredAccount;

use super::{Account, LodestoneAppMessage, LodestoneLauncher};

impl LodestoneLauncher {
    /// Loads the face of every kept Microsoft account but the one that plays, whose face comes from its own appearance. Each
    /// account's face arrives on its own as `AccountFace`.
    pub(super) fn kept_faces_task(&self) -> Task<LodestoneAppMessage> {
        let playing = self.playing_uuid();
        let tasks = self
            .credentials
            .accounts
            .iter()
            .filter_map(|account| match account {
                StoredAccount::Microsoft(microsoft) => microsoft.uuid.clone(),
                StoredAccount::Offline { .. } => None,
            })
            .filter(|uuid| !uuid.is_empty() && Some(uuid.as_str()) != playing.as_deref())
            .map(|uuid| {
                let auth = self.auth.clone();
                Task::perform(
                    async move {
                        let face = kept_face(&auth, &uuid).await;
                        (uuid, face)
                    },
                    |(uuid, face)| LodestoneAppMessage::AccountFace(uuid, face),
                )
            });
        Task::batch(tasks)
    }

    /// A kept account's face arrived. A face already shown wins, since it came from a fresher appearance.
    pub(super) fn account_face_loaded(&mut self, uuid: String, face: Option<Vec<u8>>) -> Task<LodestoneAppMessage> {
        if let Some(rgba) = face {
            self.account_faces.entry(uuid).or_insert_with(|| avatar_handle(rgba));
        }
        Task::none()
    }

    /// The face of `account`, when it is a Microsoft account whose face is loaded.
    pub(super) fn face_of(&self, account: &StoredAccount) -> Option<Handle> {
        match account {
            StoredAccount::Microsoft(microsoft) => microsoft.uuid.as_ref().and_then(|uuid| self.account_faces.get(uuid)).cloned(),
            StoredAccount::Offline { .. } => None,
        }
    }

    /// Forgets the face of `account`, which was signed out.
    pub(super) fn forget_face(&mut self, account: &StoredAccount) {
        if let StoredAccount::Microsoft(microsoft) = account
            && let Some(uuid) = &microsoft.uuid
        {
            self.account_faces.remove(uuid);
        }
    }

    /// The uuid of the Microsoft account that plays, when one does.
    pub(super) fn playing_uuid(&self) -> Option<String> {
        match &self.account {
            Some(Account::Microsoft { session }) if !session.profile.id.is_empty() => Some(session.profile.id.clone()),
            _ => None,
        }
    }
}

/// The 40px avatar handle for a face's expanded RGBA.
pub(super) fn avatar_handle(rgba: Vec<u8>) -> Handle {
    Handle::from_rgba(face::AVATAR_SIZE as u32, face::AVATAR_SIZE as u32, rgba)
}

/// The expanded avatar RGBA of a skin PNG.
pub(super) fn avatar_rgba(skin_png: &[u8]) -> Option<Vec<u8>> {
    face::face_from_skin_png(skin_png).and_then(|helm| face::expanded_avatar(&helm))
}

/// The face of the account `uuid`: from the appearance kept on disk, or else from its public skin, which is then kept so the
/// next start needs no network. Decoding runs on the blocking pool.
async fn kept_face(auth: &Authentication, uuid: &str) -> Option<Vec<u8>> {
    let key = uuid.to_string();
    let kept = tokio::task::spawn_blocking(move || appearance_cache::load(&key)).await.ok().flatten();
    let appearance = match kept {
        Some(appearance) => appearance,
        None => match public_appearance(auth, uuid).await {
            Ok(appearance) => {
                let (key, copy) = (uuid.to_string(), appearance.clone());
                if let Ok(Err(error)) = tokio::task::spawn_blocking(move || appearance_cache::store(&key, &copy)).await {
                    warn!("Keeping the appearance of {uuid} on disk failed: {error}");
                }
                appearance
            }
            Err(error) => {
                warn!("The skin of account {uuid} could not be read: {error}");
                return None;
            }
        },
    };
    tokio::task::spawn_blocking(move || avatar_rgba(&appearance.skin_png))
        .await
        .ok()
        .flatten()
}

/// The appearance the player `uuid` shows everyone: their skin (or the vanilla Steve) and the cape they wear.
async fn public_appearance(auth: &Authentication, uuid: &str) -> Result<Appearance, String> {
    let textures = auth.public_textures(uuid).await.map_err(|error| error.to_string())?;
    let skin_png = match &textures.skin_url {
        Some(url) => auth.fetch_skin(url).await,
        None => auth.fetch_default_steve_face().await,
    }
    .map_err(|error| error.to_string())?;
    let cape_png = match &textures.cape_url {
        Some(url) => Some(auth.fetch_skin(url).await.map_err(|error| error.to_string())?),
        None => None,
    };
    Ok(Appearance {
        skin_png,
        cape_png,
        slim: textures.slim,
    })
}
