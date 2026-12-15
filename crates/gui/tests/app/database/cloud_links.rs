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

#[tokio::test]
async fn a_link_saves_replaces_and_is_forgotten() {
    let db = connect().await;
    let link = CloudLink::new("local".into(), 7, LinkRole::Editor, "Pack".into(), 100);
    db.save_cloud_link(&link).await.unwrap();
    assert_eq!(db.cloud_links().await.unwrap(), vec![link.clone()]);

    let synced = link.synced(12, 200);
    db.save_cloud_link(&synced).await.unwrap();
    assert_eq!(db.cloud_links().await.unwrap(), vec![synced]);

    db.forget_cloud_link("local").await.unwrap();
    assert!(db.cloud_links().await.unwrap().is_empty());
}

#[tokio::test]
async fn deleting_the_instance_drops_its_link() {
    let db = connect().await;
    db.save_cloud_link(&CloudLink::new("gone".into(), 1, LinkRole::Owner, "Pack".into(), 1))
        .await
        .unwrap();
    db.delete_instance("gone").await.unwrap();
    assert!(db.cloud_links().await.unwrap().is_empty());
}
