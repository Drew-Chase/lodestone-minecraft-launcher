//! The mod activity log: what each mod touched in each monitored run (see `app/activity`). A run's rows are written once,
//! after the game exits, and only the newest [`RUNS_KEPT`] runs of an instance are kept.

use sqlx::Row;

use super::Database;

/// How many monitored runs of one instance are kept. Older runs are removed as new ones land.
pub const RUNS_KEPT: i64 = 20;

/// One distinct access by one mod in one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityRow {
    pub instance: String,
    /// When the run started, in milliseconds since the Unix epoch.
    pub run: i64,
    pub mod_key: String,
    /// The mod's jar file name when the run was read.
    pub jar: String,
    /// The mod the access went through, when this mod only called into it. Empty when the mod made it itself.
    pub via: String,
    pub kind: String,
    pub operation: String,
    pub target: String,
    pub count: i64,
    pub first_at: i64,
    pub last_at: i64,
}

impl Database {
    /// Writes one run's rows, replacing any it had, and then drops the instance's runs past the newest [`RUNS_KEPT`].
    pub async fn record_activity(&self, instance: &str, rows: &[ActivityRow]) -> Result<(), String> {
        let mut transaction = self.pool.begin().await.map_err(|error| error.to_string())?;
        for row in rows {
            sqlx::query(
                "INSERT OR REPLACE INTO mod_activity \
                 (instance_id, run_started_at, mod_key, jar, via, kind, operation, target, count, first_at, last_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&row.instance)
            .bind(row.run)
            .bind(&row.mod_key)
            .bind(&row.jar)
            .bind(&row.via)
            .bind(&row.kind)
            .bind(&row.operation)
            .bind(&row.target)
            .bind(row.count)
            .bind(row.first_at)
            .bind(row.last_at)
            .execute(&mut *transaction)
            .await
            .map_err(|error| error.to_string())?;
        }
        sqlx::query(
            "DELETE FROM mod_activity WHERE instance_id = ? AND run_started_at NOT IN \
             (SELECT DISTINCT run_started_at FROM mod_activity WHERE instance_id = ? ORDER BY run_started_at DESC LIMIT ?)",
        )
        .bind(instance)
        .bind(instance)
        .bind(RUNS_KEPT)
        .execute(&mut *transaction)
        .await
        .map_err(|error| error.to_string())?;
        transaction.commit().await.map_err(|error| error.to_string())
    }

    /// Every kept row of the mod `mod_key` in `instance`, newest run first.
    pub async fn activity_of(&self, instance: &str, mod_key: &str) -> Result<Vec<ActivityRow>, String> {
        let rows = sqlx::query(
            "SELECT run_started_at, jar, via, kind, operation, target, count, first_at, last_at FROM mod_activity \
             WHERE instance_id = ? AND mod_key = ? ORDER BY run_started_at DESC",
        )
        .bind(instance)
        .bind(mod_key)
        .fetch_all(&self.pool)
        .await
        .map_err(|error| error.to_string())?;
        Ok(rows
            .into_iter()
            .map(|row| ActivityRow {
                instance: instance.to_owned(),
                run: row.get("run_started_at"),
                mod_key: mod_key.to_owned(),
                jar: row.get("jar"),
                via: row.get("via"),
                kind: row.get("kind"),
                operation: row.get("operation"),
                target: row.get("target"),
                count: row.get("count"),
                first_at: row.get("first_at"),
                last_at: row.get("last_at"),
            })
            .collect())
    }

    /// Every kept row of every mod in `instance`, newest run first.
    pub async fn activity_of_instance(&self, instance: &str) -> Result<Vec<ActivityRow>, String> {
        let rows = sqlx::query(
            "SELECT run_started_at, mod_key, jar, via, kind, operation, target, count, first_at, last_at FROM mod_activity \
             WHERE instance_id = ? ORDER BY run_started_at DESC",
        )
        .bind(instance)
        .fetch_all(&self.pool)
        .await
        .map_err(|error| error.to_string())?;
        Ok(rows
            .into_iter()
            .map(|row| ActivityRow {
                instance: instance.to_owned(),
                run: row.get("run_started_at"),
                mod_key: row.get("mod_key"),
                jar: row.get("jar"),
                via: row.get("via"),
                kind: row.get("kind"),
                operation: row.get("operation"),
                target: row.get("target"),
                count: row.get("count"),
                first_at: row.get("first_at"),
                last_at: row.get("last_at"),
            })
            .collect())
    }

    /// Forgets what every mod did in `instance`.
    pub async fn clear_activity_of_instance(&self, instance: &str) -> Result<(), String> {
        sqlx::query("DELETE FROM mod_activity WHERE instance_id = ?")
            .bind(instance)
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    /// The monitored runs kept for `instance`, newest first, in milliseconds since the Unix epoch.
    pub async fn activity_runs(&self, instance: &str) -> Result<Vec<i64>, String> {
        let rows = sqlx::query("SELECT DISTINCT run_started_at FROM mod_activity WHERE instance_id = ? ORDER BY run_started_at DESC")
            .bind(instance)
            .fetch_all(&self.pool)
            .await
            .map_err(|error| error.to_string())?;
        Ok(rows.into_iter().map(|row| row.get("run_started_at")).collect())
    }

    /// Forgets what the mod `mod_key` did in `instance`, in every run.
    pub async fn clear_activity_of(&self, instance: &str, mod_key: &str) -> Result<(), String> {
        sqlx::query("DELETE FROM mod_activity WHERE instance_id = ? AND mod_key = ?")
            .bind(instance)
            .bind(mod_key)
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
#[path = "../../../tests/app/database/activity.rs"]
mod tests;
