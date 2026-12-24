use std::io;

use gpui_kit::*;
use serde_json::{Map, Value};

// Every secret Numo keeps, in one keychain entry, so the Mac asks about it once, not once a key.
const ENTRY: &str = "numo-keys";
// Where each was kept before, moved over on the first launch that finds no entry.
const OLD: [(&str, &str); 3] = [
    ("record", "numo-record-key"),
    ("anthropic", "numo-anthropic-api-key"),
    ("voice_key", "numo-elevenlabs-key"),
];

#[derive(Clone, Default)]
pub struct Keys(Map<String, Value>);

impl Keys {
    pub fn get(&self, name: &str) -> Option<String> {
        self.0.get(name)?.as_str().map(str::to_owned)
    }

    pub fn set(&mut self, name: &str, value: Option<String>) {
        match value {
            Some(value) => _ = self.0.insert(name.into(), value.into()),
            None => _ = self.0.remove(name),
        }
    }

    fn bytes(&self) -> Vec<u8> {
        Value::Object(self.0.clone()).to_string().into_bytes()
    }
}

// An entry without the database key would lock the user out of their chats, so it's never written.
pub fn save(cx: &App, keys: &Keys) -> Task<Result<()>> {
    if keys.get("record").is_none() {
        return Task::ready(Err(io::Error::other(
            "refusing to save keys without the database key",
        )
        .into()));
    }
    cx.write_credentials(ENTRY, "numo", &keys.bytes())
}

pub async fn load(cx: &AsyncApp) -> Result<Keys> {
    if let Some(keys) = read(cx).await? {
        return Ok(keys);
    }
    let mut keys = Keys::default();
    for (name, old) in OLD {
        let Some((account, bytes)) = cx.update(|cx| cx.read_credentials(old)).await? else {
            continue;
        };
        keys.set(name, Some(String::from_utf8(bytes)?));
        if name == "voice_key" {
            keys.set("voice", Some(account));
        }
    }
    if keys.0.is_empty() {
        return Ok(keys);
    }
    cx.update(|cx| save(cx, &keys)).await?;
    // The old entries go only once the new one reads back the same, so no key is ever lost.
    if read(cx).await?.is_some_and(|saved| saved.0 == keys.0) {
        for (_, old) in OLD {
            _ = cx.update(|cx| cx.delete_credentials(old)).await;
        }
    }
    Ok(keys)
}

async fn read(cx: &AsyncApp) -> Result<Option<Keys>> {
    let Some((_, bytes)) = cx.update(|cx| cx.read_credentials(ENTRY)).await? else {
        return Ok(None);
    };
    match serde_json::from_slice(&bytes)? {
        Value::Object(map) => Ok(Some(Keys(map))),
        _ => Err(io::Error::other("Numo's keychain entry isn't readable").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::Keys;

    #[test]
    fn keys_round_trip_and_forget() {
        let mut keys = Keys::default();
        keys.set("record", Some("ab".repeat(32)));
        keys.set("anthropic", Some("sk-test".into()));
        keys.set("anthropic", None);
        let back: serde_json::Value = serde_json::from_slice(&keys.bytes()).unwrap();
        assert_eq!(back, serde_json::json!({ "record": "ab".repeat(32) }));
        assert_eq!(keys.get("anthropic"), None);
    }
}
