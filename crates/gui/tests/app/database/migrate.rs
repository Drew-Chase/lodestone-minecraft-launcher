use super::*;
use crate::app::pages::library::instance::{Loader, fixture};
use sqlx::sqlite::SqlitePoolOptions;

async fn connect_in_memory() -> Database {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .expect("in-memory db opens");
    sqlx::migrate!("./migrations").run(&pool).await.expect("migrations apply");
    Database { pool }
}

fn source(file_name: &str) -> ModSource {
    ModSource {
        instance: "i".to_string(),
        platform: "modrinth".to_string(),
        project_id: "P".to_string(),
        version_id: "v".to_string(),
        version_number: None,
        name: "Mod".to_string(),
        file_name: file_name.to_string(),
        sha1: None,
    }
}

#[tokio::test]
async fn a_commit_moves_the_game_and_the_records_and_keeps_the_pack_release() {
    let db = connect_in_memory().await;
    let mut instance = fixture("i", "Pack", Loader::Fabric);
    instance.source_version = Some("1.0".to_string());
    db.insert_instance_with_files(&instance, &[source("old.jar"), source("kept.jar")], &[])
        .await
        .expect("inserted");

    let mut moved = instance.clone();
    moved.mc_version = "1.21.4".to_string();
    moved.loader_version = Some("0.17".to_string());
    moved.source_version = None;
    db.commit_migration(&moved, &["old.jar".to_string()], &[source("new.jar")], "token")
        .await
        .expect("committed");

    let row = db.instances().await.expect("rows").remove(0);
    assert_eq!((row.mc_version.as_str(), row.loader_version.as_deref()), ("1.21.4", Some("0.17")));
    assert_eq!(row.source_version.as_deref(), Some("1.0"));
    let mut names: Vec<String> = db
        .mod_sources_of("i")
        .await
        .expect("records")
        .into_iter()
        .map(|record| record.file_name)
        .collect();
    names.sort();
    assert_eq!(names, ["kept.jar", "new.jar"]);
    assert_eq!(
        db.committed_pack_updates().await.expect("tokens").get("i").map(String::as_str),
        Some("token")
    );
}
