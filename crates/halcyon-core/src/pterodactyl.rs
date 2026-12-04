use std::collections::HashMap;

use serde::Deserialize;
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

#[derive(Debug, Deserialize)]
struct PterodactylEgg {
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    docker_images: HashMap<String, String>,
    #[serde(default)]
    startup: String,
    #[serde(default)]
    config: Option<PterodactylConfig>,
    #[serde(default)]
    scripts: Option<PterodactylScripts>,
    #[serde(default)]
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
    #[serde(default)]
    script: String,
    #[serde(default = "default_install_image")]
    container: String,
    #[serde(default = "default_install_entrypoint")]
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
    #[serde(default)]
    name: String,
    #[serde(default)]
    description: String,
    env_variable: String,
    #[serde(default)]
    default_value: Option<serde_json::Value>,
    #[serde(default)]
    user_editable: bool,
    #[serde(default)]
    rules: String,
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
    parsed
        .get("done")
        .and_then(|v| v.as_str())
        .map(ToString::to_string)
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

    let mut images: Vec<String> = egg.docker_images.values().cloned().collect();
    images.sort();
    images.dedup();
    let default_image = images
        .first()
        .cloned()
        .unwrap_or_else(|| "ghcr.io/pterodactyl/yolks:debian".to_string());
    let alternatives = images.into_iter().skip(1).collect();

    let cfg = egg.config.unwrap_or_default();
    let stop_cmd = cfg.stop.unwrap_or_default();
    let (stop_method, stop_command) = if stop_cmd.trim().is_empty() || stop_cmd.trim() == "^C" {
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

    let variables = egg
        .variables
        .into_iter()
        .map(|v| TemplateVariable {
            key: v.env_variable,
            label: v.name,
            description: v.description,
            default: v
                .default_value
                .as_ref()
                .map(value_to_string)
                .unwrap_or_default(),
            rules: v.rules,
            user_editable: v.user_editable,
        })
        .collect();

    // Pterodactyl uses {{SERVER_PORT}} in startup scripts; normalize to {{PORT_GAME}}
    // while keeping {{SERVER_MEMORY}} and custom env vars intact.
    let normalized_startup = egg.startup.replace("{{SERVER_PORT}}", "{{PORT_GAME}}");

    let template = GameTemplate {
        api_version: "halcyon.io/v1alpha1".to_string(),
        kind: "GameTemplate".to_string(),
        metadata: TemplateMetadata {
            id: slugify(&egg.name),
            name: egg.name,
            category: "pterodactyl".to_string(),
            source: "pterodactyl-import".to_string(),
            description: egg.description.unwrap_or_default(),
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
                storage_class: "longhorn-game-fast".to_string(),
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
        assert_eq!(tpl.spec.startup.stop.method, "stdin");
        assert_eq!(tpl.spec.startup.stop.command, "stop");
        assert_eq!(
            tpl.spec.startup.done_marker.as_deref(),
            Some(")! For help, type ")
        );
        assert_eq!(tpl.spec.config_files.len(), 1);
        assert_eq!(tpl.spec.config_files[0].path, "server.properties");
        assert!(tpl.spec.install.is_some());
        assert_eq!(tpl.spec.variables.len(), 1);
        assert_eq!(tpl.spec.variables[0].key, "SERVER_JARFILE");
    }
}
