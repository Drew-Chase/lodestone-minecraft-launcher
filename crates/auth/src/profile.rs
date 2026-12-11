//! The wire shape of the Minecraft profile, and how it becomes a [`Profile`].
//!
//! Mojang lists every skin and cape the player has, each marked `ACTIVE` or `INACTIVE`.

use serde::Deserialize;

use crate::session::{Cape, Profile};

/// The state Mojang gives the skin or cape in use.
const ACTIVE: &str = "ACTIVE";

/// A skin entry of the profile.
#[derive(Debug, Deserialize)]
pub(crate) struct SkinEntry {
    pub(crate) state: String,
    pub(crate) url: String,
    /// `CLASSIC` or `SLIM`.
    #[serde(default)]
    pub(crate) variant: String,
}

/// A cape entry of the profile.
#[derive(Debug, Deserialize)]
pub(crate) struct CapeEntry {
    pub(crate) id: String,
    pub(crate) state: String,
    pub(crate) url: String,
    /// The cape's name.
    #[serde(default)]
    pub(crate) alias: String,
}

/// The Minecraft profile payload, as `/minecraft/profile` and the skin and cape changes answer it.
#[derive(Debug, Deserialize)]
pub(crate) struct ProfileResponse {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) skins: Option<Vec<SkinEntry>>,
    pub(crate) capes: Option<Vec<CapeEntry>>,
}

impl ProfileResponse {
    /// The profile the payload describes: the active skin's texture and model, and every cape with the worn one marked.
    pub(crate) fn into_profile(self) -> Profile {
        let active_skin = self.skins.unwrap_or_default().into_iter().find(|skin| skin.state == ACTIVE);
        let skin_url = active_skin.as_ref().map(|skin| skin.url.clone());
        let slim = active_skin.is_some_and(|skin| skin.variant == "SLIM");
        let capes = self
            .capes
            .unwrap_or_default()
            .into_iter()
            .map(|cape| Cape {
                active: cape.state == ACTIVE,
                id: cape.id,
                name: cape.alias,
                url: cape.url,
            })
            .collect();
        Profile {
            id: self.id,
            name: self.name,
            skin_url,
            slim,
            capes,
        }
    }
}

/// The textures a player shows everyone, as the sessionserver reports them. No sign-in is needed to read them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicTextures {
    /// The skin's texture URL. `None` when the player wears the default skin.
    pub skin_url: Option<String>,
    /// Whether the skin uses the slim (3-pixel arm) model.
    pub slim: bool,
    /// The texture URL of the cape the player wears, when they wear one.
    pub cape_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TexturesPayload {
    #[serde(default)]
    textures: Textures,
}

#[derive(Debug, Default, Deserialize)]
struct Textures {
    #[serde(rename = "SKIN")]
    skin: Option<Texture>,
    #[serde(rename = "CAPE")]
    cape: Option<Texture>,
}

#[derive(Debug, Deserialize)]
struct Texture {
    url: String,
    #[serde(default)]
    metadata: Option<TextureMetadata>,
}

#[derive(Debug, Deserialize)]
struct TextureMetadata {
    #[serde(default)]
    model: String,
}

/// Reads the decoded `textures` property of a sessionserver profile.
pub(crate) fn parse_textures(decoded: &str) -> Result<PublicTextures, serde_json::Error> {
    let payload: TexturesPayload = serde_json::from_str(decoded)?;
    let slim = payload
        .textures
        .skin
        .as_ref()
        .and_then(|skin| skin.metadata.as_ref())
        .is_some_and(|metadata| metadata.model == "slim");
    Ok(PublicTextures {
        skin_url: payload.textures.skin.map(|skin| skin.url),
        slim,
        cape_url: payload.textures.cape.map(|cape| cape.url),
    })
}
