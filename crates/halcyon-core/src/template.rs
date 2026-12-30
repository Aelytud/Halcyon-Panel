use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::models::{PortExposure, PortProtocol, RuntimeKind, SchedulingMode, ServerPort};

#[derive(Debug, Error)]
pub enum TemplateError {
    #[error("YAML parse error: {0}")]
    Yaml(#[from] serde_yaml_ng::Error),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid template: {0}")]
    Validation(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GameTemplate {
    pub api_version: String,
    pub kind: String,
    pub metadata: TemplateMetadata,
    pub spec: TemplateSpec,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateMetadata {
    pub id: String,
    pub name: String,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default = "default_source")]
    pub source: String,
    #[serde(default)]
    pub description: String,
}

fn default_category() -> String {
    "game".to_string()
}

fn default_source() -> String {
    "native".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateSpec {
    pub runtime: RuntimeKind,
    pub image: ImageSpec,
    pub startup: StartupSpec,
    #[serde(default)]
    pub ports: Vec<TemplatePort>,
    pub storage: StorageSpec,
    #[serde(default)]
    pub resources: TemplateResources,
    #[serde(default)]
    pub scheduling: TemplateScheduling,
    #[serde(default)]
    pub variables: Vec<TemplateVariable>,
    #[serde(default)]
    pub config_files: Vec<ConfigFileSpec>,
    #[serde(default)]
    pub install: Option<InstallSpec>,
    #[serde(default)]
    pub query: QuerySpec,
    #[serde(default)]
    pub mods: ModsSpec,
    #[serde(default)]
    pub dns: TemplateDns,
}

/// How the game finds a server by name.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateDns {
    /// SRV record the game client looks up, e.g. `minecraft` for `_minecraft._tcp.<name>`.
    /// Without it players need `name:port` unless the game runs on its default port.
    #[serde(default)]
    pub srv: Option<SrvSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SrvSpec {
    pub service: String,
    /// Name of the port in `ports` the record points at.
    pub port: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImageSpec {
    pub default: String,
    #[serde(default)]
    pub alternatives: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StartupSpec {
    pub command: String,
    #[serde(default)]
    pub stop: StopSpec,
    #[serde(default)]
    pub done_marker: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StopSpec {
    #[serde(default = "default_stop_method")]
    pub method: String,
    #[serde(default)]
    pub command: String,
    #[serde(default = "default_stop_timeout")]
    pub timeout_seconds: u32,
}

fn default_stop_method() -> String {
    "signal".to_string()
}

fn default_stop_timeout() -> u32 {
    30
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplatePort {
    pub name: String,
    pub port: i32,
    pub protocol: PortProtocol,
    #[serde(default)]
    pub exposure: PortExposure,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StorageSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_class: Option<String>,
    #[serde(default = "default_size_gi")]
    pub size_gi: i32,
    #[serde(default = "default_mount_path")]
    pub mount_path: String,
}

impl StorageSpec {
    /// Returns the non-empty configured `StorageClass`, if any.
    pub fn effective_storage_class(&self) -> Option<&str> {
        self.storage_class
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
}

fn default_size_gi() -> i32 {
    20
}

fn default_mount_path() -> String {
    "/home/container".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateResources {
    #[serde(default = "default_requests")]
    pub requests: ResourcePair,
    #[serde(default = "default_limits")]
    pub limits: ResourcePair,
}

impl Default for TemplateResources {
    fn default() -> Self {
        Self {
            requests: default_requests(),
            limits: default_limits(),
        }
    }
}

fn default_requests() -> ResourcePair {
    ResourcePair {
        cpu: "1000m".to_string(),
        memory: "2Gi".to_string(),
    }
}

fn default_limits() -> ResourcePair {
    ResourcePair {
        cpu: "4000m".to_string(),
        memory: "4Gi".to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ResourcePair {
    pub cpu: String,
    pub memory: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateScheduling {
    #[serde(default)]
    pub default_mode: SchedulingMode,
    #[serde(default)]
    pub node_selector_labels: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateVariable {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub default: String,
    #[serde(default)]
    pub rules: String,
    #[serde(default = "default_true")]
    pub user_editable: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConfigFileSpec {
    pub path: String,
    #[serde(default = "default_parser")]
    pub parser: String,
    #[serde(default)]
    pub find: HashMap<String, String>,
}

fn default_parser() -> String {
    "properties".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct InstallSpec {
    pub image: String,
    #[serde(default = "default_entrypoint")]
    pub entrypoint: String,
    pub script: String,
}

fn default_entrypoint() -> String {
    "bash".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct QuerySpec {
    /// How the game tells its version and players: `minecraft`, `beammp`, `steam` (or `a2s`), otherwise `none`.
    #[serde(default = "default_query_protocol")]
    pub protocol: String,
}

fn default_query_protocol() -> String {
    "none".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModsSpec {
    #[serde(default)]
    pub providers: Vec<String>,
}

impl GameTemplate {
    pub fn from_yaml(yaml_str: &str) -> Result<Self, TemplateError> {
        let tpl: Self = serde_yaml_ng::from_str(yaml_str)?;
        tpl.validate()?;
        Ok(tpl)
    }

    pub fn to_yaml(&self) -> Result<String, TemplateError> {
        Ok(serde_yaml_ng::to_string(self)?)
    }

    pub fn validate(&self) -> Result<(), TemplateError> {
        if self.api_version != "halcyon.io/v1alpha1" {
            return Err(TemplateError::Validation(format!(
                "unsupported apiVersion '{}'",
                self.api_version
            )));
        }
        if self.kind != "GameTemplate" {
            return Err(TemplateError::Validation(format!(
                "unsupported kind '{}'",
                self.kind
            )));
        }
        if self.metadata.id.trim().is_empty() {
            return Err(TemplateError::Validation(
                "metadata.id must not be empty".to_string(),
            ));
        }
        if self.spec.image.default.trim().is_empty() {
            return Err(TemplateError::Validation(
                "spec.image.default must not be empty".to_string(),
            ));
        }
        if self.spec.storage.size_gi <= 0 {
            return Err(TemplateError::Validation(
                "spec.storage.sizeGi must be positive".to_string(),
            ));
        }
        for port in &self.spec.ports {
            if !(1..=65535).contains(&port.port) {
                return Err(TemplateError::Validation(format!(
                    "port {} out of valid 1..=65535 range",
                    port.port
                )));
            }
        }
        Ok(())
    }

    /// Renders `spec.startup.command` by substituting `{{VAR}}` placeholders with
    /// provided values or template defaults (for preview/display).
    pub fn render_startup(&self, overrides: &HashMap<String, String>) -> String {
        let mut merged = HashMap::new();
        for var in &self.spec.variables {
            merged.insert(var.key.clone(), var.default.clone());
        }
        for (k, v) in overrides {
            merged.insert(k.clone(), v.clone());
        }
        for port in &self.spec.ports {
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
            merged.entry(key).or_insert_with(|| port.port.to_string());
        }

        let mut cmd = self.spec.startup.command.clone();
        for (key, value) in &merged {
            let placeholder = format!("{{{{{key}}}}}");
            cmd = cmd.replace(&placeholder, value);
        }
        cmd
    }

    /// Validates and merges user-supplied environment variable overrides against template
    /// declarations (`user_editable`, `rules`) and safe environment variable naming rules.
    pub fn validate_env_vars(
        &self,
        overrides: &HashMap<String, String>,
        is_admin: bool,
    ) -> Result<HashMap<String, String>, TemplateError> {
        let mut merged = HashMap::new();
        for var in &self.spec.variables {
            merged.insert(var.key.clone(), var.default.clone());
        }

        for (key, value) in overrides {
            if !is_valid_env_key(key) {
                return Err(TemplateError::Validation(format!(
                    "invalid environment variable key '{key}'"
                )));
            }
            if value.contains('\0') {
                return Err(TemplateError::Validation(format!(
                    "environment variable '{key}' contains invalid NUL byte"
                )));
            }
            if let Some(decl) = self.spec.variables.iter().find(|v| &v.key == key) {
                if !decl.user_editable && !is_admin && value != &decl.default {
                    return Err(TemplateError::Validation(format!(
                        "variable '{key}' is not user-editable"
                    )));
                }
            } else if !is_admin {
                return Err(TemplateError::Validation(format!(
                    "undeclared environment variable '{key}' requires admin privileges"
                )));
            }
            merged.insert(key.clone(), value.clone());
        }

        for var in &self.spec.variables {
            let val = merged.get(&var.key).map_or_default(String::as_str);
            validate_variable_rules(&var.key, val, &var.rules)?;
        }

        Ok(merged)
    }

    /// Validates a full-map `envVars` replacement on server update (`PATCH /servers/{id}`).
    ///
    /// Admins replace the full map (allowing deletion of custom variables; omitted declared
    /// variables revert to template defaults). Non-admins keep existing locked or undeclared
    /// variables unchanged while updating or resetting user-editable variables.
    pub fn validate_env_vars_update(
        &self,
        existing: &HashMap<String, String>,
        requested: &HashMap<String, String>,
        is_admin: bool,
    ) -> Result<HashMap<String, String>, TemplateError> {
        if is_admin {
            return self.validate_env_vars(requested, true);
        }

        let mut merged = HashMap::new();
        for var in &self.spec.variables {
            let val = if var.user_editable {
                var.default.clone()
            } else {
                existing
                    .get(&var.key)
                    .cloned()
                    .unwrap_or_else(|| var.default.clone())
            };
            merged.insert(var.key.clone(), val);
        }
        for (k, v) in existing {
            if !self.spec.variables.iter().any(|var| &var.key == k) {
                merged.insert(k.clone(), v.clone());
            }
        }

        for (key, value) in requested {
            if !is_valid_env_key(key) {
                return Err(TemplateError::Validation(format!(
                    "invalid environment variable key '{key}'"
                )));
            }
            if value.contains('\0') {
                return Err(TemplateError::Validation(format!(
                    "environment variable '{key}' contains invalid NUL byte"
                )));
            }
            if let Some(decl) = self.spec.variables.iter().find(|v| &v.key == key) {
                if decl.user_editable {
                    merged.insert(key.clone(), value.clone());
                } else {
                    let current = existing.get(key).unwrap_or(&decl.default);
                    if value != current {
                        return Err(TemplateError::Validation(format!(
                            "variable '{key}' is not user-editable"
                        )));
                    }
                }
            } else if existing.get(key) != Some(value) {
                return Err(TemplateError::Validation(format!(
                    "undeclared environment variable '{key}' requires admin privileges"
                )));
            }
        }

        for var in &self.spec.variables {
            let val = merged.get(&var.key).map_or_default(String::as_str);
            validate_variable_rules(&var.key, val, &var.rules)?;
        }

        Ok(merged)
    }

    /// Renders a shell-safe startup script that references container environment variables
    /// (`"${VAR}"` / `${VAR}`) instead of interpolating user-controlled strings, and uses
    /// `exec` for simple single commands so PID 1 receives `SIGTERM`.
    pub fn render_safe_startup_script(&self, ports: &[ServerPort]) -> String {
        let mut allowed_keys: Vec<String> =
            self.spec.variables.iter().map(|v| v.key.clone()).collect();
        allowed_keys.push("SERVER_MEMORY".to_string());
        allowed_keys.push("SERVER_IP".to_string());
        allowed_keys.push("SERVER_PORT".to_string());
        for port in &self.spec.ports {
            allowed_keys.push(port_env_key(&port.name));
        }
        for port in ports {
            allowed_keys.push(port_env_key(&port.name));
        }

        let raw = self.spec.startup.command.trim();
        let mut out = String::with_capacity(raw.len() + 16);
        let mut idx = 0;
        let mut in_double_quotes = false;
        let mut in_single_quotes = false;
        let mut escaped = false;

        while idx < raw.len() {
            let rest = &raw[idx..];
            if !in_single_quotes
                && !escaped
                && rest.starts_with("{{")
                && let Some(end_rel) = rest[2..].find("}}")
            {
                let key = rest[2..2 + end_rel].trim();
                if is_valid_env_key(key)
                    && (allowed_keys.iter().any(|k| k == key) || key.starts_with("PORT_"))
                {
                    let prev_char = raw[..idx].chars().next_back();
                    let next_char = raw[idx + 2 + end_rel + 2..].chars().next();
                    let is_standalone = !in_double_quotes
                        && prev_char.is_none_or(char::is_whitespace)
                        && next_char.is_none_or(char::is_whitespace);
                    if is_standalone {
                        let _ = write!(out, "\"${{{key}}}\"");
                    } else {
                        let _ = write!(out, "${{{key}}}");
                    }
                    idx += 2 + end_rel + 2;
                    continue;
                }
            }

            let Some(ch) = rest.chars().next() else {
                break;
            };
            if escaped {
                escaped = false;
            } else if ch == '\\' && !in_single_quotes {
                escaped = true;
            } else if ch == '"' && !in_single_quotes {
                in_double_quotes = !in_double_quotes;
            } else if ch == '\'' && !in_double_quotes {
                in_single_quotes = !in_single_quotes;
            }
            out.push(ch);
            idx += ch.len_utf8();
        }

        let trimmed = out.trim();
        let is_simple_command = !trimmed.is_empty()
            && !trimmed.starts_with("exec ")
            && !trimmed.contains('\n')
            && !trimmed.contains(';')
            && !trimmed.contains("&&")
            && !trimmed.contains("||")
            && !trimmed.contains('|');
        if is_simple_command {
            format!("exec {trimmed}")
        } else {
            trimmed.to_string()
        }
    }
}

pub fn port_env_key(port_name: &str) -> String {
    format!(
        "PORT_{}",
        port_name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            })
            .collect::<String>()
    )
}

pub fn is_valid_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn validate_variable_rules(key: &str, value: &str, rules: &str) -> Result<(), TemplateError> {
    if rules.trim().is_empty() {
        return Ok(());
    }
    let parts: Vec<&str> = rules
        .split('|')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let is_nullable = parts.contains(&"nullable");
    if value.trim().is_empty() {
        if parts.contains(&"required") && !is_nullable {
            return Err(TemplateError::Validation(format!(
                "variable '{key}' is required"
            )));
        }
        if is_nullable {
            return Ok(());
        }
    }

    for rule in parts {
        if rule == "required" || rule == "nullable" || rule == "string" {
            continue;
        }
        if rule == "integer" {
            if value.trim().parse::<i64>().is_err() {
                return Err(TemplateError::Validation(format!(
                    "variable '{key}' must be an integer"
                )));
            }
        } else if rule == "numeric" {
            if value.trim().parse::<f64>().is_err() {
                return Err(TemplateError::Validation(format!(
                    "variable '{key}' must be numeric"
                )));
            }
        } else if rule == "boolean" {
            let lower = value.trim().to_ascii_lowercase();
            if !matches!(lower.as_str(), "true" | "false" | "1" | "0" | "yes" | "no") {
                return Err(TemplateError::Validation(format!(
                    "variable '{key}' must be a boolean"
                )));
            }
        } else if rule == "alpha_dash" {
            if !value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                return Err(TemplateError::Validation(format!(
                    "variable '{key}' must contain only alphanumeric, '-', or '_' characters"
                )));
            }
        } else if let Some(min_str) = rule.strip_prefix("min:") {
            if let Ok(min_val) = min_str.parse::<i64>() {
                if let Ok(n) = value.trim().parse::<i64>() {
                    if n < min_val {
                        return Err(TemplateError::Validation(format!(
                            "variable '{key}' must be >= {min_val}"
                        )));
                    }
                } else if min_val > 0 && usize::try_from(min_val).is_ok_and(|m| value.len() < m) {
                    return Err(TemplateError::Validation(format!(
                        "variable '{key}' must be at least {min_val} characters"
                    )));
                }
            }
        } else if let Some(max_str) = rule.strip_prefix("max:") {
            if let Ok(max_val) = max_str.parse::<i64>() {
                if let Ok(n) = value.trim().parse::<i64>() {
                    if n > max_val {
                        return Err(TemplateError::Validation(format!(
                            "variable '{key}' must be <= {max_val}"
                        )));
                    }
                } else if max_val >= 0 && usize::try_from(max_val).is_ok_and(|m| value.len() > m) {
                    return Err(TemplateError::Validation(format!(
                        "variable '{key}' must be at most {max_val} characters"
                    )));
                }
            }
        } else if let Some(allowed) = rule.strip_prefix("in:") {
            let options: Vec<&str> = allowed.split(',').map(str::trim).collect();
            if !options.contains(&value.trim()) {
                return Err(TemplateError::Validation(format!(
                    "variable '{key}' must be one of: {allowed}"
                )));
            }
        }
    }
    Ok(())
}

pub fn load_templates_from_dir(dir: &Path) -> Result<Vec<(String, GameTemplate)>, TemplateError> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut entries: Vec<_> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| matches!(p.extension().and_then(|s| s.to_str()), Some("yaml" | "yml")))
        .collect();
    entries.sort();

    let mut out = Vec::with_capacity(entries.len());
    for path in entries {
        let raw = fs::read_to_string(&path)?;
        let tpl = GameTemplate::from_yaml(&raw)?;
        out.push((raw, tpl));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn loads_and_validates_builtin_templates() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let templates_dir = manifest_dir
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("examples/templates");
        let loaded = load_templates_from_dir(&templates_dir).expect("load builtin templates");
        assert!(
            loaded.len() >= 3,
            "expected at least 3 builtin templates, got {}",
            loaded.len()
        );
        let ids: Vec<_> = loaded.iter().map(|(_, t)| t.metadata.id.as_str()).collect();
        assert!(ids.contains(&"minecraft-paper"));
        assert!(ids.contains(&"satisfactory"));
        assert!(ids.contains(&"7dtd"));
        assert!(
            loaded
                .iter()
                .all(|(_, t)| t.spec.runtime == RuntimeKind::K8sPod),
            "builtin templates must use an implemented runtime"
        );
    }

    #[test]
    fn renders_startup_command_with_overrides_and_defaults() {
        let yaml = include_str!("../../../examples/templates/minecraft-paper.yaml");
        let tpl = GameTemplate::from_yaml(yaml).unwrap();
        let mut vars = HashMap::new();
        vars.insert("SERVER_MEMORY".to_string(), "6144".to_string());
        let cmd = tpl.render_startup(&vars);
        assert!(cmd.contains("-Xmx6144M"));
        assert!(cmd.contains("-jar server.jar nogui"));
    }

    #[test]
    fn renders_safe_startup_script_without_command_injection() {
        let yaml = include_str!("../../../examples/templates/minecraft-paper.yaml");
        let tpl = GameTemplate::from_yaml(yaml).unwrap();
        let script = tpl.render_safe_startup_script(&[]);
        assert!(script.starts_with("exec java "));
        assert!(script.contains("-Xmx${SERVER_MEMORY}M"));
        assert!(script.contains("-jar \"${SERVER_JARFILE}\" nogui"));
        assert!(!script.contains("6144"));
    }

    #[test]
    fn validates_env_vars_and_enforces_user_editable_and_rules() {
        let yaml = include_str!("../../../examples/templates/minecraft-paper.yaml");
        let mut tpl = GameTemplate::from_yaml(yaml).unwrap();
        tpl.spec.variables[0].user_editable = false;

        let mut bad_undeclared = HashMap::new();
        bad_undeclared.insert("LD_PRELOAD".to_string(), "/tmp/evil.so".to_string());
        assert!(tpl.validate_env_vars(&bad_undeclared, false).is_err());

        let mut bad_locked = HashMap::new();
        bad_locked.insert(
            "SERVER_JARFILE".to_string(),
            "server.jar; touch /tmp/pwned".to_string(),
        );
        assert!(tpl.validate_env_vars(&bad_locked, false).is_err());
        assert!(tpl.validate_env_vars(&bad_locked, true).is_ok());

        let mut bad_int = HashMap::new();
        bad_int.insert("SERVER_MEMORY".to_string(), "not-an-int".to_string());
        assert!(tpl.validate_env_vars(&bad_int, false).is_err());

        let mut ok = HashMap::new();
        ok.insert("SERVER_MEMORY".to_string(), "4096".to_string());
        assert!(tpl.validate_env_vars(&ok, false).is_ok());
    }

    #[test]
    fn validates_env_vars_update_supports_admin_delete_and_preserves_non_admin_locked() {
        let yaml = include_str!("../../../examples/templates/minecraft-paper.yaml");
        let mut tpl = GameTemplate::from_yaml(yaml).unwrap();
        tpl.spec.variables[0].user_editable = false;

        let mut existing = HashMap::new();
        existing.insert("SERVER_JARFILE".to_string(), "custom.jar".to_string());
        existing.insert("MINECRAFT_VERSION".to_string(), "1.21.4".to_string());
        existing.insert("SERVER_MEMORY".to_string(), "4096".to_string());
        existing.insert("EULA".to_string(), "TRUE".to_string());
        existing.insert("ADMIN_CUSTOM".to_string(), "keep-me".to_string());

        // Admin removes ADMIN_CUSTOM by omitting it from the replacement map.
        let mut admin_req = existing.clone();
        admin_req.remove("ADMIN_CUSTOM");
        let admin_res = tpl
            .validate_env_vars_update(&existing, &admin_req, true)
            .unwrap();
        assert!(!admin_res.contains_key("ADMIN_CUSTOM"));

        // Non-admin edits only user-editable fields; locked + admin custom vars are preserved.
        let mut user_req = HashMap::new();
        user_req.insert("MINECRAFT_VERSION".to_string(), "1.21.5".to_string());
        user_req.insert("SERVER_MEMORY".to_string(), "6144".to_string());
        user_req.insert("EULA".to_string(), "TRUE".to_string());
        let user_res = tpl
            .validate_env_vars_update(&existing, &user_req, false)
            .unwrap();
        assert_eq!(user_res.get("SERVER_JARFILE").unwrap(), "custom.jar");
        assert_eq!(user_res.get("ADMIN_CUSTOM").unwrap(), "keep-me");
        assert_eq!(user_res.get("MINECRAFT_VERSION").unwrap(), "1.21.5");

        // Non-admin attempting to alter locked or undeclared variables is rejected.
        let mut bad_user_req = user_req.clone();
        bad_user_req.insert("ADMIN_CUSTOM".to_string(), "tampered".to_string());
        assert!(
            tpl.validate_env_vars_update(&existing, &bad_user_req, false)
                .is_err()
        );

        let mut bad_locked_req = user_req;
        bad_locked_req.insert("SERVER_JARFILE".to_string(), "other.jar".to_string());
        assert!(
            tpl.validate_env_vars_update(&existing, &bad_locked_req, false)
                .is_err()
        );
    }
}
