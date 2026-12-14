use std::cmp::Ordering;
use std::collections::HashMap;

use serde::{Deserialize, Deserializer};
use thiserror::Error;

use crate::models::{PortExposure, PortProtocol, RuntimeKind, SchedulingMode, slugify};
use crate::template::{
    ConfigFileSpec, GameTemplate, ImageSpec, InstallSpec, ModsSpec, QuerySpec, StartupSpec,
    StopSpec, StorageSpec, TemplateMetadata, TemplatePort, TemplateResources, TemplateScheduling,
    TemplateSpec, TemplateVariable,
};

#[derive(Debug, Error)]
pub enum PterodactylImportError {
    #[error("invalid egg JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("egg missing required field: {0}")]
    InvalidEgg(String),
    #[error("template validation error: {0}")]
    Template(#[from] crate::template::TemplateError),
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

fn deserialize_null_install_image<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<String>::deserialize(deserializer)?;
    Ok(opt
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(default_install_image))
}

fn deserialize_null_install_entrypoint<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<String>::deserialize(deserializer)?;
    Ok(opt
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(default_install_entrypoint))
}

fn deserialize_bool_or_int<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match val {
        Some(serde_json::Value::Bool(b)) => b,
        Some(serde_json::Value::Number(n)) => n.as_i64().unwrap_or(1) != 0,
        Some(serde_json::Value::String(s)) => {
            !matches!(s.trim().to_ascii_lowercase().as_str(), "0" | "false" | "no")
        }
        _ => true,
    })
}

fn deserialize_docker_images<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<serde_json::Value>::deserialize(deserializer)?;
    let mut images = Vec::new();
    match val {
        Some(serde_json::Value::Object(map)) => {
            for (_, v) in map {
                if let Some(s) = v.as_str()
                    && !s.trim().is_empty()
                {
                    images.push(s.trim().to_string());
                }
            }
        }
        Some(serde_json::Value::Array(arr)) => {
            for v in arr {
                if let Some(s) = v.as_str()
                    && !s.trim().is_empty()
                {
                    images.push(s.trim().to_string());
                }
            }
        }
        _ => {}
    }
    Ok(images)
}

#[derive(Debug, Deserialize)]
struct PterodactylEgg {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    description: String,
    #[serde(default)]
    image: Option<String>,
    #[serde(default, deserialize_with = "deserialize_docker_images")]
    docker_images: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    startup: String,
    #[serde(default)]
    config: Option<PterodactylConfig>,
    #[serde(default)]
    scripts: Option<PterodactylScripts>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    variables: Vec<PterodactylVariable>,
}

#[derive(Debug, Deserialize, Default)]
struct PterodactylConfig {
    #[serde(default)]
    files: serde_json::Value,
    #[serde(default)]
    startup: serde_json::Value,
    #[serde(default)]
    stop: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct PterodactylScripts {
    #[serde(default)]
    installation: Option<PterodactylInstall>,
}

#[derive(Debug, Deserialize)]
struct PterodactylInstall {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    script: String,
    #[serde(
        default = "default_install_image",
        deserialize_with = "deserialize_null_install_image"
    )]
    container: String,
    #[serde(
        default = "default_install_entrypoint",
        deserialize_with = "deserialize_null_install_entrypoint"
    )]
    entrypoint: String,
}

fn default_install_image() -> String {
    "ghcr.io/pterodactyl/installers:alpine".to_string()
}

fn default_install_entrypoint() -> String {
    "ash".to_string()
}

#[derive(Debug, Deserialize)]
struct PterodactylVariable {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    description: String,
    env_variable: String,
    #[serde(default)]
    default_value: Option<serde_json::Value>,
    #[serde(default = "default_true", deserialize_with = "deserialize_bool_or_int")]
    user_editable: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    rules: String,
}

fn default_true() -> bool {
    true
}

fn value_to_string(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

fn parse_config_files(files_val: &serde_json::Value) -> Vec<ConfigFileSpec> {
    let raw_obj = match files_val {
        serde_json::Value::String(s) if !s.trim().is_empty() => {
            serde_json::from_str::<serde_json::Value>(s).ok()
        }
        serde_json::Value::Object(_) => Some(files_val.clone()),
        _ => None,
    };

    let Some(serde_json::Value::Object(map)) = raw_obj else {
        return Vec::new();
    };

    let mut result = Vec::new();
    for (path, entry) in map {
        let parser = entry
            .get("parser")
            .and_then(|v| v.as_str())
            .unwrap_or("properties")
            .to_string();
        let mut find = HashMap::new();
        if let Some(serde_json::Value::Object(find_map)) = entry.get("find") {
            for (k, v) in find_map {
                find.insert(k.clone(), value_to_string(v));
            }
        }
        result.push(ConfigFileSpec { path, parser, find });
    }
    result.sort_by(|a, b| a.path.cmp(&b.path));
    result
}

fn parse_done_marker(startup_val: &serde_json::Value) -> Option<String> {
    let parsed = match startup_val {
        serde_json::Value::String(s) if !s.trim().is_empty() => {
            serde_json::from_str::<serde_json::Value>(s).ok()
        }
        serde_json::Value::Object(_) => Some(startup_val.clone()),
        _ => None,
    }?;
    match parsed.get("done")? {
        serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
        serde_json::Value::Array(arr) => arr
            .iter()
            .filter_map(|v| v.as_str())
            .find(|s| !s.is_empty())
            .map(ToString::to_string),
        _ => None,
    }
}

/// Compares two strings naturally, breaking digit runs into integer comparisons.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ia = a.as_bytes();
    let mut ib = b.as_bytes();

    while !ia.is_empty() && !ib.is_empty() {
        if ia[0].is_ascii_digit() && ib[0].is_ascii_digit() {
            let da = ia.iter().take_while(|c| c.is_ascii_digit()).count();
            let db = ib.iter().take_while(|c| c.is_ascii_digit()).count();
            let na: u64 = std::str::from_utf8(&ia[..da])
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let nb: u64 = std::str::from_utf8(&ib[..db])
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            match na.cmp(&nb) {
                Ordering::Equal => {
                    ia = &ia[da..];
                    ib = &ib[db..];
                }
                ord => return ord,
            }
        } else {
            match ia[0].cmp(&ib[0]) {
                Ordering::Equal => {
                    ia = &ia[1..];
                    ib = &ib[1..];
                }
                ord => return ord,
            }
        }
    }
    ia.len().cmp(&ib.len())
}

/// Converts a Pterodactyl Egg `.json` export into an Halcyon `GameTemplate`.
pub fn convert_pterodactyl_egg_to_template(
    json_str: &str,
) -> Result<GameTemplate, PterodactylImportError> {
    let egg: PterodactylEgg = serde_json::from_str(json_str)?;
    if egg.name.trim().is_empty() {
        return Err(PterodactylImportError::InvalidEgg(
            "egg name is empty".to_string(),
        ));
    }

    let mut images = egg.docker_images;
    if images.is_empty()
        && let Some(img) = egg.image
        && !img.trim().is_empty()
    {
        images.push(img.trim().to_string());
    }
    // Sort descending by natural version so newer runtimes (e.g. java_21) come first.
    images.sort_by(|a, b| natural_cmp(b, a));
    images.dedup();
    let default_image = images
        .first()
        .cloned()
        .unwrap_or_else(|| "ghcr.io/pterodactyl/yolks:debian".to_string());
    let alternatives = images.into_iter().skip(1).collect();

    let cfg = egg.config.unwrap_or_default();
    let stop_cmd = cfg.stop.unwrap_or_default();
    let stop_trimmed = stop_cmd.trim();
    let (stop_method, stop_command) =
        if stop_trimmed.is_empty() || stop_trimmed == "^C" || stop_trimmed == "^^C" {
            ("signal".to_string(), String::new())
        } else {
            ("stdin".to_string(), stop_cmd)
        };

    let install = egg
        .scripts
        .and_then(|s| s.installation)
        .filter(|i| !i.script.trim().is_empty())
        .map(|i| InstallSpec {
            image: i.container,
            entrypoint: i.entrypoint,
            script: i.script.replace("\r\n", "\n"),
        });

    let mut variables: Vec<TemplateVariable> = egg
        .variables
        .into_iter()
        .map(|v| TemplateVariable {
            key: v.env_variable,
            label: if v.name.trim().is_empty() {
                "Variable".to_string()
            } else {
                v.name
            },
            description: v.description,
            default: v.default_value.as_ref().map_or_default(value_to_string),
            rules: v.rules,
            user_editable: v.user_editable,
        })
        .collect();

    // Pterodactyl uses {{SERVER_PORT}} in startup scripts; normalize to {{PORT_GAME}}
    // while keeping {{SERVER_MEMORY}} and custom env vars intact.
    let normalized_startup = egg.startup.replace("{{SERVER_PORT}}", "{{PORT_GAME}}");

    if normalized_startup.contains("{{SERVER_MEMORY}}")
        && !variables.iter().any(|v| v.key == "SERVER_MEMORY")
    {
        variables.push(TemplateVariable {
            key: "SERVER_MEMORY".to_string(),
            label: "Server Memory (MB)".to_string(),
            description: "Memory allocated to the game server process in megabytes.".to_string(),
            default: "2048".to_string(),
            rules: "required|integer".to_string(),
            user_editable: true,
        });
    }
    if normalized_startup.contains("{{SERVER_IP}}")
        && !variables.iter().any(|v| v.key == "SERVER_IP")
    {
        variables.push(TemplateVariable {
            key: "SERVER_IP".to_string(),
            label: "Server Bind IP".to_string(),
            description: "Bind IP address inside the container.".to_string(),
            default: "0.0.0.0".to_string(),
            rules: "required|string".to_string(),
            user_editable: false,
        });
    }

    let template = GameTemplate {
        api_version: "halcyon.io/v1alpha1".to_string(),
        kind: "GameTemplate".to_string(),
        metadata: TemplateMetadata {
            id: slugify(&egg.name),
            name: egg.name,
            category: "pterodactyl".to_string(),
            source: "pterodactyl-import".to_string(),
            description: egg.description,
        },
        spec: TemplateSpec {
            runtime: RuntimeKind::K8sPod,
            image: ImageSpec {
                default: default_image,
                alternatives,
            },
            startup: StartupSpec {
                command: normalized_startup,
                stop: StopSpec {
                    method: stop_method,
                    command: stop_command,
                    timeout_seconds: 45,
                },
                done_marker: parse_done_marker(&cfg.startup),
            },
            ports: vec![TemplatePort {
                name: "game".to_string(),
                port: 25565,
                protocol: PortProtocol::Tcp,
                exposure: PortExposure::LoadBalancer,
            }],
            storage: StorageSpec {
                storage_class: None,
                size_gi: 20,
                mount_path: "/home/container".to_string(),
            },
            resources: TemplateResources::default(),
            scheduling: TemplateScheduling {
                default_mode: SchedulingMode::Preferred,
                node_selector_labels: HashMap::new(),
            },
            variables,
            config_files: parse_config_files(&cfg.files),
            install,
            query: QuerySpec::default(),
            mods: ModsSpec::default(),
            dns: crate::template::TemplateDns::default(),
        },
    };

    template.validate()?;
    Ok(template)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_realistic_pterodactyl_egg_json() {
        let egg_json = r##"{
            "meta": { "version": "PTDL_v2" },
            "name": "Fabric Minecraft",
            "description": "Fabric loader egg",
            "docker_images": {
                "Java 21": "ghcr.io/pterodactyl/yolks:java_21",
                "Java 17": "ghcr.io/pterodactyl/yolks:java_17"
            },
            "startup": "java -Xms128M -Xmx{{SERVER_MEMORY}}M -jar {{SERVER_JARFILE}} nogui",
            "config": {
                "files": "{\"server.properties\":{\"parser\":\"properties\",\"find\":{\"server-port\":\"{{server.build.default.port}}\"}}}",
                "startup": "{\"done\":\")! For help, type \"}",
                "stop": "stop"
            },
            "scripts": {
                "installation": {
                    "script": "#!/bin/ash\necho installing fabric\n",
                    "container": "ghcr.io/pterodactyl/installers:alpine",
                    "entrypoint": "ash"
                }
            },
            "variables": [
                {
                    "name": "Server Jar File",
                    "description": "Jar filename",
                    "env_variable": "SERVER_JARFILE",
                    "default_value": "fabric-server-launch.jar",
                    "user_editable": true,
                    "rules": "required|string"
                }
            ]
        }"##;

        let tpl = convert_pterodactyl_egg_to_template(egg_json).expect("convert egg");
        assert_eq!(tpl.metadata.id, "fabric-minecraft");
        assert_eq!(tpl.metadata.source, "pterodactyl-import");
        assert_eq!(tpl.spec.image.default, "ghcr.io/pterodactyl/yolks:java_21");
        assert_eq!(
            tpl.spec.image.alternatives,
            vec!["ghcr.io/pterodactyl/yolks:java_17"]
        );
        assert_eq!(tpl.spec.storage.storage_class, None);
        assert_eq!(tpl.spec.startup.stop.method, "stdin");
        assert_eq!(tpl.spec.startup.stop.command, "stop");
        assert_eq!(
            tpl.spec.startup.done_marker.as_deref(),
            Some(")! For help, type ")
        );
        assert_eq!(tpl.spec.config_files.len(), 1);
        assert_eq!(tpl.spec.config_files[0].path, "server.properties");
        assert!(tpl.spec.install.is_some());
        assert_eq!(tpl.spec.variables.len(), 2);
        assert_eq!(tpl.spec.variables[0].key, "SERVER_JARFILE");
        assert_eq!(tpl.spec.variables[1].key, "SERVER_MEMORY");
    }

    #[test]
    fn handles_nulls_ptdl_v1_array_done_and_numeric_user_editable() {
        let egg_json = r#"{
            "meta": { "version": "PTDL_v1" },
            "name": "Legacy Egg",
            "description": null,
            "image": "ghcr.io/pterodactyl/games:source",
            "docker_images": [],
            "startup": "./srcds_run -ip {{SERVER_IP}} -port {{SERVER_PORT}}",
            "config": {
                "files": null,
                "startup": {"done": ["VAC secure mode is activated", "Server started"]},
                "stop": "^^C"
            },
            "scripts": {
                "installation": {
                    "script": null,
                    "container": null,
                    "entrypoint": null
                }
            },
            "variables": [
                {
                    "name": "Map",
                    "description": null,
                    "env_variable": "SRCDS_MAP",
                    "default_value": "de_dust2",
                    "user_editable": 1,
                    "rules": null
                }
            ]
        }"#;

        let tpl = convert_pterodactyl_egg_to_template(egg_json).expect("convert legacy egg");
        assert_eq!(tpl.spec.image.default, "ghcr.io/pterodactyl/games:source");
        assert_eq!(tpl.spec.startup.stop.method, "signal");
        assert_eq!(
            tpl.spec.startup.done_marker.as_deref(),
            Some("VAC secure mode is activated")
        );
        assert!(tpl.spec.install.is_none());
        assert!(tpl.spec.variables[0].user_editable);
        assert!(tpl.spec.variables.iter().any(|v| v.key == "SERVER_IP"));
    }
}
