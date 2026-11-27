use super::*;
use std::collections::HashMap;

const TABLE_DIV_PREFIX: &str = "mdspdf-tbl-";

#[derive(Default)]
struct AstScan {
    tables: Vec<String>,
    has_br: bool,
}

pub(super) fn bridge_gfm_html_tables(
    input: &Path,
    task_dir: &Path,
    pandoc: &dyn DocumentConverter,
    budget: Budget,
) -> Result<Option<PathBuf>, Failure> {
    let source_text = fs::read_to_string(input).map_err(|e| process_error(e.into()))?;
    if !might_need_bridge(&source_text) {
        return Ok(None);
    }
    let gfm_json = task_dir.join("gfm-ast.json");
    pandoc
        .convert(
            &ConvertRequest {
                input,
                output: &gfm_json,
                from: Format::Gfm.name(),
                to: "json",
                resource_path: None,
                reference_doc: None,
                title: None,
            },
            budget,
        )
        .map_err(process_error)?;
    let bytes = fs::read(&gfm_json).map_err(|e| process_error(e.into()))?;
    let mut ast: Value = serde_json::from_slice(&bytes).map_err(|e| process_error(e.into()))?;
    let mut scan = AstScan::default();
    scan_ast(&ast, &mut scan);
    if scan.tables.is_empty() && !scan.has_br {
        return Ok(None);
    }
    let parsed_tables = if scan.tables.is_empty() {
        HashMap::new()
    } else {
        parse_html_tables(&scan.tables, task_dir, pandoc, budget)?
    };
    let mut next_table = 0usize;
    rewrite_ast(&mut ast, &parsed_tables, &mut next_table);
    let bridged = task_dir.join("bridged-gfm.json");
    let encoded = serde_json::to_vec(&ast).map_err(|e| process_error(e.into()))?;
    fs::write(&bridged, encoded).map_err(|e| process_error(e.into()))?;
    Ok(Some(bridged))
}

fn might_need_bridge(markdown: &str) -> bool {
    let lower = markdown.to_ascii_lowercase();
    lower.contains("<table") || lower.contains("<br")
}

fn parse_html_tables(
    tables: &[String],
    task_dir: &Path,
    pandoc: &dyn DocumentConverter,
    budget: Budget,
) -> Result<HashMap<usize, Vec<Value>>, Failure> {
    let mut batch = String::new();
    for (idx, html) in tables.iter().enumerate() {
        batch.push_str(&format!("<div id=\"{TABLE_DIV_PREFIX}{idx}\">\n"));
        batch.push_str(html);
        batch.push_str("\n</div>\n");
    }
    let html_path = task_dir.join("html-tables.html");
    let json_path = task_dir.join("html-tables.json");
    fs::write(&html_path, batch).map_err(|e| process_error(e.into()))?;
    pandoc
        .convert(
            &ConvertRequest {
                input: &html_path,
                output: &json_path,
                from: Format::Html.name(),
                to: "json",
                resource_path: None,
                reference_doc: None,
                title: None,
            },
            budget,
        )
        .map_err(process_error)?;
    let bytes = fs::read(&json_path).map_err(|e| process_error(e.into()))?;
    let ast: Value = serde_json::from_slice(&bytes).map_err(|e| process_error(e.into()))?;
    Ok(extract_div_tables(&ast))
}

fn extract_div_tables(ast: &Value) -> HashMap<usize, Vec<Value>> {
    let mut mapped = HashMap::new();
    let Some(blocks) = ast.get("blocks").and_then(Value::as_array) else {
        return mapped;
    };
    for block in blocks {
        if block.get("t").and_then(Value::as_str) != Some("Div") {
            continue;
        }
        let Some(content) = block.get("c").and_then(Value::as_array) else {
            continue;
        };
        let Some(id) = content
            .first()
            .and_then(Value::as_array)
            .and_then(|attr| attr.first())
            .and_then(Value::as_str)
            .and_then(|id| id.strip_prefix(TABLE_DIV_PREFIX))
            .and_then(|num| num.parse::<usize>().ok())
        else {
            continue;
        };
        if let Some(inner) = content.get(1).and_then(Value::as_array) {
            mapped.insert(id, inner.clone());
        }
    }
    mapped
}

fn is_raw_html_table_block(value: &Value) -> Option<&str> {
    if value.get("t").and_then(Value::as_str) != Some("RawBlock") {
        return None;
    }
    let content = value.get("c")?.as_array()?;
    if content.first()?.as_str()? != "html" {
        return None;
    }
    let html = content.get(1)?.as_str()?;
    html.to_ascii_lowercase().contains("<table").then_some(html)
}

fn is_raw_html_br_inline(value: &Value) -> bool {
    if value.get("t").and_then(Value::as_str) != Some("RawInline") {
        return false;
    }
    let Some(content) = value.get("c").and_then(Value::as_array) else {
        return false;
    };
    if content.first().and_then(Value::as_str) != Some("html") {
        return false;
    }
    let Some(raw) = content.get(1).and_then(Value::as_str) else {
        return false;
    };
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "<br>" | "<br/>" | "<br />"
    )
}

fn scan_ast(value: &Value, scan: &mut AstScan) {
    if let Some(html) = is_raw_html_table_block(value) {
        scan.tables.push(html.to_owned());
        return;
    }
    if is_raw_html_br_inline(value) {
        scan.has_br = true;
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                scan_ast(item, scan);
            }
        }
        Value::Object(map) => {
            for val in map.values() {
                scan_ast(val, scan);
            }
        }
        _ => {}
    }
}

fn rewrite_ast(value: &mut Value, tables: &HashMap<usize, Vec<Value>>, next_table: &mut usize) {
    if is_raw_html_br_inline(value) {
        *value = json!({"t": "LineBreak"});
        return;
    }
    match value {
        Value::Array(items) => {
            let mut updated = Vec::with_capacity(items.len());
            for mut item in items.drain(..) {
                if is_raw_html_table_block(&item).is_some() {
                    let idx = *next_table;
                    *next_table += 1;
                    if let Some(replacements) = tables.get(&idx) {
                        for mut block in replacements.clone() {
                            rewrite_br_only(&mut block);
                            updated.push(block);
                        }
                        continue;
                    }
                }
                rewrite_ast(&mut item, tables, next_table);
                updated.push(item);
            }
            *items = updated;
        }
        Value::Object(map) => {
            for val in map.values_mut() {
                rewrite_ast(val, tables, next_table);
            }
        }
        _ => {}
    }
}

fn rewrite_br_only(value: &mut Value) {
    if is_raw_html_br_inline(value) {
        *value = json!({"t": "LineBreak"});
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                rewrite_br_only(item);
            }
        }
        Value::Object(map) => {
            for val in map.values_mut() {
                rewrite_br_only(val);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_raw_html_tables_and_br_inlines_without_touching_code() {
        let mut ast = json!({
            "blocks": [
                {"t": "CodeBlock", "c": [["", [], []], "<table><tr><td>code</td></tr></table>"]},
                {"t": "Para", "c": [
                    {"t": "Str", "c": "Line1"},
                    {"t": "RawInline", "c": ["html", "<br>"]},
                    {"t": "Str", "c": "Line2"}
                ]},
                {"t": "RawBlock", "c": ["html", "<table><tr><td>A</td></tr></table>"]}
            ]
        });
        let mut scan = AstScan::default();
        scan_ast(&ast, &mut scan);
        assert!(scan.has_br);
        assert_eq!(scan.tables.len(), 1);

        let mut tables = HashMap::new();
        tables.insert(0, vec![json!({"t": "Table", "c": ["patched"]})]);
        let mut next = 0;
        rewrite_ast(&mut ast, &tables, &mut next);
        assert_eq!(next, 1);
        assert_eq!(ast["blocks"][0]["t"], "CodeBlock");
        assert_eq!(ast["blocks"][1]["c"][1]["t"], "LineBreak");
        assert_eq!(ast["blocks"][2]["t"], "Table");
    }
}
