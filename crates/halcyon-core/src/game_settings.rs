//! The settings of a Minecraft server people can change in Halcyon, and the format of the file
//! they live in (`server.properties`).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;

use crate::template::GameTemplate;

pub const SETTINGS_FILE: &str = "server.properties";
/// Directory on the volume where a server notes what it has taken over from Halcyon.
pub const MARK_DIR: &str = ".halcyon";
pub const SETTINGS_MARK: &str = ".halcyon/settings-revision";

pub type Values = BTreeMap<String, String>;

pub fn has_game_settings(template: &GameTemplate) -> bool {
    template.spec.query.protocol == "minecraft"
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum FieldKind {
    #[serde(rename_all = "camelCase")]
    Number {
        min: i64,
        max: i64,
        unit: &'static str,
    },
    #[serde(rename_all = "camelCase")]
    Text {
        max_length: usize,
        lines: usize,
    },
    Switch,
    Choice {
        options: &'static [(&'static str, &'static str)],
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub group: &'static str,
    pub kind: FieldKind,
    /// What Minecraft uses when the file does not say.
    pub default: &'static str,
    /// Every version has it, so it can be set before the first start.
    #[serde(skip)]
    pub always: bool,
}

const fn field(
    group: &'static str,
    key: &'static str,
    label: &'static str,
    description: &'static str,
    kind: FieldKind,
    default: &'static str,
    always: bool,
) -> Field {
    Field {
        key,
        label,
        description,
        group,
        kind,
        default,
        always,
    }
}

const fn number(min: i64, max: i64, unit: &'static str) -> FieldKind {
    FieldKind::Number { min, max, unit }
}

/// Only the largest number the game can hold, no opinion on what is sensible.
const ANY: i64 = i32::MAX as i64;

const LIST: &str = "Server list";
const PLAYERS: &str = "Players";
const VIEW: &str = "Distance and speed";
const WORLD: &str = "World and rules";
const PACK: &str = "Resource pack";

pub const FIELDS: &[Field] = &[
    field(
        LIST,
        "motd",
        "Description",
        "The text under the name of the server, up to two lines.",
        FieldKind::Text {
            max_length: 200,
            lines: 2,
        },
        "A Minecraft Server",
        true,
    ),
    field(
        LIST,
        "hide-online-players",
        "Hide who is playing",
        "The list shows how many play, but no names.",
        FieldKind::Switch,
        "false",
        false,
    ),
    field(
        PLAYERS,
        "max-players",
        "Slots",
        "How many can play at the same time.",
        number(0, ANY, ""),
        "20",
        true,
    ),
    field(
        PLAYERS,
        "player-idle-timeout",
        "Kick when idle",
        "Minutes without a move until a player is kicked. 0 never kicks.",
        number(0, ANY, "min"),
        "0",
        true,
    ),
    field(
        PLAYERS,
        "online-mode",
        "Check accounts",
        "Only real Minecraft accounts can join. Without it anybody can join under any name.",
        FieldKind::Switch,
        "true",
        true,
    ),
    field(
        VIEW,
        "view-distance",
        "Render distance",
        "How far players see. Every step needs clearly more memory and CPU.",
        number(3, 32, "chunks"),
        "10",
        true,
    ),
    field(
        VIEW,
        "simulation-distance",
        "Simulation distance",
        "How far around players animals, plants and machines keep going.",
        number(3, 32, "chunks"),
        "10",
        false,
    ),
    field(
        VIEW,
        "pause-when-empty-seconds",
        "Pause when empty",
        "Seconds without players until the world stands still. 0 never pauses.",
        // The game counts it in ticks, 20 per second.
        number(0, ANY / 20, "s"),
        "60",
        false,
    ),
    field(
        WORLD,
        "difficulty",
        "Difficulty",
        "How strong monsters are and how much hunger hurts.",
        FieldKind::Choice {
            options: &[
                ("peaceful", "Peaceful"),
                ("easy", "Easy"),
                ("normal", "Normal"),
                ("hard", "Hard"),
            ],
        },
        "easy",
        true,
    ),
    field(
        WORLD,
        "gamemode",
        "Game mode",
        "What new players start with.",
        FieldKind::Choice {
            options: &[
                ("survival", "Survival"),
                ("creative", "Creative"),
                ("adventure", "Adventure"),
                ("spectator", "Spectator"),
            ],
        },
        "survival",
        true,
    ),
    field(
        WORLD,
        "force-gamemode",
        "Same game mode for everybody",
        "Puts players back into this game mode every time they join.",
        FieldKind::Switch,
        "false",
        true,
    ),
    field(
        WORLD,
        "pvp",
        "Players can hurt each other",
        "",
        FieldKind::Switch,
        "true",
        false,
    ),
    field(
        WORLD,
        "spawn-monsters",
        "Monsters",
        "Monsters appear at night and in the dark.",
        FieldKind::Switch,
        "true",
        false,
    ),
    field(
        WORLD,
        "allow-nether",
        "Nether",
        "Portals into the Nether work.",
        FieldKind::Switch,
        "true",
        false,
    ),
    field(
        WORLD,
        "allow-flight",
        "Allow flying",
        "Does not kick players who fly in survival, which some mods need.",
        FieldKind::Switch,
        "false",
        true,
    ),
    field(
        WORLD,
        "enable-command-block",
        "Command blocks",
        "Command blocks run their commands.",
        FieldKind::Switch,
        "false",
        false,
    ),
    field(
        WORLD,
        "spawn-protection",
        "Protected spawn",
        "Blocks around the spawn only operators can change. 0 protects nothing.",
        number(0, ANY, "blocks"),
        "16",
        true,
    ),
    field(
        PACK,
        "resource-pack",
        "Address",
        "Link to a resource pack players are offered when they join.",
        FieldKind::Text {
            max_length: 500,
            lines: 1,
        },
        "",
        true,
    ),
    field(
        PACK,
        "require-resource-pack",
        "Required",
        "Players who decline the pack cannot join.",
        FieldKind::Switch,
        "false",
        false,
    ),
];

pub fn field_of(key: &str) -> Option<&'static Field> {
    FIELDS.iter().find(|f| f.key == key)
}

impl Field {
    /// The value as it goes into the file, or what is wrong with it.
    pub fn check(&self, value: &str) -> Result<String, String> {
        match self.kind {
            FieldKind::Number { min, max, .. } => value
                .trim()
                .parse::<i64>()
                .ok()
                .filter(|n| (min..=max).contains(n))
                .map(|n| n.to_string())
                .ok_or_else(|| format!("{} must be a number from {min} to {max}", self.label)),
            FieldKind::Text { max_length, lines } => {
                let value = value.replace("\r\n", "\n");
                let value = value.trim_end_matches('\n');
                if value.chars().count() > max_length {
                    Err(format!(
                        "{} can have at most {max_length} characters",
                        self.label
                    ))
                } else if value.split('\n').count() > lines {
                    Err(format!("{} can have at most {lines} line(s)", self.label))
                } else if value.chars().any(|c| c.is_control() && c != '\n') {
                    Err(format!("{} has characters that do not work", self.label))
                } else if self.key == "resource-pack"
                    && !value.is_empty()
                    && !(value.starts_with("https://") || value.starts_with("http://"))
                {
                    Err("The resource pack needs an address with https://".to_string())
                } else {
                    Ok(value.to_string())
                }
            }
            FieldKind::Switch => match value {
                "true" | "false" => Ok(value.to_string()),
                _ => Err(format!("{} must be on or off", self.label)),
            },
            FieldKind::Choice { options } => options
                .iter()
                .find(|(v, _)| *v == value)
                .map(|(v, _)| (*v).to_string())
                .ok_or_else(|| format!("{} does not know '{value}'", self.label)),
        }
    }
}

/// Reads a Java properties file.
pub fn parse_properties(content: &str) -> Values {
    content
        .lines()
        .map(str::trim_start)
        .filter(|l| !l.starts_with(['#', '!']))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), unescape(v.trim_start())))
        .collect()
}

/// Lines for a Java properties file. Everything outside ASCII is escaped, because older versions
/// of Minecraft do not read the file as UTF-8.
pub fn render_properties(values: &Values) -> String {
    let mut out = String::new();
    for (key, value) in values {
        let _ = write!(out, "{key}=");
        for (i, c) in value.chars().enumerate() {
            match c {
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                ' ' if i == 0 => out.push_str("\\ "),
                ' '..='~' => out.push(c),
                _ => {
                    for unit in c.encode_utf16(&mut [0; 2]) {
                        let _ = write!(out, "\\u{unit:04X}");
                    }
                }
            }
        }
        out.push('\n');
    }
    out
}

fn unescape(raw: &str) -> String {
    let mut units: Vec<u16> = Vec::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        let c = if c == '\\' {
            match chars.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some('r') => '\r',
                Some('u') => {
                    let hex: String = chars.by_ref().take(4).collect();
                    units.push(u16::from_str_radix(&hex, 16).unwrap_or(0xFFFD));
                    continue;
                }
                Some(other) => other,
                None => break,
            }
        } else {
            c
        };
        units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn properties_survive_a_round_trip() {
        let values = Values::from([
            (
                "motd".to_string(),
                " §6Gold \\ Grüße 🎮\nline=2: #1".to_string(),
            ),
            ("max-players".to_string(), "20".to_string()),
        ]);
        let text = render_properties(&values);
        assert!(text.is_ascii());
        assert_eq!(text.lines().count(), 2);
        assert_eq!(parse_properties(&text), values);
    }

    #[test]
    fn reads_what_minecraft_writes() {
        let v = parse_properties(
            "#Minecraft server properties\nlevel-type=minecraft\\:normal\nmotd=\\u00A7aHi\nlevel-seed=\n",
        );
        assert_eq!(v["level-type"], "minecraft:normal");
        assert_eq!(v["motd"], "§aHi");
        assert_eq!(v["level-seed"], "");
        assert_eq!(v.len(), 3);
    }

    #[test]
    fn values_are_checked() {
        let check = |k: &str, v: &str| field_of(k).unwrap().check(v);
        assert_eq!(check("view-distance", " 12 ").unwrap(), "12");
        assert_eq!(check("max-players", "1337").unwrap(), "1337");
        assert!(check("max-players", "2147483648").is_err());
        assert!(check("max-players", "-1").is_err());
        assert!(check("view-distance", "33").is_err());
        assert!(check("view-distance", "ten").is_err());
        assert!(check("motd", "one\ntwo\nthree").is_err());
        assert_eq!(check("motd", "one\r\ntwo\n").unwrap(), "one\ntwo");
        assert!(check("resource-pack", "javascript:x").is_err());
        assert!(check("resource-pack", "https://x.test/a\nop-level=4").is_err());
        assert!(check("difficulty", "nightmare").is_err());
        assert!(check("pvp", "yes").is_err());
        assert!(field_of("rcon.password").is_none());
    }

    #[test]
    fn defaults_are_valid_and_keys_unique() {
        for f in FIELDS {
            assert_eq!(f.check(f.default).as_deref(), Ok(f.default), "{}", f.key);
            assert_eq!(FIELDS.iter().filter(|o| o.key == f.key).count(), 1);
        }
    }
}
