use sqlx::sqlite::SqlitePoolOptions;

use super::*;

async fn connect() -> Database {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .expect("an in-memory database opens");
    sqlx::migrate!("./migrations").run(&pool).await.expect("the migrations apply");
    Database { pool }
}

fn answer(query: &str, found: bool) -> Answer {
    Answer {
        query: query.to_owned(),
        found,
        project: None,
        malware_on_this_platform: None,
        file: None,
    }
}

#[tokio::test]
async fn answers_read_back_until_they_are_older_than_asked() {
    let db = connect().await;
    db.save_modgrade_answers(&[answer("modrinth:A", true), answer("sha1:b", false)], 100)
        .await
        .expect("saved");
    let keys = vec!["modrinth:A".to_owned(), "sha1:b".to_owned(), "curseforge:1".to_owned()];
    let fresh = db.modgrade_answers(&keys, 50).await.expect("read");
    assert_eq!(fresh.len(), 2);
    assert!(!fresh["sha1:b"].found);
    assert!(db.modgrade_answers(&keys, 101).await.expect("read").is_empty());
}

#[tokio::test]
async fn clearing_the_mod_caches_empties_the_answers() {
    let db = connect().await;
    db.save_modgrade_answers(&[answer("modrinth:A", true)], 100).await.expect("saved");
    db.clear_mod_caches().await.expect("cleared");
    assert!(db.modgrade_answers(&["modrinth:A".to_owned()], 0).await.expect("read").is_empty());
}
