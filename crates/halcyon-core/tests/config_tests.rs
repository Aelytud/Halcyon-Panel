#![allow(clippy::unwrap_used)]

use halcyon_core::{Config, load_templates_from_dir};
use kronos_config::{ConfigError, load_str};

fn examples() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

fn errors(yaml: &str) -> Vec<String> {
    match load_str::<Config>(yaml) {
        Err(ConfigError::Invalid(errs)) => errs,
        other => panic!("expected validation errors, got {other:?}"),
    }
}

#[test]
fn examples_are_valid() {
    let db = "database:\n  url: postgres://halcyon:halcyon@127.0.0.1:5432/halcyon\n";
    let secret = "auth:\n  session:\n    secret: \"0123456789abcdef0123456789abcdef\"\n";
    for name in [
        "halcyon.yaml",
        "halcyon.forward-auth.yaml",
        "halcyon.dev.yaml",
    ] {
        let mut yaml = std::fs::read_to_string(examples().join(name))
            .unwrap()
            .replace("\r\n", "\n");
        if !yaml.contains("\ndatabase:") {
            yaml.push_str(db);
        }
        let yaml = yaml.replacen("auth:\n", secret, 1);
        load_str::<Config>(&yaml).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

#[test]
fn example_game_templates_are_valid() {
    let loaded = load_templates_from_dir(&examples().join("templates")).unwrap();
    assert!(loaded.len() >= 4);
}

#[test]
fn database_is_required_and_namespace_checked() {
    let errs = errors("auth: { dev: { enabled: true } }\nkubernetes: { namespace: Bad_NS }\n");
    assert!(
        errs.iter().any(|e| e.starts_with("database.url")),
        "{errs:?}"
    );
    assert!(
        errs.iter().any(|e| e.starts_with("kubernetes.namespace")),
        "{errs:?}"
    );
}
