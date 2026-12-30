use serde_json::Value;
use std::collections::HashMap;
use std::str;

struct SchemaRegistry {
    index: &'static str,
    cooked: HashMap<&'static str, &'static str>,
    documents: HashMap<&'static str, Value>,
    command_ids: Vec<String>,
}

impl SchemaRegistry {
    fn from_cooked(index_bytes: &'static [u8], schemas: &'static [(&'static str, &'static [u8])]) -> Self {
        let index = str::from_utf8(index_bytes).expect("cooked schema index is UTF-8");
        let index_value: Value = serde_json::from_str(index).expect("cooked schema index is valid JSON");
        let command_ids = index_value["schemas"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|entry| entry["kind"].as_str() == Some("command"))
            .filter_map(|entry| entry["id"].as_str().map(str::to_owned))
            .collect();

        let mut cooked = HashMap::with_capacity(schemas.len());
        let mut documents = HashMap::with_capacity(schemas.len());
        for (id, bytes) in schemas {
            let text = str::from_utf8(bytes).expect("cooked schema document is UTF-8");
            let document = serde_json::from_str(text).expect("cooked schema document is valid JSON");
            cooked.insert(*id, text);
            documents.insert(*id, document);
        }
        Self { index, cooked, documents, command_ids }
    }
}

include!(concat!(env!("OUT_DIR"), "/schema_registry.rs"));

fn registry() -> &'static SchemaRegistry {
    REGISTRY.get_or_init(|| SchemaRegistry::from_cooked(COOKED_INDEX, COOKED_SCHEMAS))
}

pub fn index() -> &'static str {
    registry().index
}

pub fn get(id: &str) -> Option<&'static str> {
    registry().cooked.get(id).copied()
}

pub fn seat(verb: &str) -> Option<&'static Value> {
    let registry = registry();
    registry.command_ids.iter().find_map(|id| {
        registry.documents.get(id.as_str()).filter(|document| {
            document.get("command").and_then(Value::as_str) == Some(verb)
        })
    })
}

pub fn commands() -> impl Iterator<Item = &'static Value> {
    let registry = registry();
    registry.command_ids.iter().filter_map(move |id| registry.documents.get(id.as_str()))
}

pub fn kernel() -> &'static Value {
    registry()
        .documents
        .get("rebis.command.v1")
        .and_then(|document| document.get("kernel"))
        .expect("build-time schema cooker guarantees rebis.command.v1 kernel")
}
