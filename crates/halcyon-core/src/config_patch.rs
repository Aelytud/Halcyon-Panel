use std::collections::HashMap;

use crate::models::ServerPort;

/// Builds variable substitution map including `PORT_<NAME>` entries.
pub fn build_template_vars<S: std::hash::BuildHasher>(
    env_vars: &HashMap<String, String, S>,
    ports: &[ServerPort],
) -> HashMap<String, String> {
    let mut vars: HashMap<String, String> = env_vars
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    for port in ports {
        let key = format!(
            "PORT_{}",
            port.name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() {
                    c.to_ascii_uppercase()
                } else {
                    '_'
                })
                .collect::<String>()
        );
        vars.entry(key).or_insert_with(|| port.port.to_string());
    }
    if let Some(game_port) = ports.first() {
        vars.entry("SERVER_PORT".to_string())
            .or_insert_with(|| game_port.port.to_string());
    }
    vars
}

/// Replaces `{{KEY}}` placeholders in `raw` using `vars`.
pub fn substitute_placeholders<S: std::hash::BuildHasher>(
    raw: &str,
    vars: &HashMap<String, String, S>,
) -> String {
    let mut out = raw.to_string();
    for (k, v) in vars {
        let placeholder = format!("{{{{{k}}}}}");
        out = out.replace(&placeholder, v);
    }
    out
}

/// Applies `find` key/value overrides to a configuration file using the specified `parser`.
pub fn apply_config_patch<S: std::hash::BuildHasher>(
    parser: &str,
    content: &str,
    find: &HashMap<String, String, S>,
    vars: &HashMap<String, String, S>,
) -> Result<String, String> {
    let vars_std: HashMap<String, String> =
        vars.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let resolved: Vec<(String, String)> = find
        .iter()
        .map(|(k, v)| (k.clone(), substitute_placeholders(v, &vars_std)))
        .collect();

    match parser.to_ascii_lowercase().as_str() {
        "properties" | "ini" | "file" => Ok(patch_properties(content, &resolved)),
        "json" => patch_json(content, &resolved),
        "yaml" | "yml" => patch_yaml(content, &resolved),
        "xml" => Ok(patch_xml(content, &resolved)),
        other => Err(format!("unsupported config parser '{other}'")),
    }
}

fn patch_properties(content: &str, updates: &[(String, String)]) -> String {
    let mut lines: Vec<String> = content
        .replace("\r\n", "\n")
        .lines()
        .map(ToString::to_string)
        .collect();
    let mut seen = vec![false; updates.len()];

    for line in &mut lines {
        let replacement = {
            let trimmed = line.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
                None
            } else if let Some((lhs, _)) = trimmed.split_once('=') {
                let key = lhs.trim();
                updates
                    .iter()
                    .enumerate()
                    .find(|(_, (k, _))| key == k)
                    .map(|(idx, (k, v))| (idx, format!("{k}={v}")))
            } else {
                None
            }
        };
        if let Some((idx, new_line)) = replacement {
            *line = new_line;
            seen[idx] = true;
        }
    }

    for (idx, (k, v)) in updates.iter().enumerate() {
        if !seen[idx] {
            lines.push(format!("{k}={v}"));
        }
    }

    let mut out = lines.join("\n");
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn patch_json(content: &str, updates: &[(String, String)]) -> Result<String, String> {
    let mut root: serde_json::Value = if content.trim().is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_str(content).map_err(|e| format!("invalid JSON config: {e}"))?
    };

    for (path, raw_val) in updates {
        let parsed_val = parse_scalar_json(raw_val);
        set_json_path(&mut root, path, parsed_val)?;
    }

    let mut out = serde_json::to_string_pretty(&root)
        .map_err(|e| format!("failed to serialize JSON config: {e}"))?;
    out.push('\n');
    Ok(out)
}

fn parse_scalar_json(s: &str) -> serde_json::Value {
    if s == "true" {
        serde_json::Value::Bool(true)
    } else if s == "false" {
        serde_json::Value::Bool(false)
    } else if let Ok(i) = s.parse::<i64>() {
        serde_json::Value::Number(i.into())
    } else {
        serde_json::Value::String(s.to_string())
    }
}

fn set_json_path(
    root: &mut serde_json::Value,
    path: &str,
    val: serde_json::Value,
) -> Result<(), String> {
    let parts: Vec<&str> = path.split('.').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err("config key path must not be empty".to_string());
    }
    let mut cur = root;
    for seg in &parts[..parts.len() - 1] {
        let obj = cur
            .as_object_mut()
            .ok_or_else(|| format!("JSON path '{path}' traverses a non-object"))?;
        cur = obj
            .entry((*seg).to_string())
            .or_insert_with(|| serde_json::json!({}));
    }
    let last = parts[parts.len() - 1];
    let obj = cur
        .as_object_mut()
        .ok_or_else(|| format!("JSON path '{path}' target parent is not an object"))?;
    obj.insert(last.to_string(), val);
    Ok(())
}

fn patch_yaml(content: &str, updates: &[(String, String)]) -> Result<String, String> {
    let mut root: serde_yaml_ng::Value = if content.trim().is_empty() {
        serde_yaml_ng::Value::Mapping(serde_yaml_ng::Mapping::new())
    } else {
        serde_yaml_ng::from_str(content).map_err(|e| format!("invalid YAML config: {e}"))?
    };

    for (path, raw_val) in updates {
        let val = if raw_val == "true" {
            serde_yaml_ng::Value::Bool(true)
        } else if raw_val == "false" {
            serde_yaml_ng::Value::Bool(false)
        } else if let Ok(i) = raw_val.parse::<i64>() {
            serde_yaml_ng::Value::Number(i.into())
        } else {
            serde_yaml_ng::Value::String(raw_val.clone())
        };
        set_yaml_path(&mut root, path, val)?;
    }

    serde_yaml_ng::to_string(&root).map_err(|e| format!("failed to serialize YAML config: {e}"))
}

fn set_yaml_path(
    root: &mut serde_yaml_ng::Value,
    path: &str,
    val: serde_yaml_ng::Value,
) -> Result<(), String> {
    let parts: Vec<&str> = path.split('.').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err("config key path must not be empty".to_string());
    }
    let mut cur = root;
    for seg in &parts[..parts.len() - 1] {
        let map = cur
            .as_mapping_mut()
            .ok_or_else(|| format!("YAML path '{path}' traverses a non-mapping"))?;
        let key = serde_yaml_ng::Value::String((*seg).to_string());
        if !map.contains_key(&key) {
            map.insert(
                key.clone(),
                serde_yaml_ng::Value::Mapping(serde_yaml_ng::Mapping::new()),
            );
        }
        cur = map
            .get_mut(&key)
            .ok_or_else(|| format!("YAML key '{seg}' missing after insert"))?;
    }
    let last = serde_yaml_ng::Value::String(parts[parts.len() - 1].to_string());
    let map = cur
        .as_mapping_mut()
        .ok_or_else(|| format!("YAML path '{path}' target parent is not a mapping"))?;
    map.insert(last, val);
    Ok(())
}

fn patch_xml(content: &str, updates: &[(String, String)]) -> String {
    let mut out = content.to_string();
    for (key, val) in updates {
        let escaped = escape_xml_attr(val);
        let prop_prefix = format!("<property name=\"{key}\"");
        if let Some(start) = out.find(&prop_prefix)
            && let Some(end_rel) = out[start..].find('>')
        {
            let replacement = format!("<property name=\"{key}\" value=\"{escaped}\"/>");
            out.replace_range(start..=(start + end_rel), &replacement);
            continue;
        }
        let open_tag = format!("<{key}>");
        let close_tag = format!("</{key}>");
        if let Some(s) = out.find(&open_tag)
            && let Some(e_rel) = out[s + open_tag.len()..].find(&close_tag)
        {
            let val_start = s + open_tag.len();
            out.replace_range(val_start..val_start + e_rel, &escaped);
        }
    }
    out
}

fn escape_xml_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_properties_file() {
        let src = "# comment\nserver-port=25565\nmotd=Old\n";
        let find = HashMap::from([
            ("server-port".to_string(), "{{PORT_GAME}}".to_string()),
            ("enable-rcon".to_string(), "true".to_string()),
        ]);
        let vars = HashMap::from([("PORT_GAME".to_string(), "25566".to_string())]);
        let out = apply_config_patch("properties", src, &find, &vars).unwrap();
        assert!(out.contains("server-port=25566\n"));
        assert!(out.contains("motd=Old\n"));
        assert!(out.contains("enable-rcon=true\n"));
    }

    #[test]
    fn patches_xml_properties() {
        let src = "<ServerSettings>\n  <property name=\"ServerPort\" value=\"26900\"/>\n</ServerSettings>";
        let find = HashMap::from([("ServerPort".to_string(), "27000".to_string())]);
        let out = apply_config_patch("xml", src, &find, &HashMap::new()).unwrap();
        assert!(out.contains("value=\"27000\""));
    }

    #[test]
    fn patches_json_nested_paths() {
        let src = "{\"server\":{\"port\":25565}}";
        let find = HashMap::from([("server.port".to_string(), "25570".to_string())]);
        let out = apply_config_patch("json", src, &find, &HashMap::new()).unwrap();
        assert!(out.contains("\"port\": 25570"));
    }
}
