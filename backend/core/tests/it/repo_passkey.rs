use gripsou_core::repo::passkey::{
    credential_ids, delete, find, insert, list, record_use, rename, stored,
};
use gripsou_core::testkit::seed_user_email;
use sqlx::PgPool;

fn pk(n: u8) -> serde_json::Value {
    serde_json::json!({ "n": n })
}

#[gripsou_core::testkit::db_test]
async fn insert_list_find_and_scope(pool: PgPool) {
    let a = seed_user_email(&pool, "a@t.local").await;
    let b = seed_user_email(&pool, "b@t.local").await;
    let first = insert(&pool, a, &[1], &pk(1), "Firefox on Linux")
        .await
        .unwrap()
        .unwrap();
    let second = insert(&pool, a, &[2], &pk(2), "Safari on iOS")
        .await
        .unwrap()
        .unwrap();
    insert(&pool, b, &[3], &pk(3), "B").await.unwrap().unwrap();
    assert!(
        insert(&pool, b, &[1], &pk(9), "dup")
            .await
            .unwrap()
            .is_none()
    );

    let rows = list(&pool, a).await.unwrap();
    assert_eq!(
        rows.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![second.id, first.id]
    );
    assert!(rows.iter().all(|r| r.last_used_at.is_none()));
    assert_eq!(credential_ids(&pool, a).await.unwrap().len(), 2);
    assert_eq!(stored(&pool, a).await.unwrap().len(), 2);

    assert_eq!(find(&pool, a, &[1]).await.unwrap().unwrap().passkey, pk(1));
    assert!(
        find(&pool, b, &[1]).await.unwrap().is_none(),
        "another user's credential"
    );
}

#[gripsou_core::testkit::db_test]
async fn record_use_rename_delete(pool: PgPool) {
    let a = seed_user_email(&pool, "a@t.local").await;
    let b = seed_user_email(&pool, "b@t.local").await;
    let row = insert(&pool, a, &[1], &pk(1), "old")
        .await
        .unwrap()
        .unwrap();

    record_use(&pool, row.id, &pk(2)).await.unwrap();
    assert_eq!(find(&pool, a, &[1]).await.unwrap().unwrap().passkey, pk(2));
    assert!(list(&pool, a).await.unwrap()[0].last_used_at.is_some());

    assert!(!rename(&pool, b, row.id, "theirs").await.unwrap());
    assert!(rename(&pool, a, row.id, "new").await.unwrap());
    assert_eq!(list(&pool, a).await.unwrap()[0].name, "new");

    assert!(!delete(&pool, b, row.id).await.unwrap());
    assert!(delete(&pool, a, row.id).await.unwrap());
    assert!(list(&pool, a).await.unwrap().is_empty());
}
