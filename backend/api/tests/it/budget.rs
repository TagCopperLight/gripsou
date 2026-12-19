use axum::http::StatusCode;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::kit::{self, decimal};

struct Member {
    id: Uuid,
    account: Uuid,
    token: String,
}

async fn seed_user(pool: &PgPool) -> Member {
    let id = gripsou_core::testkit::seed_user(pool).await;
    let account: Uuid = sqlx::query_scalar(
        "with c as (insert into connection (user_id, provider_key, display_name) \
                    values ($1, 'powens', 'C') returning id) \
         insert into account (connection_id, name, currency, type_key, color) \
         select id, 'Current', 'EUR', 'checking', '#4dd0b1' from c returning id",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap();
    Member {
        id,
        account,
        token: kit::session_token(pool, id).await,
    }
}

async fn send(
    app: &axum::Router,
    who: &Member,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    kit::call(app, method, path, Some(&who.token), body).await
}

fn query(params: &Value) -> String {
    params
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| match v {
            Value::String(s) => format!("{k}={s}"),
            other => format!("{k}={other}"),
        })
        .collect::<Vec<_>>()
        .join("&")
}

async fn seed_txn(pool: &PgPool, account_id: Uuid, description: &str) -> Uuid {
    sqlx::query_scalar(
        "insert into transaction (account_id, spent_on, type, amount, description) \
         values ($1, current_date, 'withdrawal', -12, $2) returning id",
    )
    .bind(account_id)
    .bind(description)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn category(pool: &PgPool, user_id: Uuid, key: &str) -> Uuid {
    sqlx::query_scalar(
        "select id from budget_category where user_id = $1 \
         and (default_key = $2 or system_key = $2)",
    )
    .bind(user_id)
    .bind(key)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn row(pool: &PgPool, id: Uuid) -> (Option<Uuid>, bool, i64) {
    sqlx::query_as(
        "select t.budget_category_id, t.checked_at is not null, \
                (select count(*) from budget_transaction_tag g where g.transaction_id = t.id) \
           from transaction t where t.id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn patch(app: &axum::Router, who: &Member, id: Uuid, body: Value) -> (StatusCode, Value) {
    send(
        app,
        who,
        "PATCH",
        &format!("/api/transactions/{id}"),
        Some(body),
    )
    .await
}

async fn bulk(app: &axum::Router, who: &Member, body: Value) -> (StatusCode, Value) {
    send(app, who, "POST", "/api/transactions/bulk", Some(body)).await
}

async fn seed_dated(
    pool: &PgPool,
    account_id: Uuid,
    day: &str,
    amount: Decimal,
    description: &str,
) -> Uuid {
    let kind = if amount < Decimal::ZERO {
        "withdrawal"
    } else {
        "deposit"
    };
    sqlx::query_scalar(
        "insert into transaction (account_id, spent_on, type, amount, description) \
         values ($1, $2::date, $3, $4, $5) returning id",
    )
    .bind(account_id)
    .bind(day)
    .bind(kind)
    .bind(amount)
    .bind(description)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn ai_guess(pool: &PgPool, txn: Uuid, category_id: Uuid) {
    sqlx::query(
        "update transaction set budget_category_id = $2, category_source = 'ai', \
                category_confidence = 0.1, category_reviewed_at = null \
          where id = $1",
    )
    .bind(txn)
    .bind(category_id)
    .execute(pool)
    .await
    .unwrap();
}

async fn review_state(pool: &PgPool, txn: Uuid) -> (Option<Uuid>, Option<String>, bool) {
    sqlx::query_as(
        "select budget_category_id, category_source, category_reviewed_at is not null \
           from transaction where id = $1",
    )
    .bind(txn)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn category_body(name: &str, kind: &str) -> Value {
    json!({ "name": name, "color": "#123456", "kind": kind })
}

async fn new_category(
    app: &axum::Router,
    who: &Member,
    name: &str,
    kind: &str,
) -> (StatusCode, Value) {
    send(
        app,
        who,
        "POST",
        "/api/budget/categories",
        Some(category_body(name, kind)),
    )
    .await
}

async fn edit_category(
    app: &axum::Router,
    who: &Member,
    id: Uuid,
    body: Value,
) -> (StatusCode, Value) {
    send(
        app,
        who,
        "PATCH",
        &format!("/api/budget/categories/{id}"),
        Some(body),
    )
    .await
}

async fn delete_category(app: &axum::Router, who: &Member, id: Uuid) -> StatusCode {
    send(
        app,
        who,
        "DELETE",
        &format!("/api/budget/categories/{id}"),
        None,
    )
    .await
    .0
}

async fn new_tag(app: &axum::Router, who: &Member, name: &str) -> (StatusCode, Value) {
    send(
        app,
        who,
        "POST",
        "/api/budget/tags",
        Some(json!({ "name": name, "color": null })),
    )
    .await
}

async fn new_tag_id(app: &axum::Router, who: &Member, name: &str) -> Uuid {
    let (status, tag) = new_tag(app, who, name).await;
    assert_eq!(status, StatusCode::CREATED);
    id_of(&tag)
}

async fn edit_tag(app: &axum::Router, who: &Member, id: Uuid, name: &str) -> (StatusCode, Value) {
    send(
        app,
        who,
        "PATCH",
        &format!("/api/budget/tags/{id}"),
        Some(json!({ "name": name, "color": null })),
    )
    .await
}

async fn delete_tag(app: &axum::Router, who: &Member, id: Uuid) -> StatusCode {
    send(app, who, "DELETE", &format!("/api/budget/tags/{id}"), None)
        .await
        .0
}

fn id_of(v: &Value) -> Uuid {
    Uuid::parse_str(v["id"].as_str().unwrap()).unwrap()
}

async fn list(app: &axum::Router, who: &Member, path: &str) -> Vec<Value> {
    let (status, body) = send(app, who, "GET", path, None).await;
    assert_eq!(status, StatusCode::OK);
    body.as_array().unwrap().clone()
}

async fn category_names(app: &axum::Router, who: &Member) -> Vec<String> {
    names(list(app, who, "/api/budget/categories").await)
}

async fn tag_names(app: &axum::Router, who: &Member) -> Vec<String> {
    names(list(app, who, "/api/budget/tags").await)
}

fn names(rows: Vec<Value>) -> Vec<String> {
    rows.iter()
        .map(|r| r["name"].as_str().unwrap().to_string())
        .collect()
}

async fn accept(app: &axum::Router, who: &Member, txn: Uuid) -> (StatusCode, Value) {
    send(
        app,
        who,
        "POST",
        &format!("/api/budget/review/{txn}/accept"),
        None,
    )
    .await
}

async fn undo(app: &axum::Router, who: &Member, txn: Uuid, body: Value) -> StatusCode {
    send(
        app,
        who,
        "POST",
        &format!("/api/budget/review/{txn}/undo"),
        Some(body),
    )
    .await
    .0
}

async fn apply_to_description(
    app: &axum::Router,
    who: &Member,
    txn: Uuid,
    body: Value,
) -> (StatusCode, Value) {
    send(
        app,
        who,
        "POST",
        &format!("/api/transactions/{txn}/apply-to-description"),
        Some(body),
    )
    .await
}

async fn summary_of(app: &axum::Router, who: &Member, params: &Value) -> (StatusCode, Value) {
    send(
        app,
        who,
        "GET",
        &format!("/api/budget/summary?{}", query(params)),
        None,
    )
    .await
}

async fn trend_of(app: &axum::Router, who: &Member, params: &Value) -> (StatusCode, Value) {
    send(
        app,
        who,
        "GET",
        &format!("/api/budget/trend?{}", query(params)),
        None,
    )
    .await
}

async fn review_count(app: &axum::Router, who: &Member) -> i64 {
    let (status, s) = send(app, who, "GET", "/api/budget/categorize/status", None).await;
    assert_eq!(status, StatusCode::OK);
    s["reviewCount"].as_i64().unwrap()
}

fn decimals(v: &Value) -> Vec<Decimal> {
    v.as_array().unwrap().iter().map(decimal).collect()
}

#[gripsou_core::testkit::db_test]
async fn a_partial_patch_leaves_the_other_fields_alone(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let id = seed_txn(&pool, user.account, "LECLERC").await;
    seed_txn(&pool, user.account, "LECLERC").await;
    let groceries = category(&pool, user.id, "groceries").await;

    let (status, r) = patch(&app, &user, id, json!({ "categoryId": groceries })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(r["sameDescriptionCount"], json!(1));

    let (status, r) = patch(&app, &user, id, json!({ "checked": true })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        r.get("sameDescriptionCount"),
        None,
        "no category change, no question"
    );
    assert_eq!(row(&pool, id).await, (Some(groceries), true, 0));

    let (status, _) = patch(&app, &user, id, json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[gripsou_core::testkit::db_test]
async fn a_patch_with_a_foreign_category_fails_whole(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let id = seed_txn(&pool, user.account, "LECLERC").await;
    let stranger = seed_user(&pool).await;
    let theirs = category(&pool, stranger.id, "groceries").await;
    let tag = gripsou_core::repo::budget::tag::create_tag(&pool, user.id, "Holiday", None)
        .await
        .unwrap()
        .id;

    let (status, _) = patch(
        &app,
        &user,
        id,
        json!({ "categoryId": theirs, "tagIds": [tag], "checked": true }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(row(&pool, id).await, (None, false, 0));

    let (status, _) = patch(&app, &stranger, id, json!({ "checked": true })).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[gripsou_core::testkit::db_test]
async fn a_patch_on_a_paired_row_asks_first(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let out = seed_txn(&pool, user.account, "VIREMENT").await;
    let inn = seed_txn(&pool, user.account, "VIREMENT RECU").await;
    sqlx::query(
        "update transaction set transfer_pair_id = case id when $1 then $2 else $1 end \
         where id in ($1, $2)",
    )
    .bind(out)
    .bind(inn)
    .execute(&pool)
    .await
    .unwrap();
    let groceries = category(&pool, user.id, "groceries").await;

    let (status, r) = patch(&app, &user, out, json!({ "categoryId": groceries })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(r["pendingPairBreaks"], json!(1));
    assert_eq!(row(&pool, out).await.0, None, "nothing written");

    let (status, r) = patch(
        &app,
        &user,
        out,
        json!({ "categoryId": groceries, "confirmBreakPairs": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(r.get("pendingPairBreaks"), None);
    assert_eq!(row(&pool, out).await.0, Some(groceries));
}

#[gripsou_core::testkit::db_test]
async fn a_bulk_filter_includes_transfers_only_when_asked(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let spend = seed_txn(&pool, user.account, "LECLERC").await;
    let transfer = seed_txn(&pool, user.account, "VIREMENT").await;
    let internal = category(&pool, user.id, "internal_transfer").await;
    gripsou_core::testkit::set_category(&pool, user.id, transfer, Some(internal)).await;

    let (status, r) = bulk(
        &app,
        &user,
        json!({ "filter": { "bucket": "out" }, "checked": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(r["updated"], json!(1));
    assert!(row(&pool, spend).await.1);
    assert!(!row(&pool, transfer).await.1, "hidden, so untouched");

    let (status, r) = bulk(
        &app,
        &user,
        json!({ "filter": { "bucket": "out", "includeTransfers": true }, "checked": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(r["updated"], json!(2));
    assert!(row(&pool, transfer).await.1);
}

#[gripsou_core::testkit::db_test]
async fn a_bulk_takes_ids_or_a_filter_not_both(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let id = seed_txn(&pool, user.account, "LECLERC").await;

    let (status, _) = bulk(
        &app,
        &user,
        json!({ "ids": [id], "filter": {}, "checked": true }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let too_many: Vec<Uuid> = (0..10_001).map(|_| Uuid::new_v4()).collect();
    let (status, _) = bulk(&app, &user, json!({ "ids": too_many, "checked": true })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = bulk(
        &app,
        &user,
        json!({ "filter": { "bucket": "sideways" }, "checked": true }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "unknown bucket");
    assert!(!row(&pool, id).await.1);
}

#[gripsou_core::testkit::db_test]
async fn deleting_a_category_is_404_409_or_204(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let stranger = seed_user(&pool).await;
    let groceries = category(&pool, user.id, "groceries").await;
    let internal = category(&pool, user.id, "internal_transfer").await;

    assert_eq!(
        delete_category(&app, &stranger, groceries).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        delete_category(&app, &user, internal).await,
        StatusCode::CONFLICT
    );
    assert_eq!(
        delete_category(&app, &user, groceries).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        delete_category(&app, &user, groceries).await,
        StatusCode::NOT_FOUND
    );
}

#[gripsou_core::testkit::db_test]
async fn a_reorder_with_a_duplicate_id_is_refused(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let groceries = category(&pool, user.id, "groceries").await.to_string();
    let (status, _) = send(
        &app,
        &user,
        "PUT",
        "/api/budget/categories/order",
        Some(json!({ "ids": [groceries, groceries] })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[gripsou_core::testkit::db_test]
async fn a_twelve_month_mean_is_sent_to_the_cent(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    seed_dated(
        &pool,
        user.account,
        "2026-01-10",
        Decimal::from(100),
        "SALAIRE",
    )
    .await;
    let (status, s) = summary_of(&app, &user, &json!({ "month": "2026-04" })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s["figures"]["income"]["avg12"], json!("33.33"));

    let other = seed_user(&pool).await;
    seed_dated(
        &pool,
        other.account,
        "2026-01-10",
        Decimal::new(-15, 3),
        "LECLERC",
    )
    .await;
    let (status, s) = summary_of(&app, &other, &json!({ "month": "2026-04" })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s["figures"]["net"]["avg12"], json!("-0.01"));
}

#[gripsou_core::testkit::db_test]
async fn a_stranger_cannot_edit_someone_elses_category(pool: PgPool) {
    let app = kit::app(&pool);
    let owner = seed_user(&pool).await;
    let stranger = seed_user(&pool).await;
    let (status, mine) = new_category(&app, &owner, "Climbing", "expense").await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _) = edit_category(
        &app,
        &stranger,
        id_of(&mine),
        category_body("Hijacked", "income"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(
        category_names(&app, &owner)
            .await
            .contains(&"Climbing".into())
    );
}

#[gripsou_core::testkit::db_test]
async fn a_stranger_cannot_rename_someone_elses_tag(pool: PgPool) {
    let app = kit::app(&pool);
    let owner = seed_user(&pool).await;
    let stranger = seed_user(&pool).await;
    let id = new_tag_id(&app, &owner, "Holiday").await;

    let (status, _) = edit_tag(&app, &stranger, id, "Hijacked").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(tag_names(&app, &owner).await, vec!["Holiday".to_string()]);
}

#[gripsou_core::testkit::db_test]
async fn a_stranger_cannot_delete_someone_elses_tag(pool: PgPool) {
    let app = kit::app(&pool);
    let owner = seed_user(&pool).await;
    let stranger = seed_user(&pool).await;
    let id = new_tag_id(&app, &owner, "Holiday").await;

    assert_eq!(delete_tag(&app, &stranger, id).await, StatusCode::NOT_FOUND);
    assert_eq!(tag_names(&app, &owner).await, vec!["Holiday".to_string()]);
}

#[gripsou_core::testkit::db_test]
async fn the_category_list_holds_only_the_callers_own(pool: PgPool) {
    let app = kit::app(&pool);
    let owner = seed_user(&pool).await;
    let stranger = seed_user(&pool).await;
    let (status, _) = new_category(&app, &owner, "Climbing", "expense").await;
    assert_eq!(status, StatusCode::CREATED);

    let theirs = list(&app, &stranger, "/api/budget/categories").await;
    assert!(!theirs.iter().any(|c| c["name"] == "Climbing"));
    let owned: Vec<Uuid> = sqlx::query_scalar("select id from budget_category where user_id = $1")
        .bind(stranger.id)
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(
        theirs.len(),
        owned.len(),
        "exactly the stranger's seeded rows"
    );
    assert!(theirs.iter().all(|c| owned.contains(&id_of(c))));
}

#[gripsou_core::testkit::db_test]
async fn the_tag_list_holds_only_the_callers_own(pool: PgPool) {
    let app = kit::app(&pool);
    let owner = seed_user(&pool).await;
    let stranger = seed_user(&pool).await;
    new_tag_id(&app, &owner, "Holiday").await;
    new_tag_id(&app, &stranger, "Work").await;

    assert_eq!(tag_names(&app, &stranger).await, vec!["Work".to_string()]);
    assert_eq!(tag_names(&app, &owner).await, vec!["Holiday".to_string()]);
}

#[gripsou_core::testkit::db_test]
async fn a_stranger_cannot_accept_a_review_on_someone_elses_row(pool: PgPool) {
    let app = kit::app(&pool);
    let owner = seed_user(&pool).await;
    let stranger = seed_user(&pool).await;
    let txn = seed_txn(&pool, owner.account, "LECLERC").await;
    let groceries = category(&pool, owner.id, "groceries").await;
    ai_guess(&pool, txn, groceries).await;

    let (status, _) = accept(&app, &stranger, txn).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        review_state(&pool, txn).await,
        (Some(groceries), Some("ai".into()), false)
    );
}

#[gripsou_core::testkit::db_test]
async fn a_stranger_cannot_undo_a_review_on_someone_elses_row(pool: PgPool) {
    let app = kit::app(&pool);
    let owner = seed_user(&pool).await;
    let stranger = seed_user(&pool).await;
    let txn = seed_txn(&pool, owner.account, "LECLERC").await;
    let groceries = category(&pool, owner.id, "groceries").await;
    gripsou_core::testkit::set_category(&pool, owner.id, txn, Some(groceries)).await;
    let before = review_state(&pool, txn).await;

    let status = undo(&app, &stranger, txn, json!({ "categoryId": null })).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(review_state(&pool, txn).await, before);
}

#[gripsou_core::testkit::db_test]
async fn undo_into_a_strangers_category_is_refused(pool: PgPool) {
    let app = kit::app(&pool);
    let owner = seed_user(&pool).await;
    let stranger = seed_user(&pool).await;
    let txn = seed_txn(&pool, owner.account, "LECLERC").await;
    let groceries = category(&pool, owner.id, "groceries").await;
    let theirs = category(&pool, stranger.id, "groceries").await;
    gripsou_core::testkit::set_category(&pool, owner.id, txn, Some(groceries)).await;
    let before = review_state(&pool, txn).await;

    let status = undo(&app, &owner, txn, json!({ "categoryId": theirs })).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(review_state(&pool, txn).await, before);
}

#[gripsou_core::testkit::db_test]
async fn apply_to_description_on_someone_elses_row_is_404(pool: PgPool) {
    let app = kit::app(&pool);
    let owner = seed_user(&pool).await;
    let stranger = seed_user(&pool).await;
    let txn = seed_txn(&pool, owner.account, "LECLERC").await;

    let (status, _) =
        apply_to_description(&app, &stranger, txn, json!({ "categoryId": null })).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[gripsou_core::testkit::db_test]
async fn apply_to_description_sweeps_only_the_callers_rows(pool: PgPool) {
    let app = kit::app(&pool);
    let owner = seed_user(&pool).await;
    let stranger = seed_user(&pool).await;
    let owners = seed_txn(&pool, owner.account, "LECLERC").await;
    let theirs = seed_txn(&pool, stranger.account, "LECLERC").await;
    let their_other = seed_txn(&pool, stranger.account, "LECLERC").await;
    let groceries = category(&pool, stranger.id, "groceries").await;

    let (status, r) =
        apply_to_description(&app, &stranger, theirs, json!({ "categoryId": groceries })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(r["updated"], json!(2));
    let mut ids: Vec<Uuid> = serde_json::from_value(r["ids"].clone()).unwrap();
    ids.sort();
    let mut want = vec![theirs, their_other];
    want.sort();
    assert_eq!(ids, want);
    assert_eq!(
        row(&pool, owners).await.0,
        None,
        "the owner's row untouched"
    );
}

#[gripsou_core::testkit::db_test]
async fn a_duplicate_category_name_is_409(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let (status, _) = new_category(&app, &user, "Climbing", "expense").await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = new_category(&app, &user, "Climbing", "income").await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[gripsou_core::testkit::db_test]
async fn renaming_a_category_onto_an_existing_name_is_409(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let (status, _) = new_category(&app, &user, "Climbing", "expense").await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, other) = new_category(&app, &user, "Diving", "expense").await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = edit_category(
        &app,
        &user,
        id_of(&other),
        category_body("Climbing", "expense"),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[gripsou_core::testkit::db_test]
async fn two_users_may_share_a_category_name(pool: PgPool) {
    let app = kit::app(&pool);
    let owner = seed_user(&pool).await;
    let stranger = seed_user(&pool).await;
    for who in [&owner, &stranger] {
        let (status, _) = new_category(&app, who, "Climbing", "expense").await;
        assert_eq!(status, StatusCode::CREATED);
    }
}

#[gripsou_core::testkit::db_test]
async fn a_duplicate_tag_name_is_409(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    new_tag_id(&app, &user, "Holiday").await;
    let other = new_tag_id(&app, &user, "Work").await;

    let (status, _) = new_tag(&app, &user, "Holiday").await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = edit_tag(&app, &user, other, "Holiday").await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[gripsou_core::testkit::db_test]
async fn creating_a_category_needs_a_name(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let before = category_names(&app, &user).await.len();
    let (status, _) = new_category(&app, &user, "   ", "expense").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(category_names(&app, &user).await.len(), before);
}

#[gripsou_core::testkit::db_test]
async fn editing_a_category_needs_a_name(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let groceries = category(&pool, user.id, "groceries").await;
    let (status, _) = edit_category(&app, &user, groceries, category_body("", "expense")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[gripsou_core::testkit::db_test]
async fn a_tag_needs_a_name(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let (status, _) = new_tag(&app, &user, "  ").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let id = new_tag_id(&app, &user, "Holiday").await;
    let (status, _) = edit_tag(&app, &user, id, "").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(tag_names(&app, &user).await, vec!["Holiday".to_string()]);
}

#[gripsou_core::testkit::db_test]
async fn a_summary_period_must_be_one_month_or_an_ordered_range(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    for params in [
        json!({}),
        json!({ "month": "2026-13" }),
        json!({ "month": "September" }),
        json!({ "from": "2026-03-01" }),
        json!({ "from": "2026-03-31", "to": "2026-03-01" }),
        json!({ "month": "2026-03", "from": "2026-03-01", "to": "2026-03-31" }),
    ] {
        let (status, _) = summary_of(&app, &user, &params).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{params}");
    }
}

#[gripsou_core::testkit::db_test]
async fn a_trend_needs_a_valid_anchor_and_window(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    for params in [
        json!({ "anchor": "2026-13" }),
        json!({ "anchor": "2026-03", "months": 0 }),
        json!({ "anchor": "2026-03", "months": 25 }),
    ] {
        let (status, _) = trend_of(&app, &user, &params).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{params}");
    }
    let (status, _) = trend_of(&app, &user, &json!({ "anchor": "2026-03", "months": 24 })).await;
    assert_eq!(status, StatusCode::OK);
}

#[gripsou_core::testkit::db_test]
async fn an_undo_confidence_outside_0_to_1_is_400(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let txn = seed_txn(&pool, user.account, "LECLERC").await;
    let groceries = category(&pool, user.id, "groceries").await;
    gripsou_core::testkit::set_category(&pool, user.id, txn, Some(groceries)).await;
    let before = review_state(&pool, txn).await;
    for c in ["-0.01", "1.01"] {
        let status = undo(
            &app,
            &user,
            txn,
            json!({ "categoryId": groceries, "confidence": c }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{c}");
    }
    assert_eq!(review_state(&pool, txn).await, before);
}

#[gripsou_core::testkit::db_test]
async fn accepting_a_row_not_in_review_is_409(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let txn = seed_txn(&pool, user.account, "LECLERC").await;
    let (status, _) = accept(&app, &user, txn).await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[gripsou_core::testkit::db_test]
async fn a_tag_round_trips_create_list_rename_delete(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let (status, created) = new_tag(&app, &user, "  Holiday  ").await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["name"], "Holiday", "trimmed");
    assert_eq!(created["txCount"], json!(0));
    let id = id_of(&created);
    assert_eq!(tag_names(&app, &user).await, vec!["Holiday".to_string()]);

    let (status, renamed) = edit_tag(&app, &user, id, "Trip").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (renamed["id"].clone(), renamed["name"].clone()),
        (created["id"].clone(), json!("Trip"))
    );
    assert_eq!(tag_names(&app, &user).await, vec!["Trip".to_string()]);

    assert_eq!(delete_tag(&app, &user, id).await, StatusCode::NO_CONTENT);
    assert!(tag_names(&app, &user).await.is_empty());
    assert_eq!(delete_tag(&app, &user, id).await, StatusCode::NOT_FOUND);
}

#[gripsou_core::testkit::db_test]
async fn a_category_round_trips_create_list_edit_delete(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let (status, created) = new_category(&app, &user, " Climbing ", "expense").await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        (
            created["name"].clone(),
            created["kind"].clone(),
            created["archived"].clone()
        ),
        (json!("Climbing"), json!("expense"), json!(false))
    );
    let id = id_of(&created);
    assert!(
        category_names(&app, &user)
            .await
            .contains(&"Climbing".into())
    );

    let mut body = category_body("Bouldering", "neutral");
    body["archived"] = json!(true);
    let (status, edited) = edit_category(&app, &user, id, body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (
            edited["name"].clone(),
            edited["kind"].clone(),
            edited["archived"].clone()
        ),
        (json!("Bouldering"), json!("neutral"), json!(true))
    );
    let listed = list(&app, &user, "/api/budget/categories").await;
    let row = listed.iter().find(|c| c["id"] == created["id"]).unwrap();
    assert_eq!(
        (row["name"].clone(), row["archived"].clone()),
        (json!("Bouldering"), json!(true))
    );

    assert_eq!(
        delete_category(&app, &user, id).await,
        StatusCode::NO_CONTENT
    );
    assert!(
        !category_names(&app, &user)
            .await
            .contains(&"Bouldering".into())
    );
}

#[gripsou_core::testkit::db_test]
async fn undo_after_accept_puts_the_row_back_in_review(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let txn = seed_txn(&pool, user.account, "LECLERC").await;
    seed_txn(&pool, user.account, "LECLERC").await;
    let groceries = category(&pool, user.id, "groceries").await;
    ai_guess(&pool, txn, groceries).await;
    assert_eq!(review_count(&app, &user).await, 1);

    let (status, r) = accept(&app, &user, txn).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        r["sameDescriptionCount"],
        json!(0),
        "the twin is not in review"
    );
    assert_eq!(
        review_state(&pool, txn).await,
        (Some(groceries), Some("ai".into()), true)
    );
    assert_eq!(review_count(&app, &user).await, 0);

    let status = undo(
        &app,
        &user,
        txn,
        json!({ "categoryId": groceries, "confidence": "0.1" }),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        review_state(&pool, txn).await,
        (Some(groceries), Some("ai".into()), false)
    );
    assert_eq!(review_count(&app, &user).await, 1);
}

#[gripsou_core::testkit::db_test]
async fn a_month_summary_totals_its_own_rows(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    for (day, amount) in [
        ("2026-03-01", 2000),
        ("2026-03-10", -30),
        ("2026-03-31", -20),
        ("2026-04-01", -500),
    ] {
        let description = if amount > 0 { "SALAIRE" } else { "LECLERC" };
        seed_dated(&pool, user.account, day, Decimal::from(amount), description).await;
    }

    let (status, s) = summary_of(&app, &user, &json!({ "month": "2026-03" })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s["txnCount"], json!(3));
    let figures = &s["figures"];
    assert_eq!(decimal(&figures["income"]["amount"]), Decimal::from(2000));
    assert_eq!(decimal(&figures["expenses"]["amount"]), Decimal::from(50));
    assert_eq!(decimal(&figures["net"]["amount"]), Decimal::from(1950));
    assert_eq!(
        figures["income"].get("prevMonth"),
        None,
        "no history behind it"
    );

    let (status, r) = summary_of(
        &app,
        &user,
        &json!({ "from": "2026-03-31", "to": "2026-04-01" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(r["txnCount"], json!(2));
    assert_eq!(
        decimal(&r["figures"]["expenses"]["amount"]),
        Decimal::from(520)
    );
}

#[gripsou_core::testkit::db_test]
async fn a_trend_puts_spending_in_its_month(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let groceries = category(&pool, user.id, "groceries").await;
    for (day, amount) in [("2026-02-10", -40), ("2026-03-10", -30)] {
        let t = seed_dated(&pool, user.account, day, Decimal::from(amount), "LECLERC").await;
        gripsou_core::testkit::set_category(&pool, user.id, t, Some(groceries)).await;
    }

    let (status, t) = trend_of(&app, &user, &json!({ "anchor": "2026-03", "months": 3 })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(t["months"], json!(["2026-01", "2026-02", "2026-03"]));
    let series = t["series"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| {
            s["slice"]["kind"] == "category"
                && s["slice"]["category"]["id"] == groceries.to_string()
        })
        .expect("a groceries series");
    assert_eq!(
        decimals(&series["values"]),
        vec![Decimal::ZERO, Decimal::from(40), Decimal::from(30)]
    );
}

#[gripsou_core::testkit::db_test]
async fn a_trend_folds_the_other_category_into_other(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let other = category(&pool, user.id, "other_expense").await;
    let t = seed_dated(
        &pool,
        user.account,
        "2026-03-10",
        Decimal::from(-25),
        "MISC",
    )
    .await;
    gripsou_core::testkit::set_category(&pool, user.id, t, Some(other)).await;

    let (status, t) = trend_of(&app, &user, &json!({ "anchor": "2026-03", "months": 3 })).await;
    assert_eq!(status, StatusCode::OK);
    let series = t["series"].as_array().unwrap();
    assert_eq!(series.len(), 1);
    assert_eq!(series[0]["slice"], json!({ "kind": "other" }));
    assert_eq!(
        decimals(&series[0]["values"]),
        vec![Decimal::ZERO, Decimal::ZERO, Decimal::from(25)]
    );
}

#[gripsou_core::testkit::db_test]
async fn the_transaction_counts_match_the_seeded_rows(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let stranger = seed_user(&pool).await;
    let a = seed_dated(
        &pool,
        user.account,
        "2026-03-10",
        Decimal::from(-30),
        "LECLERC",
    )
    .await;
    seed_dated(
        &pool,
        user.account,
        "2026-03-11",
        Decimal::from(-20),
        "FNAC",
    )
    .await;
    seed_dated(
        &pool,
        stranger.account,
        "2026-03-11",
        Decimal::from(-999),
        "FNAC",
    )
    .await;
    let groceries = category(&pool, user.id, "groceries").await;
    gripsou_core::testkit::set_category(&pool, user.id, a, Some(groceries)).await;

    let counts = |path: &'static str| send(&app, &user, "GET", path, None);
    let (status, c) = counts("/api/transactions/counts").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (
            c["matching"].clone(),
            c["total"].clone(),
            c["uncategorized"].clone()
        ),
        (json!(2), json!(2), json!(1))
    );
    assert_eq!(decimal(&c["matchingTotal"]), Decimal::from(-50));

    let (status, c) = counts("/api/transactions/counts?search=fnac").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (c["matching"].clone(), c["total"].clone()),
        (json!(1), json!(2))
    );
    assert_eq!(decimal(&c["matchingTotal"]), Decimal::from(-20));

    let (status, _) = counts("/api/transactions/counts?bucket=sideways").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[gripsou_core::testkit::db_test]
async fn the_ai_status_says_not_configured_by_default(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let txn = seed_txn(&pool, user.account, "LECLERC").await;
    ai_guess(&pool, txn, category(&pool, user.id, "groceries").await).await;

    let (status, s) = send(&app, &user, "GET", "/api/budget/categorize/status", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s["configured"], json!(false));
    assert_eq!(s["running"], json!(false));
    assert_eq!(s["reviewCount"], json!(1));
    assert_eq!(s["lastRun"], Value::Null);
}

#[gripsou_core::testkit::db_test]
async fn requesting_a_run_without_an_ai_is_409(pool: PgPool) {
    let app = kit::app(&pool);
    let user = seed_user(&pool).await;
    let (status, _) = send(&app, &user, "POST", "/api/budget/categorize", None).await;
    assert_eq!(status, StatusCode::CONFLICT);
}
