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

pub const DB_TYPES: [&str; 12] = [
    "text",
    "number",
    "checkbox",
    "date",
    "select",
    "multiSelect",
    "url",
    "email",
    "progress",
    "createdAt",
    "updatedAt",
    "relation",
];

pub fn is_checkbox(column: &DbColumn) -> bool {
    column.kind == "checkbox"
}

pub fn type_label(kind: &str) -> &'static str {
    match kind {
        "number" => "Number",
        "checkbox" => "Checkbox",
        "date" => "Date",
        "select" => "Select",
        "multiSelect" => "Multi-select",
        "url" => "URL",
        "email" => "Email",
        "progress" => "Progress",
        "createdAt" => "Created",
        "updatedAt" => "Updated",
        "relation" => "Relation",
        _ => "Text",
    }
}

pub fn type_glyph(kind: &str) -> &'static str {
    match kind {
        "number" => "#",
        "checkbox" => "☑",
        "date" => "◷",
        "select" => "▾",
        "multiSelect" => "≡",
        "url" => "↗",
        "email" => "@",
        "progress" => "◐",
        "createdAt" | "updatedAt" => "◷",
        "relation" => "↔",
        _ => "Aa",
    }
}

/// Change a column's type and coerce existing cell values to keep rendering
/// predictable: checkbox columns hold booleans, other columns hold strings.
pub fn set_column_type(data: &mut DbData, column_index: usize, kind: &str) -> bool {
    if !DB_TYPES.contains(&kind) {
        return false;
    }
    let Some(column) = data.columns.get_mut(column_index) else {
        return false;
    };
    if column.kind == kind {
        return false;
    }
    column.kind = kind.to_owned();
    if matches!(kind, "select" | "multiSelect") {
        column.options.get_or_insert_with(Vec::new);
    }
    let column_id = column.id.clone();
    for row in &mut data.rows {
        if let Some(value) = row.cells.get(&column_id).cloned() {
            let converted = if kind == "checkbox" {
                Value::Bool(cell_checked(Some(&value)))
            } else if value.is_boolean() {
                Value::String(cell_text(Some(&value)))
            } else {
                value
            };
            row.cells.insert(column_id.clone(), converted);
        }
    }
    true
}

pub fn remove_column(data: &mut DbData, column_index: usize) -> bool {
    if data.columns.len() <= 1 || column_index >= data.columns.len() {
        return false;
    }
    let column_id = data.columns.remove(column_index).id;
    for row in &mut data.rows {
        row.cells.remove(&column_id);
    }
    true
}

pub fn filters(data: &DbData) -> BTreeMap<String, String> {
    data.extra
        .get("filters")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| {
                    value.as_str().map(|text| (key.clone(), text.to_owned()))
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn set_filter(data: &mut DbData, col_id: &str, query: &str) {
    let filters = data
        .extra
        .entry("filters".to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if !filters.is_object() {
        *filters = Value::Object(Map::new());
    }
    if let Value::Object(map) = filters {
        if query.trim().is_empty() {
            map.remove(col_id);
        } else {
            map.insert(col_id.to_owned(), Value::String(query.to_owned()));
        }
    }
}

#[cfg(test)]
pub fn add_select_option(data: &mut DbData, column_index: usize, name: &str) -> bool {
    let name = name.trim();
    let Some(column) = data.columns.get_mut(column_index) else {
        return false;
    };
    if !matches!(column.kind.as_str(), "select" | "multiSelect") || name.is_empty() {
        return false;
    }
    let options = column.options.get_or_insert_with(Vec::new);
    if options.iter().any(|existing| existing == name) {
        return false;
    }
    options.push(name.to_owned());
    true
}

pub fn remove_select_option(data: &mut DbData, column_index: usize, option: &str) -> bool {
    let Some(column) = data.columns.get_mut(column_index) else {
        return false;
    };
    let Some(options) = column.options.as_mut() else {
        return false;
    };
    let before = options.len();
    options.retain(|existing| existing != option);
    if options.len() == before {
        return false;
    }
    let column_id = column.id.clone();
    for row in &mut data.rows {
        match row.cells.get(&column_id) {
            Some(Value::String(value)) if value == option => {
                row.cells
                    .insert(column_id.clone(), Value::String(String::new()));
            }
            Some(Value::Array(items)) => {
                let filtered: Vec<Value> = items
                    .iter()
                    .filter(|item| item.as_str() != Some(option))
                    .cloned()
                    .collect();
                row.cells.insert(column_id.clone(), Value::Array(filtered));
            }
            _ => {}
        }
    }
    true
}

pub fn set_column_options(data: &mut DbData, column_index: usize, options: Vec<String>) -> bool {
    let Some(column) = data.columns.get_mut(column_index) else {
        return false;
    };
    let mut cleaned: Vec<String> = Vec::new();
    for option in options {
        let option = option.trim().to_owned();
        if !option.is_empty() && !cleaned.contains(&option) {
            cleaned.push(option);
        }
    }
    column.options = Some(cleaned.clone());
    let column_id = column.id.clone();
    for row in &mut data.rows {
        match row.cells.get(&column_id) {
            Some(Value::String(value)) if !cleaned.contains(value) => {
                row.cells
                    .insert(column_id.clone(), Value::String(String::new()));
            }
            Some(Value::Array(items)) => {
                let kept: Vec<Value> = items
                    .iter()
                    .filter(|item| {
                        item.as_str()
                            .is_some_and(|text| cleaned.iter().any(|o| o == text))
                    })
                    .cloned()
                    .collect();
                row.cells.insert(column_id.clone(), Value::Array(kept));
            }
            _ => {}
        }
    }
    true
}

pub fn with_relation_cell(
    data_json: &str,
    row_index: usize,
    column_id: &str,
    doc_id: &str,
) -> Option<String> {
    let mut data = parse(data_json)?;
    if !data.columns.iter().any(|column| column.id == column_id) {
        return None;
    }
    let row = data.rows.get_mut(row_index)?;
    row.cells
        .insert(column_id.to_owned(), Value::String(doc_id.to_owned()));
    Some(to_json(&data))
}

pub fn with_column_options(
    data_json: &str,
    column_id: &str,
    options: Vec<String>,
) -> Option<String> {
    let mut data = parse(data_json)?;
    let index = data
        .columns
        .iter()
        .position(|column| column.id == column_id)?;
    set_column_options(&mut data, index, options);
    Some(to_json(&data))
}

pub fn select_cell_value(
    data: &mut DbData,
    row_index: usize,
    column_index: usize,
    option: &str,
    multi: bool,
) {
    let Some(column) = data.columns.get(column_index) else {
        return;
    };
    let column_id = column.id.clone();
    let Some(row) = data.rows.get_mut(row_index) else {
        return;
    };
    if !multi {
        row.cells
            .insert(column_id, Value::String(option.to_owned()));
        return;
    }
    let mut values: Vec<String> = row
        .cells
        .get(&column_id)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if let Some(position) = values.iter().position(|value| value == option) {
        values.remove(position);
    } else {
        values.push(option.to_owned());
    }
    row.cells.insert(
        column_id,
        Value::Array(values.into_iter().map(Value::String).collect()),
    );
}

pub fn sort_spec(data: &DbData) -> Option<(String, bool)> {
    let sort = data.extra.get("sort")?.as_object()?;
    let col_id = sort.get("colId")?.as_str()?.to_owned();
    let descending = sort.get("dir").and_then(Value::as_str) == Some("desc");
    Some((col_id, descending))
}

pub fn set_sort(data: &mut DbData, spec: Option<(&str, bool)>) {
    if let Some((col_id, descending)) = spec {
        data.extra.insert(
            "sort".to_owned(),
            serde_json::json!({
                "colId": col_id,
                "dir": if descending { "desc" } else { "asc" }
            }),
        );
    } else {
        data.extra.remove("sort");
    }
}

pub fn group_by(data: &DbData) -> Option<String> {
    data.extra
        .get("groupBy")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

pub fn set_group_by(data: &mut DbData, col_id: Option<&str>) {
    if let Some(col_id) = col_id {
        data.extra
            .insert("groupBy".to_owned(), Value::String(col_id.to_owned()));
    } else {
        data.extra.remove("groupBy");
    }
}

pub fn ensure_kanban_group(data: &mut DbData) -> bool {
    if let Some(current) = group_by(data) {
        if data
            .columns
            .iter()
            .any(|column| column.id == current && column.kind == "select")
        {
            return false;
        }
    }
    let select = data
        .columns
        .iter()
        .find(|column| column.kind == "select")
        .map(|column| column.id.clone());
    set_group_by(data, select.as_deref());
    true
}

pub fn display_order(data: &DbData) -> Vec<usize> {
    let active_filters: Vec<(String, String)> = filters(data)
        .into_iter()
        .filter(|(_, query)| !query.trim().is_empty())
        .map(|(col_id, query)| (col_id, query.to_lowercase()))
        .collect();
    let mut order: Vec<usize> = (0..data.rows.len())
        .filter(|&row_index| {
            active_filters.iter().all(|(col_id, query)| {
                let Some(column) = data.columns.iter().find(|column| &column.id == col_id) else {
                    return true;
                };
                let value = data.rows[row_index].cells.get(col_id);
                let searchable = if is_checkbox(column) {
                    cell_checked(value).to_string()
                } else {
                    cell_text(value)
                };
                searchable.to_lowercase().contains(query)
            })
        })
        .collect();
    let Some((col_id, descending)) = sort_spec(data) else {
        return order;
    };
    let Some(column) = data.columns.iter().find(|column| column.id == col_id) else {
        return order;
    };
    let key = |row: &DbRow| {
        let value = row.cells.get(&column.id);
        if is_checkbox(column) {
            if cell_checked(value) {
                "1".to_owned()
            } else {
                "0".to_owned()
            }
        } else {
            cell_text(value).to_lowercase()
        }
    };
    order.sort_by(|&left, &right| {
        let (left_key, right_key) = (key(&data.rows[left]), key(&data.rows[right]));
        let ordering = left_key.cmp(&right_key);
        if descending {
            ordering.reverse()
        } else {
            ordering
        }
    });
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relation_cell_updates_preserve_other_fields() {
        let source = serde_json::json!({
            "id": "db-1",
            "columns": [{ "id": "rel", "name": "Project", "type": "relation", "vendor": 1 }],
            "rows": [{ "id": "r1", "cells": {}, "extraRow": 2 }],
            "filters": { "rel": "a" }
        });
        let updated = with_relation_cell(&source.to_string(), 0, "rel", "doc-9").expect("cell");
        let value: Value = serde_json::from_str(&updated).expect("valid json");
        assert_eq!(value["rows"][0]["cells"]["rel"], "doc-9");
        assert_eq!(value["rows"][0]["extraRow"], 2);
        assert_eq!(value["filters"]["rel"], "a");
        assert_eq!(value["columns"][0]["vendor"], 1);
        assert!(with_relation_cell(&updated, 5, "rel", "doc-9").is_none());
        assert!(with_relation_cell(&updated, 0, "missing", "doc-9").is_none());
    }

    #[test]
    fn filters_and_select_options_round_trip() {
        let mut data = default_data();
        let column_id = data.columns[0].id.clone();
        data.columns[0].kind = "select".to_owned();
        data.columns[0].options = Some(vec!["Todo".to_owned(), "Done".to_owned()]);
        data.rows[0]
            .cells
            .insert(column_id.clone(), Value::String("Done".to_owned()));
        data.rows.push(DbRow {
            id: "r2".to_owned(),
            cells: [(column_id.clone(), Value::String("Todo".to_owned()))]
                .into_iter()
                .collect(),
            ..DbRow::default()
        });

        set_filter(&mut data, &column_id, "do");
        assert_eq!(
            filters(&data).get(&column_id).map(String::as_str),
            Some("do")
        );
        assert_eq!(display_order(&data), vec![0, 1]);
        set_filter(&mut data, &column_id, "done");
        assert_eq!(display_order(&data), vec![0]);
        set_filter(&mut data, &column_id, "");

        assert!(add_select_option(&mut data, 0, "Doing"));
        assert!(!add_select_option(&mut data, 0, "Doing"));
        assert!(!add_select_option(&mut data, 0, "  "));
        select_cell_value(&mut data, 1, 0, "Doing", false);
        assert_eq!(
            data.rows[1].cells.get(&column_id),
            Some(&Value::String("Doing".to_owned()))
        );
        data.columns[0].kind = "multiSelect".to_owned();
        select_cell_value(&mut data, 1, 0, "Todo", true);
        select_cell_value(&mut data, 1, 0, "Doing", true);
        assert_eq!(
            data.rows[1].cells.get(&column_id),
            Some(&Value::Array(vec![
                Value::String("Todo".to_owned()),
                Value::String("Doing".to_owned())
            ]))
        );
        assert!(remove_select_option(&mut data, 0, "Todo"));
        assert!(!remove_select_option(&mut data, 0, "Missing"));
        assert_eq!(
            data.rows[1].cells.get(&column_id),
            Some(&Value::Array(vec![Value::String("Doing".to_owned())]))
        );
        assert!(set_column_options(
            &mut data,
            0,
            vec!["Doing".to_owned(), "Doing".to_owned(), "  ".to_owned()]
        ));
        assert_eq!(data.columns[0].options, Some(vec!["Doing".to_owned()]));
        assert_eq!(
            data.rows[0].cells.get(&column_id),
            Some(&Value::String(String::new()))
        );
    }

    #[test]
    fn sort_and_kanban_group_specs_live_in_extra_fields() {
        let mut data = default_data();
        let column_id = data.columns[0].id.clone();
        data.rows[0]
            .cells
            .insert(column_id.clone(), Value::String("beta".to_owned()));
        data.rows.push(DbRow {
            id: "r2".to_owned(),
            cells: [(column_id.clone(), Value::String("alpha".to_owned()))]
                .into_iter()
                .collect(),
            ..DbRow::default()
        });
        set_sort(&mut data, Some((&column_id, false)));
        assert_eq!(sort_spec(&data), Some((column_id.clone(), false)));
        assert_eq!(display_order(&data), vec![1, 0]);
        set_sort(&mut data, Some((&column_id, true)));
        assert_eq!(display_order(&data), vec![0, 1]);
        set_sort(&mut data, None);
        assert_eq!(display_order(&data), vec![0, 1]);

        data.columns[0].kind = "select".to_owned();
        assert!(ensure_kanban_group(&mut data));
        assert_eq!(group_by(&data).as_deref(), Some(column_id.as_str()));
        assert!(!ensure_kanban_group(&mut data));
        set_group_by(&mut data, None);
        assert!(group_by(&data).is_none());
    }

    #[test]
    fn column_type_conversion_and_removal_are_safe() {
        let mut data = default_data();
        let column_id = data.columns[0].id.clone();
        data.rows[0]
            .cells
            .insert(column_id.clone(), Value::String("done".to_owned()));
        assert!(set_column_type(&mut data, 0, "checkbox"));
        assert_eq!(data.columns[0].kind, "checkbox");
        assert_eq!(
            data.rows[0].cells.get(&column_id),
            Some(&Value::Bool(false))
        );

        assert!(set_column_type(&mut data, 0, "text"));
        assert_eq!(
            data.rows[0].cells.get(&column_id),
            Some(&Value::String("false".to_owned()))
        );
        assert!(!set_column_type(&mut data, 0, "unknown"));
        assert!(!remove_column(&mut data, 0), "the last column stays");
        let mut second = default_data();
        second.columns.push(DbColumn {
            id: "c2".to_owned(),
            name: "Second".to_owned(),
            kind: "text".to_owned(),
            options: None,
            extra: Map::new(),
        });
        assert!(remove_column(&mut second, 0));
        assert_eq!(second.columns.len(), 1);
        assert_eq!(second.columns[0].id, "c2");
    }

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
