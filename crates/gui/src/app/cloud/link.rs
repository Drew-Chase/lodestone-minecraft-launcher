//! An instance's link to its cloud copy, and how the two stand against each other.

use lodestone_api::model::Role;

/// What this computer may do with the cloud copy it links to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkRole {
    /// Pushes new versions and merges requests.
    Owner,
    /// Pulls, and proposes changes through requests.
    Editor,
    /// Pulls.
    Viewer,
}

impl LinkRole {
    pub fn from_db(value: &str) -> Self {
        match value {
            "owner" => LinkRole::Owner,
            "editor" => LinkRole::Editor,
            _ => LinkRole::Viewer,
        }
    }

    pub fn as_db(self) -> &'static str {
        match self {
            LinkRole::Owner => "owner",
            LinkRole::Editor => "editor",
            LinkRole::Viewer => "viewer",
        }
    }

    /// The role the API answered. One this launcher does not know reads as a viewer, which may only pull.
    pub fn from_api(role: Role) -> Self {
        match role {
            Role::Owner => LinkRole::Owner,
            Role::Editor => LinkRole::Editor,
            Role::Viewer | Role::Unknown => LinkRole::Viewer,
        }
    }

    /// True for the owner, the only role that writes the main line.
    pub fn pushes(self) -> bool {
        self == LinkRole::Owner
    }

    /// True for the roles that open requests: the owner may too, but pushes instead.
    pub fn proposes(self) -> bool {
        self == LinkRole::Editor
    }
}

/// One instance's link, as the `cloud_links` table keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudLink {
    pub instance_id: String,
    pub cloud_id: u64,
    pub role: LinkRole,
    /// The cloud instance's name when it was last seen.
    pub name: String,
    /// The version this computer last pushed or pulled, which a push names as its base.
    pub base_version_id: Option<u64>,
    /// When that happened, in Unix seconds.
    pub last_synced_at: Option<i64>,
    pub linked_at: i64,
}

impl CloudLink {
    /// A new link of `instance_id` to the cloud instance `cloud_id`, never synced.
    pub fn new(instance_id: String, cloud_id: u64, role: LinkRole, name: String, now: i64) -> Self {
        Self {
            instance_id,
            cloud_id,
            role,
            name,
            base_version_id: None,
            last_synced_at: None,
            linked_at: now,
        }
    }

    /// The link after a push or a pull landed `version` at `now`.
    pub fn synced(&self, version: u64, now: i64) -> Self {
        Self {
            base_version_id: Some(version),
            last_synced_at: Some(now),
            ..self.clone()
        }
    }
}

/// How a linked instance stands against its cloud copy's latest version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// The cloud copy has no version yet.
    Empty,
    /// This computer has the latest version.
    UpToDate,
    /// The cloud copy has a newer version than this computer last synced.
    Behind,
}

/// How `base` (what this computer last synced) stands against the cloud copy's `latest` version.
pub fn standing(base: Option<u64>, latest: Option<u64>) -> Standing {
    match latest {
        None => Standing::Empty,
        Some(latest) if base == Some(latest) => Standing::UpToDate,
        Some(_) => Standing::Behind,
    }
}

#[cfg(test)]
#[path = "../../../tests/app/cloud/link.rs"]
mod tests;
