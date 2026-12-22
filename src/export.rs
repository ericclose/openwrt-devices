use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::fs;

pub fn generate_html_from_file(input: &str, output: &str, template: &str) -> Result<()> {
    let raw = fs::read_to_string(input).with_context(|| format!("Failed to read {}", input))?;
    let data: Value = serde_json::from_str(&raw).with_context(|| format!("Invalid JSON in {}", input))?;
    let payload = if data.is_object() {
        json!({
            "metadata": data.get("metadata").cloned().unwrap_or_else(|| json!({})),
            "devices": data.get("devices").cloned().unwrap_or_else(|| json!([]))
        })
    } else {
        data
    };
    generate_html_from_json_str(&serde_json::to_string(&payload)?, output, template)
}

pub fn generate_html_from_json_str(json_str: &str, output: &str, template: &str) -> Result<()> {
    let tpl = fs::read_to_string(template).with_context(|| format!("Template {} not found", template))?;
    // Escape "</" -> "<\/" (valid JSON) so "</script>" inside data can never break out of <script>
    let safe_json = if json_str.contains("</") {
        std::borrow::Cow::Owned(json_str.replace("</", r"<\/"))
    } else {
        std::borrow::Cow::Borrowed(json_str)
    };
    // Replace only the first matching placeholder so JSON content containing the other token is never re-expanded
    let rendered = if tpl.contains("__EMBEDDED_JSON__") {
        tpl.replacen("__EMBEDDED_JSON__", &safe_json, 1)
    } else {
        tpl.replacen("__DATA_JSON__", &safe_json, 1)
    };
    fs::write(output, &rendered).with_context(|| format!("Failed to write {}", output))?;
    println!("Successfully generated {} ({:.2} MB).", output, rendered.len() as f64 / 1_048_576.0);
    Ok(())
}
