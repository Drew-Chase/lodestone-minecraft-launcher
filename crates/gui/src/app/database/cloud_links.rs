//! The `cloud_links` table: which cloud instance each local instance pushes to or mirrors, and the version it last synced.

use sqlx::Row;

use super::Database;
use crate::app::cloud::link::{CloudLink, LinkRole};

impl Database {
    /// Every link.
    pub async fn cloud_links(&self) -> Result<Vec<CloudLink>, String> {
        let rows = sqlx::query("SELECT instance_id, cloud_id, role, name, base_version_id, last_synced_at, linked_at FROM cloud_links")
            .fetch_all(&self.pool)
            .await
            .map_err(|error| error.to_string())?;
        Ok(rows
            .into_iter()
            .map(|row| CloudLink {
                instance_id: row.get("instance_id"),
                cloud_id: row.get::<i64, _>("cloud_id") as u64,
                role: LinkRole::from_db(&row.get::<String, _>("role")),
                name: row.get("name"),
                base_version_id: row.get::<Option<i64>, _>("base_version_id").map(|id| id as u64),
                last_synced_at: row.get("last_synced_at"),
                linked_at: row.get("linked_at"),
            })
            .collect())
    }

    /// Writes `link`, replacing the instance's earlier one.
    pub async fn save_cloud_link(&self, link: &CloudLink) -> Result<(), String> {
        sqlx::query(
            "INSERT OR REPLACE INTO cloud_links (instance_id, cloud_id, role, name, base_version_id, last_synced_at, linked_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&link.instance_id)
        .bind(link.cloud_id as i64)
        .bind(link.role.as_db())
        .bind(&link.name)
        .bind(link.base_version_id.map(|id| id as i64))
        .bind(link.last_synced_at)
        .bind(link.linked_at)
        .execute(&self.pool)
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
    }

    /// Removes the instance's link. Its files stay as they are.
    pub async fn forget_cloud_link(&self, instance_id: &str) -> Result<(), String> {
        sqlx::query("DELETE FROM cloud_links WHERE instance_id = ?")
            .bind(instance_id)
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
#[path = "../../../tests/app/database/cloud_links.rs"]
mod tests;
