use crate::kit::*;
use axum::extract::State;
use axum::http::StatusCode;
use gripsou_api::auth::account::*;
use gripsou_api::auth::dto::{self, ChangePasswordReq};
use gripsou_api::auth::{self, AuthUser};
use gripsou_api::error::Json;
use sqlx::PgPool;

#[gripsou_core::testkit::db_test]
async fn me_returns_profile_and_logout_revokes(pool: PgPool) {
    seed_admin(&pool, "a@t.local").await;
    let token = login_token(&pool, "a@t.local", PASSWORD).await;
    let session = gripsou_core::repo::session::find_valid_by_hash(&pool, &auth::hash_token(&token))
        .await
        .unwrap()
        .unwrap();
    let principal = auth::AuthUser {
        user_id: session.user_id,
        session_id: session.id,
    };

    let me_resp = me(
        State(pool.clone()),
        auth::AuthUser {
            user_id: principal.user_id,
            session_id: principal.session_id,
        },
    )
    .await
    .expect("me ok");
    assert_eq!(me_resp.0.email, "a@t.local");

    logout(
        State(pool.clone()),
        auth::AuthUser {
            user_id: principal.user_id,
            session_id: principal.session_id,
        },
    )
    .await
    .expect("logout ok");
    assert!(
        gripsou_core::repo::session::find_valid_by_hash(&pool, &auth::hash_token(&token))
            .await
            .unwrap()
            .is_none()
    );
}

#[gripsou_core::testkit::db_test]
async fn lists_marks_current_and_revokes(pool: PgPool) {
    seed_admin(&pool, "a@t.local").await;
    let t1 = login_token(&pool, "a@t.local", PASSWORD).await;
    let t2 = login_token(&pool, "a@t.local", PASSWORD).await;
    let s1 = gripsou_core::repo::session::find_valid_by_hash(&pool, &auth::hash_token(&t1))
        .await
        .unwrap()
        .unwrap();
    let s2 = gripsou_core::repo::session::find_valid_by_hash(&pool, &auth::hash_token(&t2))
        .await
        .unwrap()
        .unwrap();
    let principal = auth::AuthUser {
        user_id: s1.user_id,
        session_id: s1.id,
    };

    let list = list_sessions(
        State(pool.clone()),
        auth::AuthUser {
            user_id: principal.user_id,
            session_id: principal.session_id,
        },
    )
    .await
    .unwrap()
    .0;
    assert_eq!(list.len(), 2);
    assert!(
        list.iter()
            .find(|d| d.id == s1.id.to_string())
            .unwrap()
            .current
    );
    assert!(
        !list
            .iter()
            .find(|d| d.id == s2.id.to_string())
            .unwrap()
            .current
    );

    revoke_session(
        State(pool.clone()),
        auth::AuthUser {
            user_id: principal.user_id,
            session_id: principal.session_id,
        },
        axum::extract::Path(s2.id),
    )
    .await
    .unwrap();
    assert_eq!(
        list_sessions(
            State(pool.clone()),
            auth::AuthUser {
                user_id: principal.user_id,
                session_id: principal.session_id
            }
        )
        .await
        .unwrap()
        .0
        .len(),
        1
    );
}

#[gripsou_core::testkit::db_test]
async fn change_password_revokes_other_sessions(pool: PgPool) {
    seed_user_with_password(&pool, "a@t.local", "old-pass", Role::Admin).await;
    let current = login_token(&pool, "a@t.local", "old-pass").await;
    let other = login_token(&pool, "a@t.local", "old-pass").await;
    let cur = gripsou_core::repo::session::find_valid_by_hash(&pool, &auth::hash_token(&current))
        .await
        .unwrap()
        .unwrap();

    change_password(
        State(pool.clone()),
        State(throttles()),
        local(),
        auth::AuthUser {
            user_id: cur.user_id,
            session_id: cur.id,
        },
        Json(ChangePasswordReq {
            current_password: "old-pass".into(),
            new_password: "new-pass".into(),
        }),
    )
    .await
    .expect("change ok");

    assert!(
        gripsou_core::repo::session::find_valid_by_hash(&pool, &auth::hash_token(&other))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        gripsou_core::repo::session::find_valid_by_hash(&pool, &auth::hash_token(&current))
            .await
            .unwrap()
            .is_some()
    );

    let hash = gripsou_core::repo::user::password_hash(&pool, cur.user_id)
        .await
        .unwrap()
        .unwrap();
    assert!(auth::password::verify("new-pass", &hash));
}

#[gripsou_core::testkit::db_test]
async fn delete_account_requires_the_password(pool: PgPool) {
    seed_user_with_password(&pool, "a@t.local", PASSWORD, Role::User).await;
    let token = login_token(&pool, "a@t.local", PASSWORD).await;
    let session = gripsou_core::repo::session::find_valid_by_hash(&pool, &auth::hash_token(&token))
        .await
        .unwrap()
        .unwrap();
    let principal = auth::AuthUser {
        user_id: session.user_id,
        session_id: session.id,
    };

    let bad = delete_account(
        State(pool.clone()),
        State(throttles()),
        local(),
        auth::AuthUser {
            user_id: principal.user_id,
            session_id: principal.session_id,
        },
        Json(dto::DeleteAccountReq {
            password: "wrong".into(),
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
    assert!(
        gripsou_core::repo::session::find_valid_by_hash(&pool, &auth::hash_token(&token))
            .await
            .unwrap()
            .is_some()
    );

    delete_account(
        State(pool.clone()),
        State(throttles()),
        local(),
        auth::AuthUser {
            user_id: principal.user_id,
            session_id: principal.session_id,
        },
        Json(dto::DeleteAccountReq {
            password: PASSWORD.into(),
        }),
    )
    .await
    .expect("delete ok");
    assert!(
        gripsou_core::repo::session::find_valid_by_hash(&pool, &auth::hash_token(&token))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        gripsou_core::repo::user::profile_by_id(&pool, principal.user_id)
            .await
            .unwrap()
            .is_none()
    );
}

#[gripsou_core::testkit::db_test]
async fn delete_account_refuses_last_admin(pool: PgPool) {
    seed_admin(&pool, "boss@t.local").await;
    let token = login_token(&pool, "boss@t.local", PASSWORD).await;
    let session = gripsou_core::repo::session::find_valid_by_hash(&pool, &auth::hash_token(&token))
        .await
        .unwrap()
        .unwrap();
    let principal = auth::AuthUser {
        user_id: session.user_id,
        session_id: session.id,
    };

    let err = delete_account(
        State(pool.clone()),
        State(throttles()),
        local(),
        auth::AuthUser {
            user_id: principal.user_id,
            session_id: principal.session_id,
        },
        Json(dto::DeleteAccountReq {
            password: PASSWORD.into(),
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(err.status(), StatusCode::CONFLICT);
    assert!(
        gripsou_core::repo::user::profile_by_id(&pool, principal.user_id)
            .await
            .unwrap()
            .is_some()
    );

    seed_admin(&pool, "boss2@t.local").await;
    delete_account(
        State(pool.clone()),
        State(throttles()),
        local(),
        auth::AuthUser {
            user_id: principal.user_id,
            session_id: principal.session_id,
        },
        Json(dto::DeleteAccountReq {
            password: PASSWORD.into(),
        }),
    )
    .await
    .expect("delete ok once another admin exists");
    assert!(
        gripsou_core::repo::user::profile_by_id(&pool, principal.user_id)
            .await
            .unwrap()
            .is_none()
    );
}

#[gripsou_core::testkit::db_test]
async fn update_profile_persists_and_rejects_duplicate_email(pool: PgPool) {
    seed_user(&pool, "a@t.local").await;
    seed_user(&pool, "taken@t.local").await;
    let token = login_token(&pool, "a@t.local", PASSWORD).await;
    let session = gripsou_core::repo::session::find_valid_by_hash(&pool, &auth::hash_token(&token))
        .await
        .unwrap()
        .unwrap();
    let principal = auth::AuthUser {
        user_id: session.user_id,
        session_id: session.id,
    };

    let updated = update_profile(
        State(pool.clone()),
        auth::AuthUser {
            user_id: principal.user_id,
            session_id: principal.session_id,
        },
        Json(dto::UpdateProfileReq {
            name: "  New Name  ".into(),
            email: " new@t.local ".into(),
        }),
    )
    .await
    .expect("update ok");
    assert_eq!(updated.0.name, "New Name");
    assert_eq!(updated.0.email, "new@t.local");
    let me_resp = me(
        State(pool.clone()),
        auth::AuthUser {
            user_id: principal.user_id,
            session_id: principal.session_id,
        },
    )
    .await
    .unwrap();
    assert_eq!(me_resp.0.email, "new@t.local");

    let bad = update_profile(
        State(pool.clone()),
        auth::AuthUser {
            user_id: principal.user_id,
            session_id: principal.session_id,
        },
        Json(dto::UpdateProfileReq {
            name: "   ".into(),
            email: "x@t.local".into(),
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

    let conflict = update_profile(
        State(pool.clone()),
        auth::AuthUser {
            user_id: principal.user_id,
            session_id: principal.session_id,
        },
        Json(dto::UpdateProfileReq {
            name: "New Name".into(),
            email: "taken@t.local".into(),
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(conflict.status(), StatusCode::CONFLICT);
}

#[gripsou_core::testkit::db_test]
async fn change_password_requires_correct_current(pool: PgPool) {
    let id = seed_user_with_password(&pool, "a@t.local", "old-pass", Role::Admin).await;
    let token = login_token(&pool, "a@t.local", "old-pass").await;
    let session = gripsou_core::repo::session::find_valid_by_hash(&pool, &auth::hash_token(&token))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(session.user_id, id);

    let bad = change_password(
        State(pool.clone()),
        State(throttles()),
        local(),
        auth::AuthUser {
            user_id: id,
            session_id: session.id,
        },
        Json(ChangePasswordReq {
            current_password: "nope".into(),
            new_password: "new-pass".into(),
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
}

#[gripsou_core::testkit::db_test]
async fn change_password_is_throttled_like_login(pool: PgPool) {
    seed_user_with_password(&pool, "c@t.local", "old-password", Role::User).await;
    let who = principal_for(&pool, "c@t.local", "old-password").await;
    let throttle = throttles();
    let attempt = |current: &str| {
        change_password(
            State(pool.clone()),
            State(throttle.clone()),
            local(),
            AuthUser {
                user_id: who.user_id,
                session_id: who.session_id,
            },
            Json(dto::ChangePasswordReq {
                current_password: current.into(),
                new_password: "new-password".into(),
            }),
        )
    };
    for _ in 0..5 {
        assert_eq!(
            attempt("wrong").await.unwrap_err().status(),
            StatusCode::BAD_REQUEST
        );
    }
    let err = attempt("old-password").await.unwrap_err();
    assert_eq!(err.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(can_login(&pool, "c@t.local", "old-password").await);
}

#[gripsou_core::testkit::db_test]
async fn revoke_other_sessions_keeps_current(pool: PgPool) {
    seed_user(&pool, "a@t.local").await;
    let current = principal_for(&pool, "a@t.local", PASSWORD).await;
    principal_for(&pool, "a@t.local", PASSWORD).await;
    let session_id = current.session_id;

    let status = revoke_other_sessions(State(pool.clone()), current)
        .await
        .expect("revoke ok");
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(session_alive(&pool, session_id).await);
}

#[gripsou_core::testkit::db_test]
async fn revoke_other_sessions_revokes_the_others(pool: PgPool) {
    seed_user(&pool, "a@t.local").await;
    let current = principal_for(&pool, "a@t.local", PASSWORD).await;
    let other = principal_for(&pool, "a@t.local", PASSWORD).await;

    revoke_other_sessions(State(pool.clone()), current)
        .await
        .expect("revoke ok");
    assert!(!session_alive(&pool, other.session_id).await);
}

#[gripsou_core::testkit::db_test]
async fn revoke_other_sessions_spares_other_users(pool: PgPool) {
    seed_user(&pool, "a@t.local").await;
    seed_user(&pool, "b@t.local").await;
    let a = principal_for(&pool, "a@t.local", PASSWORD).await;
    let b = principal_for(&pool, "b@t.local", PASSWORD).await;

    revoke_other_sessions(State(pool.clone()), a)
        .await
        .expect("revoke ok");
    assert!(session_alive(&pool, b.session_id).await);
}

#[gripsou_core::testkit::db_test]
async fn change_password_refuses_a_short_password(pool: PgPool) {
    seed_user_with_password(&pool, "c@t.local", "old-password", Role::User).await;
    let who = principal_for(&pool, "c@t.local", "old-password").await;
    let err = change_password(
        State(pool.clone()),
        State(throttles()),
        local(),
        who,
        Json(dto::ChangePasswordReq {
            current_password: "old-password".into(),
            new_password: "short".into(),
        }),
    )
    .await
    .unwrap_err();
    assert_eq!(err.status(), StatusCode::BAD_REQUEST);
    assert!(can_login(&pool, "c@t.local", "old-password").await);
}
