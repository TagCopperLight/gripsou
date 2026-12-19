use gripsou_api::Passkeys;
use uuid::Uuid;
use webauthn_authenticator_rs::WebauthnAuthenticator;
use webauthn_authenticator_rs::softpasskey::SoftPasskey;
use webauthn_rs::prelude::{
    CreationChallengeResponse, PublicKeyCredential, RegisterPublicKeyCredential,
    RequestChallengeResponse, Url,
};
use webauthn_rs_proto::{
    AllowCredentials, PublicKeyCredentialCreationOptions, PublicKeyCredentialRequestOptions,
};

pub const TEST_URL: &str = "https://gripsou.test";

pub fn passkeys() -> Passkeys {
    Passkeys::parse(Some(TEST_URL)).unwrap()
}

pub struct Soft(WebauthnAuthenticator<SoftPasskey>);

impl Soft {
    pub fn new() -> Self {
        Soft(WebauthnAuthenticator::new(SoftPasskey::new(true)))
    }

    pub fn register(&mut self, options: &serde_json::Value) -> RegisterPublicKeyCredential {
        let mut public_key: PublicKeyCredentialCreationOptions =
            serde_json::from_value(options.clone()).unwrap();
        if let Some(sel) = public_key.authenticator_selection.as_mut() {
            sel.require_resident_key = false;
        }
        self.0
            .do_registration(
                Url::parse(TEST_URL).unwrap(),
                CreationChallengeResponse { public_key },
            )
            .unwrap()
    }

    pub fn sign(
        &mut self,
        options: &serde_json::Value,
        allow: Option<&[u8]>,
        user_handle: Option<Uuid>,
    ) -> PublicKeyCredential {
        let mut public_key: PublicKeyCredentialRequestOptions =
            serde_json::from_value(options.clone()).unwrap();
        if let Some(id) = allow {
            public_key.allow_credentials = vec![AllowCredentials {
                type_: "public-key".into(),
                id: id.to_vec().into(),
                transports: None,
            }];
        }
        let mut cred = self
            .0
            .do_authentication(
                Url::parse(TEST_URL).unwrap(),
                RequestChallengeResponse {
                    public_key,
                    mediation: None,
                },
            )
            .unwrap();
        if let Some(u) = user_handle {
            cred.response.user_handle = Some(u.as_bytes().to_vec().into());
        }
        cred
    }
}
