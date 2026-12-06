use sqlx::sqlite::SqlitePoolOptions;

use super::*;

/// Opens an in-memory database with the migrations applied.
async fn connect() -> Database {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .expect("an in-memory database opens");
    sqlx::migrate!("./migrations").run(&pool).await.expect("the migrations apply");
    Database { pool }
}

fn row(instance: &str, run: i64, mod_key: &str, target: &str) -> ActivityRow {
    ActivityRow {
        instance: instance.to_owned(),
        run,
        mod_key: mod_key.to_owned(),
        jar: format!("{mod_key}.jar"),
        via: String::new(),
        kind: "file".to_owned(),
        operation: "read".to_owned(),
        target: target.to_owned(),
        count: 1,
        first_at: run,
        last_at: run,
    }
}

#[tokio::test]
async fn a_run_reads_back_for_its_mod_only() {
    let db = connect().await;
    db.record_activity("a", &[row("a", 10, "sodium", "/x"), row("a", 10, "jei", "/y")])
        .await
        .expect("the run is written");
    let rows = db.activity_of("a", "sodium").await.expect("the rows read");
    assert_eq!(rows, vec![row("a", 10, "sodium", "/x")]);
    assert!(db.activity_of("b", "sodium").await.expect("the rows read").is_empty());
}

#[tokio::test]
async fn the_same_access_written_again_replaces_its_totals() {
    let db = connect().await;
    db.record_activity("a", &[row("a", 10, "sodium", "/x")]).await.expect("written");
    let mut again = row("a", 10, "sodium", "/x");
    again.count = 7;
    db.record_activity("a", &[again.clone()]).await.expect("written");
    assert_eq!(db.activity_of("a", "sodium").await.expect("read"), vec![again]);
}

#[tokio::test]
async fn only_the_newest_runs_are_kept() {
    let db = connect().await;
    for run in 0..(RUNS_KEPT + 3) {
        db.record_activity("a", &[row("a", run, "sodium", "/x")]).await.expect("written");
    }
    db.record_activity("b", &[row("b", 0, "sodium", "/x")]).await.expect("written");
    let runs = db.activity_runs("a").await.expect("read");
    assert_eq!(runs.len() as i64, RUNS_KEPT);
    assert_eq!(runs.first(), Some(&(RUNS_KEPT + 2)));
    assert_eq!(runs.last(), Some(&3));
    // Another instance's runs are not counted against this one's.
    assert_eq!(db.activity_runs("b").await.expect("read"), vec![0]);
}

#[tokio::test]
async fn clearing_a_mod_leaves_the_others() {
    let db = connect().await;
    db.record_activity("a", &[row("a", 1, "sodium", "/x"), row("a", 1, "jei", "/y")])
        .await
        .expect("written");
    db.clear_activity_of("a", "sodium").await.expect("cleared");
    assert!(db.activity_of("a", "sodium").await.expect("read").is_empty());
    assert_eq!(db.activity_of("a", "jei").await.expect("read").len(), 1);
}

#[tokio::test]
async fn an_instance_reads_and_clears_every_mod_at_once() {
    let db = connect().await;
    db.record_activity("a", &[row("a", 1, "sodium", "/x"), row("a", 1, "jei", "/y")])
        .await
        .expect("written");
    db.record_activity("b", &[row("b", 1, "jei", "/y")]).await.expect("written");
    assert_eq!(db.activity_of_instance("a").await.expect("read").len(), 2);
    db.clear_activity_of_instance("a").await.expect("cleared");
    assert!(db.activity_of_instance("a").await.expect("read").is_empty());
    assert_eq!(db.activity_of_instance("b").await.expect("read").len(), 1);
}
