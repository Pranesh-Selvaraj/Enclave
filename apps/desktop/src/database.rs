//! Native database block model.
//!
//! The retired editor stored a single atom `database` node whose `attrs.data`
//! is a JSON string (`DBData`). This module reads and writes that exact shape,
//! preserving unknown fields so linked databases and newer columns keep their
//! data when the native table edits rows or cells.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

fn default_kind() -> String {
    "text".to_owned()
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct DbColumn {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(rename = "type", default = "default_kind")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<String>>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct DbRow {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub cells: BTreeMap<String, Value>,
    #[serde(rename = "createdAt", default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(rename = "updatedAt", default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct DbData {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default)]
    pub columns: Vec<DbColumn>,
    #[serde(default)]
    pub rows: Vec<DbRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

pub fn fresh_id(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    format!("{prefix}-{nanos:x}")
}

pub fn default_data() -> DbData {
    let now = chrono::Utc::now().to_rfc3339();
    DbData {
        id: Some(fresh_id("db")),
        columns: vec![DbColumn {
            id: fresh_id("col"),
            name: "Name".to_owned(),
            kind: "text".to_owned(),
            options: None,
            extra: Map::new(),
        }],
        rows: vec![DbRow {
            id: fresh_id("row"),
            cells: BTreeMap::new(),
            created_at: Some(now.clone()),
            updated_at: Some(now),
            extra: Map::new(),
        }],
        view: Some("table".to_owned()),
        extra: Map::new(),
    }
}

pub fn default_json() -> String {
    to_json(&default_data())
}

pub fn parse(json: &str) -> Option<DbData> {
    serde_json::from_str(json).ok()
}

pub fn to_json(data: &DbData) -> String {
    serde_json::to_string(data).unwrap_or_else(|_| "{}".to_owned())
}

pub fn cell_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(value)) => value.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    }
}

pub fn cell_checked(value: Option<&Value>) -> bool {
    value.and_then(Value::as_bool).unwrap_or(false)
}

pub fn is_checkbox(column: &DbColumn) -> bool {
    column.kind == "checkbox"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_database_round_trips_and_preserves_unknown_fields() {
        let default = default_data();
        assert_eq!(default.columns.len(), 1);
        assert_eq!(default.rows.len(), 1);
        assert_eq!(default.view.as_deref(), Some("table"));
        assert!(parse(&to_json(&default)).is_some());

        let source = serde_json::json!({
            "id": "db-1",
            "columns": [{
                "id": "c1",
                "name": "Done",
                "type": "checkbox",
                "options": ["yes", "no"],
                "vendorFlag": true
            }],
            "rows": [{
                "id": "r1",
                "cells": { "c1": true, "other": ["a", "b"] },
                "createdAt": "2026-01-01T00:00:00Z",
                "extraRow": 7
            }],
            "view": "kanban",
            "groupBy": "c1",
            "sort": { "colId": "c1", "dir": "asc" }
        });
        let parsed = parse(&source.to_string()).expect("old database JSON");
        let out: Value = serde_json::from_str(&to_json(&parsed)).expect("valid JSON");
        assert_eq!(out["groupBy"], "c1");
        assert_eq!(out["sort"]["dir"], "asc");
        assert_eq!(out["columns"][0]["vendorFlag"], true);
        assert_eq!(out["rows"][0]["extraRow"], 7);
        assert!(cell_checked(parsed.rows[0].cells.get("c1")));
        assert_eq!(cell_text(parsed.rows[0].cells.get("other")), "a, b");
    }
}
