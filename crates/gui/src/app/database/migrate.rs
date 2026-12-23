//! The database side of a migration to another Minecraft version: one transaction that moves the instance's row and its mod records.

use super::{Database, delete_jar, write_mod_sources};
use crate::app::pages::library::instance::Instance;
use crate::app::shared_library::ModSource;

impl Database {
    /// Commits a migration. The instance's row moves to the game it now runs, `removed_jars` lose their records, `sources` are
    /// recorded, and the update check kept for the old version is dropped. The modpack release and its file list stay, since the pack
    /// itself did not change. `token` names the migration in the table an in-place pack update uses, so a launch can tell it committed.
    pub async fn commit_migration(&self, instance: &Instance, removed_jars: &[String], sources: &[ModSource], token: &str) -> Result<(), String> {
        let mut transaction = self.pool.begin().await.map_err(|error| error.to_string())?;
        sqlx::query(
            "UPDATE instances SET mc_version = ?, loader = ?, loader_version = ?, version_id = ?, java_component = ?, mod_count = ? WHERE id = ?",
        )
        .bind(&instance.mc_version)
        .bind(instance.loader.to_db())
        .bind(&instance.loader_version)
        .bind(&instance.version_id)
        .bind(&instance.java_component)
        .bind(i64::from(instance.mod_count))
        .bind(&instance.id)
        .execute(&mut *transaction)
        .await
        .map_err(|error| error.to_string())?;
        for file_name in removed_jars {
            delete_jar(&mut transaction, &instance.id, file_name).await?;
        }
        write_mod_sources(&mut transaction, sources).await?;
        sqlx::query("DELETE FROM mod_update_checks WHERE instance_id = ?")
            .bind(&instance.id)
            .execute(&mut *transaction)
            .await
            .map_err(|error| error.to_string())?;
        sqlx::query("INSERT OR REPLACE INTO pack_commits (instance_id, token) VALUES (?, ?)")
            .bind(&instance.id)
            .bind(token)
            .execute(&mut *transaction)
            .await
            .map_err(|error| error.to_string())?;
        transaction.commit().await.map_err(|error| error.to_string())
    }
}

#[cfg(test)]
#[path = "../../../tests/app/database/migrate.rs"]
mod tests;
