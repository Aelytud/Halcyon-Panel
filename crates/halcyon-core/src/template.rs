use std::collections::HashMap;
use std::fs;
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::models::{PortExposure, PortProtocol, RuntimeKind, SchedulingMode};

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
    #[serde(default = "default_storage_class")]
    pub storage_class: String,
    #[serde(default = "default_size_gi")]
    pub size_gi: i32,
    #[serde(default = "default_mount_path")]
    pub mount_path: String,
}

fn default_storage_class() -> String {
    "longhorn-game-fast".to_string()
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
    /// provided values or template defaults.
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
            loaded.len() >= 4,
            "expected at least 4 builtin templates, got {}",
            loaded.len()
        );
        let ids: Vec<_> = loaded.iter().map(|(_, t)| t.metadata.id.as_str()).collect();
        assert!(ids.contains(&"minecraft-paper"));
        assert!(ids.contains(&"satisfactory"));
        assert!(ids.contains(&"7dtd"));
        assert!(ids.contains(&"vm-ubuntu"));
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
}
