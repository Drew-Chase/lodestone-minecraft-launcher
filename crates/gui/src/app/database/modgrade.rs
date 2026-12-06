//! Modgrade's answers, kept per value asked about (see `app/modgrade.rs`). A cache: Clear cache empties it.

use std::collections::HashMap;

use lodestone_modgrade::Answer;
use sqlx::Row;

use super::Database;

impl Database {
    /// The kept answers for `queries` that were fetched at or after `since` (seconds since the Unix epoch), by query. An
    /// answer that no longer reads is left out, so it is asked for again.
    pub async fn modgrade_answers(&self, queries: &[String], since: i64) -> Result<HashMap<String, Answer>, String> {
        let mut answers = HashMap::new();
        // SQLite caps the parameters of one statement, so the queries go in slices.
        for slice in queries.chunks(400) {
            let marks = vec!["?"; slice.len()].join(",");
            let sql = format!("SELECT query, answer FROM cache_modgrade WHERE fetched_at >= ? AND query IN ({marks})");
            let mut statement = sqlx::query(&sql).bind(since);
            for query in slice {
                statement = statement.bind(query);
            }
            let rows = statement.fetch_all(&self.pool).await.map_err(|error| error.to_string())?;
            for row in rows {
                let text: String = row.get("answer");
                if let Ok(answer) = serde_json::from_str::<Answer>(&text) {
                    answers.insert(row.get("query"), answer);
                }
            }
        }
        Ok(answers)
    }

    /// Keeps `answers`, fetched at `fetched_at` (seconds since the Unix epoch), replacing any kept for the same queries.
    pub async fn save_modgrade_answers(&self, answers: &[Answer], fetched_at: i64) -> Result<(), String> {
        let mut transaction = self.pool.begin().await.map_err(|error| error.to_string())?;
        for answer in answers {
            let text = serde_json::to_string(answer).map_err(|error| error.to_string())?;
            sqlx::query("INSERT OR REPLACE INTO cache_modgrade (query, answer, fetched_at) VALUES (?, ?, ?)")
                .bind(&answer.query)
                .bind(text)
                .bind(fetched_at)
                .execute(&mut *transaction)
                .await
                .map_err(|error| error.to_string())?;
        }
        transaction.commit().await.map_err(|error| error.to_string())
    }
}

#[cfg(test)]
#[path = "../../../tests/app/database/modgrade.rs"]
mod tests;
