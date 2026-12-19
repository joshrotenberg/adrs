//! `outputSchema` and `structuredContent` (#440).
//!
//! Every tool with an `outputSchema` is called and its `structuredContent`
//! is checked against that schema, so a response type and the schema
//! derived from it cannot drift apart.

use super::*;
use serde_json::Value;

/// Check `value` against the subset of JSON Schema that schemars emits:
/// `type`, `properties`, `required`, `items`, `$ref` into `$defs`, `anyOf`,
/// `oneOf` and `enum`. Also fails on an object key the schema does not
/// list, which plain JSON Schema would allow, so a field added to a response
/// without its type cannot slip through. Returns the first mismatch.
fn check(value: &Value, schema: &Value, root: &Value, at: &str) -> Result<(), String> {
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        let name = reference.strip_prefix("#/$defs/").expect("local $ref");
        return check(value, &root["$defs"][name], root, at);
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(options) = schema.get(key).and_then(Value::as_array) {
            if options.iter().any(|s| check(value, s, root, at).is_ok()) {
                return Ok(());
            }
            return Err(format!("{at}: {value} matches no {key} option"));
        }
    }
    if let Some(allowed) = schema.get("enum").and_then(Value::as_array)
        && !allowed.contains(value)
    {
        return Err(format!("{at}: {value} not in {allowed:?}"));
    }
    if let Some(ty) = schema.get("type") {
        let types: Vec<&str> = match ty {
            Value::String(t) => vec![t.as_str()],
            Value::Array(ts) => ts.iter().filter_map(Value::as_str).collect(),
            _ => vec![],
        };
        let actual = match value {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(n) if n.is_i64() || n.is_u64() => "integer",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        };
        let ok = types.contains(&actual) || (actual == "integer" && types.contains(&"number"));
        if !ok {
            return Err(format!("{at}: {actual} where schema says {types:?}"));
        }
    }
    match value {
        Value::Object(map) => {
            let props = schema.get("properties").and_then(Value::as_object);
            for key in schema
                .get("required")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if !map.contains_key(key) {
                    return Err(format!("{at}: missing required {key}"));
                }
            }
            if let Some(props) = props {
                for (key, item) in map {
                    let Some(sub) = props.get(key) else {
                        return Err(format!("{at}: {key} is not in the schema"));
                    };
                    check(item, sub, root, &format!("{at}.{key}"))?;
                }
            }
        }
        Value::Array(items) => {
            if let Some(sub) = schema.get("items") {
                for (i, item) in items.iter().enumerate() {
                    check(item, sub, root, &format!("{at}[{i}]"))?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

#[test]
fn checker_catches_drift() {
    let schema = json!({
        "type": "object",
        "properties": {"a": {"type": "integer"}, "b": {"$ref": "#/$defs/B"}},
        "required": ["a"],
        "$defs": {"B": {"type": ["string", "null"]}}
    });
    assert!(check(&json!({"a": 1, "b": null}), &schema, &schema, "$").is_ok());
    assert!(check(&json!({"a": "1"}), &schema, &schema, "$").is_err());
    assert!(check(&json!({"b": "x"}), &schema, &schema, "$").is_err());
    assert!(check(&json!({"a": 1, "c": 2}), &schema, &schema, "$").is_err());
    assert!(check(&json!({"a": 1, "b": 2}), &schema, &schema, "$").is_err());
}

/// Tools that deliberately have no `outputSchema`.
///
/// `export_adrs` returns a JSON-ADR document, which carries its own
/// `$schema` URL (schema/json-adr/v1.json in the repository).
const WITHOUT_SCHEMA: &[&str] = &["export_adrs"];

#[tokio::test]
async fn test_tools_publish_object_output_schemas() {
    let (client, _tmp) = setup_client(true).await;
    for tool in client.list_all_tools().await.unwrap() {
        if WITHOUT_SCHEMA.contains(&tool.name.as_str()) {
            assert!(tool.output_schema.is_none(), "{}", tool.name);
            continue;
        }
        let schema = tool
            .output_schema
            .unwrap_or_else(|| panic!("{} has no outputSchema", tool.name));
        assert_eq!(schema["type"], "object", "{}", tool.name);
    }
}

#[tokio::test]
async fn test_structured_content_matches_output_schema() {
    let (client, tmp) = setup_client(true).await;
    let schemas: std::collections::HashMap<String, Value> = client
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .filter_map(|t| Some((t.name, t.output_schema?)))
        .collect();

    // Each call in order; later ones rely on what earlier ones created.
    let calls = [
        ("get_repository_info", json!({})),
        (
            "create_adr",
            json!({"title": "Use PostgreSQL", "context": "We need SQL.",
                   "tags": ["database"], "decision_makers": ["Ana"]}),
        ),
        (
            "create_adr",
            json!({"title": "Use SQLite", "supersedes": 2}),
        ),
        ("list_adrs", json!({})),
        ("list_adrs", json!({"limit": 1})),
        ("get_adr", json!({"number": 2})),
        ("search_adrs", json!({"query": "SQL"})),
        ("get_related_adrs", json!({"number": 2})),
        ("validate_adr", json!({"number": 2})),
        ("suggest_tags", json!({"number": 2})),
        ("run_doctor", json!({})),
        ("list_templates", json!({})),
        ("list_templates", json!({"format": "madr"})),
        (
            "update_content",
            json!({"number": 2, "title": "Use Postgres"}),
        ),
        ("update_status", json!({"number": 3, "status": "accepted"})),
        (
            "link_adrs",
            json!({"source": 3, "target": 1, "link_type": "relates-to"}),
        ),
        ("update_content", json!({"number": 3, "context": "Small."})),
        ("update_tags", json!({"number": 3, "tags": ["storage"]})),
        (
            "bulk_update_status",
            json!({"numbers": [1, 3, 99], "status": "accepted"}),
        ),
        ("init_repository", json!({})),
    ];
    let optional = ["get_adr_sections", "compare_adrs"];
    let mut covered = std::collections::HashSet::new();
    let run = |name: &'static str, args: Value| {
        let client = &client;
        let schemas = &schemas;
        async move {
            let result = client.call_tool(name, args.clone()).await.unwrap();
            assert!(!result.is_error, "{name} {args}: {}", result.all_text());
            let text: Value = serde_json::from_str(&result.all_text()).unwrap();
            let structured = result
                .structured_content
                .unwrap_or_else(|| panic!("{name} returned no structuredContent"));
            assert_eq!(
                structured, text,
                "{name}: text and structuredContent differ"
            );
            let schema = &schemas[name];
            check(&structured, schema, schema, name)
                .unwrap_or_else(|e| panic!("{name} {args}: {e}\n{structured}"));
        }
    };
    for (name, args) in calls {
        run(name, args).await;
        covered.insert(name);
    }
    for name in optional {
        if schemas.contains_key(name) {
            let args = if name == "compare_adrs" {
                json!({"source": 2, "target": 3})
            } else {
                json!({"number": 2})
            };
            run(name, args).await;
            covered.insert(name);
        }
    }
    let missing: Vec<_> = schemas
        .keys()
        .filter(|n| !covered.contains(n.as_str()))
        .collect();
    assert!(missing.is_empty(), "no call covers {missing:?}");
    drop(tmp);
}
