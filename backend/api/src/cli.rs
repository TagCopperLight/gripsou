pub async fn reset_two_factor(db: &sqlx::PgPool, email: Option<String>) -> i32 {
    let Some(email) = email else {
        eprintln!("usage: gripsou reset-2fa <email>");
        return 2;
    };
    let user = match gripsou_core::repo::user::credentials_by_email(db, &email).await {
        Ok(user) => user,
        Err(e) => {
            tracing::error!(error = %gripsou_core::logs::error_chain(&e), "second factor reset failed");
            eprintln!("could not look up the user");
            return 1;
        }
    };
    let Some(user) = user else {
        eprintln!("no user with that email");
        return 1;
    };
    match gripsou_core::repo::mfa::reset_for_email(db, &email).await {
        Ok(Some((cleared, sessions))) => {
            if cleared.any() {
                tracing::info!(user_id = %user.id, reason = "cli", "second factors cleared");
            }
            println!(
                "removed: authenticator {}, backup codes {}, passkeys {}, sessions {}",
                cleared.totp, cleared.recovery_codes, cleared.passkeys, sessions
            );
            0
        }
        Ok(None) => {
            eprintln!("no user with that email");
            1
        }
        Err(e) => {
            tracing::error!(error = %gripsou_core::logs::error_chain(&e), "second factor reset failed");
            eprintln!("could not reset the second factors");
            1
        }
    }
}
