use gripsou_core::crypto::EncryptionKey;
use serde_json::Value;

pub fn seal(key: &EncryptionKey, credentials: &Value) -> Result<Value, String> {
    let plaintext = serde_json::to_vec(credentials).map_err(|e| e.to_string())?;
    let ct = key.encrypt(&plaintext).map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "v": 1, "ct": ct }))
}

pub fn open(key: &EncryptionKey, sealed: &Value) -> Result<Value, String> {
    let ct = sealed["ct"]
        .as_str()
        .ok_or_else(|| "missing 'ct' in stored credentials".to_string())?;
    let plaintext = key.decrypt(ct).map_err(|e| e.to_string())?;
    serde_json::from_slice(&plaintext).map_err(|e| e.to_string())
}
