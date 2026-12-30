//! Whitelist and blacklist of Minecraft servers. The database holds what should be; [`sync`] brings
//! it into the running game by console commands and takes over what people changed in the game.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use chrono::Utc;
use halcyon_core::{GameTemplate, Server};
use halcyon_runtime::{RuntimeError, WorkloadDriver};
use kronos_http::CancellationToken;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{PgConnection, Row};
use tracing::{debug, warn};
use uuid::Uuid;

use crate::error::AppError;
use crate::game_query::game_info;
use crate::routes::servers::{load_server_record, load_template_by_id_or_slug};
use crate::state::AppState;

/// While somebody looks, the lists of the game are read again after that long.
const FRESH_SECONDS: i64 = 15;
/// A game that does not answer pings (`enable-status=false`) counts as loaded after that long.
const LOADED_AFTER_SECONDS: i64 = 300;
/// Commands sent at once; the console of the game takes only a few KiB at a time.
const COMMANDS_AT_ONCE: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayerList {
    Whitelist,
    Blacklist,
}

impl PlayerList {
    pub const ALL: [Self; 2] = [Self::Whitelist, Self::Blacklist];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Whitelist => "whitelist",
            Self::Blacklist => "blacklist",
        }
    }

    fn file(self) -> &'static str {
        match self {
            Self::Whitelist => "whitelist.json",
            Self::Blacklist => "banned-players.json",
        }
    }

    fn command(self, add: bool, name: &str) -> String {
        match (self, add) {
            (Self::Whitelist, true) => format!("whitelist add {name}"),
            (Self::Whitelist, false) => format!("whitelist remove {name}"),
            (Self::Blacklist, true) => format!("ban {name}"),
            (Self::Blacklist, false) => format!("pardon {name}"),
        }
    }
}

/// Player names by their lowercase form; Minecraft does not tell them apart by case.
pub type Names = BTreeMap<String, String>;

pub fn names(list: impl IntoIterator<Item = String>) -> Names {
    list.into_iter().map(|n| (n.to_lowercase(), n)).collect()
}

/// Names become part of console commands, so nothing else may get through. The dot in front is how
/// Geyser marks players from Bedrock.
pub fn valid_name(name: &str) -> bool {
    let bare = name.strip_prefix('.').unwrap_or(name);
    (1..=16).contains(&bare.len()) && bare.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Can Halcyon manage the lists of this game?
pub fn supported(template: &GameTemplate) -> bool {
    template.spec.query.protocol == "minecraft"
}

/// One set of lowercase names per list.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PerList {
    pub whitelist: BTreeSet<String>,
    pub blacklist: BTreeSet<String>,
}

impl PerList {
    pub fn of(&self, list: PlayerList) -> &BTreeSet<String> {
        match list {
            PlayerList::Whitelist => &self.whitelist,
            PlayerList::Blacklist => &self.blacklist,
        }
    }

    fn set(&mut self, list: PlayerList, names: BTreeSet<String>) {
        match list {
            PlayerList::Whitelist => self.whitelist = names,
            PlayerList::Blacklist => self.blacklist = names,
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Plan {
    /// To be added to and removed from the game.
    add: Vec<String>,
    remove: Vec<String>,
    /// Added in the game: from now on also here.
    import: Vec<String>,
    /// Removed in the game: no longer wanted here.
    forget: Vec<String>,
}

/// Compares the list of the game with what is wanted. `known` is what the game had last time.
fn plan(game: &Names, known: &BTreeSet<String>, single: &Names, grouped: &Names) -> Plan {
    // A list that is suddenly empty is a new or reset world, not somebody removing everyone.
    let reset = game.is_empty() && known.len() > 1;
    let mut plan = Plan::default();
    for (key, name) in game {
        if single.contains_key(key) || grouped.contains_key(key) {
            continue;
        }
        if known.contains(key) {
            plan.remove.push(name.clone());
        } else {
            plan.import.push(name.clone());
        }
    }
    for (key, name) in single.iter().chain(grouped) {
        if game.contains_key(key) {
            continue;
        }
        if known.contains(key) && !grouped.contains_key(key) && !reset {
            plan.forget.push(name.clone());
        } else if !plan.add.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            plan.add.push(name.clone());
        }
    }
    plan
}

/// Names of `whitelist.json` or `banned-players.json`. Names Halcyon could not send back are left alone.
fn parse_names(content: &str) -> Result<Names, AppError> {
    if content.trim().is_empty() {
        return Ok(Names::new());
    }
    let entries: Vec<Value> = serde_json::from_str(content)
        .map_err(|e| AppError::Internal(format!("unreadable player list: {e}")))?;
    Ok(names(
        entries
            .iter()
            .filter_map(|e| e["name"].as_str())
            .filter(|n| valid_name(n))
            .map(ToString::to_string),
    ))
}

fn parse_whitelist_on(properties: &str) -> bool {
    properties
        .lines()
        .filter_map(|l| l.split_once('='))
        .any(|(k, v)| k.trim() == "white-list" && v.trim().eq_ignore_ascii_case("true"))
}

struct GameLists {
    whitelist: Names,
    blacklist: Names,
    whitelist_on: bool,
}

impl GameLists {
    fn of(&self, list: PlayerList) -> &Names {
        match list {
            PlayerList::Whitelist => &self.whitelist,
            PlayerList::Blacklist => &self.blacklist,
        }
    }
}

struct Game<'a> {
    driver: &'a dyn WorkloadDriver,
    server: &'a Server,
    template: &'a GameTemplate,
}

impl Game<'_> {
    async fn file(&self, path: &str) -> Result<String, AppError> {
        match self
            .driver
            .read_file(self.server, self.template, path)
            .await
        {
            Err(RuntimeError::NotFound(_)) => Ok(String::new()),
            other => Ok(other?),
        }
    }

    async fn lists(&self) -> Result<GameLists, AppError> {
        let (whitelist, blacklist, properties) = tokio::try_join!(
            self.file(PlayerList::Whitelist.file()),
            self.file(PlayerList::Blacklist.file()),
            self.file("server.properties"),
        )?;
        Ok(GameLists {
            whitelist: parse_names(&whitelist)?,
            blacklist: parse_names(&blacklist)?,
            whitelist_on: parse_whitelist_on(&properties),
        })
    }
}

/// Makes the change count: the next [`sync`] brings it into the game.
pub async fn mark_changed(db: &mut PgConnection, server_id: Uuid) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO server_player_state (server_id, revision) VALUES ($1, 1)
         ON CONFLICT (server_id) DO UPDATE SET revision = server_player_state.revision + 1",
    )
    .bind(server_id)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn single_names(
    db: &mut PgConnection,
    server_id: Uuid,
    list: PlayerList,
) -> sqlx::Result<Names> {
    let found: Vec<String> =
        sqlx::query_scalar("SELECT name FROM server_players WHERE server_id = $1 AND list = $2")
            .bind(server_id)
            .bind(list.as_str())
            .fetch_all(db)
            .await?;
    Ok(names(found))
}

pub async fn grouped_names(
    db: &mut PgConnection,
    server_id: Uuid,
    list: PlayerList,
) -> sqlx::Result<Names> {
    let found: Vec<String> = sqlx::query_scalar(
        "SELECT m.name FROM server_player_groups g JOIN player_group_members m ON m.group_id = g.group_id
         WHERE g.server_id = $1 AND g.list = $2",
    )
    .bind(server_id)
    .bind(list.as_str())
    .fetch_all(db)
    .await?;
    Ok(names(found))
}

pub async fn add_single(
    db: &mut PgConnection,
    server_id: Uuid,
    list: PlayerList,
    add: &[String],
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO server_players (server_id, list, name) SELECT $1, $2, UNNEST($3::text[])
         ON CONFLICT (server_id, list, LOWER(name)) DO NOTHING",
    )
    .bind(server_id)
    .bind(list.as_str())
    .bind(add)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn remove_single(
    db: &mut PgConnection,
    server_id: Uuid,
    list: PlayerList,
    remove: &[String],
) -> sqlx::Result<()> {
    let keys: Vec<String> = remove.iter().map(|n| n.to_lowercase()).collect();
    sqlx::query(
        "DELETE FROM server_players WHERE server_id = $1 AND list = $2 AND LOWER(name) = ANY($3)",
    )
    .bind(server_id)
    .bind(list.as_str())
    .bind(keys)
    .execute(db)
    .await?;
    Ok(())
}

pub fn per_list(value: Value) -> PerList {
    serde_json::from_value(value).unwrap_or_default()
}

/// Starts [`sync`] on its own, so nobody waits for the game.
pub fn spawn_sync(state: &AppState, server_id: Uuid) {
    let state = state.clone();
    tokio::spawn(async move {
        if let Err(err) = sync(&state, server_id).await {
            debug!(server_id = %server_id, error = %err, "player lists not synced, trying again later");
        }
    });
}

/// Brings the lists of a running game and the database together. Does nothing while the game is
/// off or still loading; [`spawn_player_sync`] comes back to it.
pub async fn sync(state: &AppState, server_id: Uuid) -> Result<(), AppError> {
    let _one_at_a_time = state.player_lock(server_id).await;
    let current = sqlx::query(
        "SELECT revision <> synced_revision AS changed, checked_at FROM server_player_state WHERE server_id = $1",
    )
    .bind(server_id)
    .fetch_optional(&state.db)
    .await?;
    if let Some(row) = current
        && !row.get::<bool, _>("changed")
        && is_fresh(row.get("checked_at"))
    {
        return Ok(());
    }

    let server = load_server_record(&state.db, server_id).await?;
    let (_, template) =
        load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    if !supported(&template) {
        return Ok(());
    }
    let driver = state.drivers.get(server.runtime)?;
    let stats = driver.get_stats(&server).await?;
    // Commands sent while the game loads would only pile up.
    let Some(ip) = stats.game_ip else {
        return Ok(());
    };
    let long_up = stats
        .started_at
        .is_some_and(|at| (Utc::now() - at).num_seconds() > LOADED_AFTER_SECONDS);
    if !long_up
        && game_info(state, server_id, &ip, &server.ports)
            .await
            .is_none()
    {
        return Ok(());
    }

    let game = Game {
        driver: driver.as_ref(),
        server: &server,
        template: &template,
    };
    let before = game.lists().await?;

    let mut tx = state.db.begin().await?;
    sqlx::query(
        "INSERT INTO server_player_state (server_id) VALUES ($1) ON CONFLICT (server_id) DO NOTHING",
    )
    .bind(server_id)
    .execute(&mut *tx)
    .await?;
    let row = sqlx::query(
        "SELECT revision, synced_revision, whitelist_wanted, known, rejected FROM server_player_state WHERE server_id = $1 FOR UPDATE",
    )
    .bind(server_id)
    .fetch_one(&mut *tx)
    .await?;
    let revision: i64 = row.get("revision");
    let wanted: Option<bool> = row.get("whitelist_wanted");
    let known = per_list(row.get("known"));
    let mut rejected = per_list(row.get("rejected"));

    let mut commands = Vec::new();
    let mut untried = revision != row.get::<i64, _>("synced_revision");
    let mut plans = Vec::new();
    for list in PlayerList::ALL {
        let single = single_names(&mut tx, server_id, list).await?;
        let grouped = grouped_names(&mut tx, server_id, list).await?;
        let plan = plan(before.of(list), known.of(list), &single, &grouped);
        add_single(&mut tx, server_id, list, &plan.import).await?;
        remove_single(&mut tx, server_id, list, &plan.forget).await?;
        untried |= plan
            .add
            .iter()
            .chain(&plan.remove)
            .any(|n| !rejected.of(list).contains(&n.to_lowercase()));
        commands.extend(plan.add.iter().map(|n| list.command(true, n)));
        commands.extend(plan.remove.iter().map(|n| list.command(false, n)));
        plans.push((list, plan));
    }
    // Last, so nobody is locked out who was just added.
    if let Some(on) = wanted {
        commands.push(format!("whitelist {}", if on { "on" } else { "off" }));
    }
    tx.commit().await?;

    let mut after = before;
    if untried && !commands.is_empty() {
        for part in commands.chunks(COMMANDS_AT_ONCE) {
            driver.send_stdin(&server, &part.join("\n")).await?;
        }
        // The game looks every new name up at Mojang before it takes it.
        let tries = 6 + commands.len().min(60) / 3;
        for _ in 0..tries {
            tokio::time::sleep(Duration::from_millis(700)).await;
            // The game may be writing the file right now.
            let Ok(now) = game.lists().await else {
                continue;
            };
            after = now;
            if plans
                .iter()
                .all(|(list, plan)| missed(plan, after.of(*list)).is_empty())
                && wanted.is_none_or(|on| on == after.whitelist_on)
            {
                break;
            }
        }
        for (list, plan) in &plans {
            rejected.set(*list, missed(plan, after.of(*list)));
        }
    }

    let mut now_known = PerList::default();
    for list in PlayerList::ALL {
        now_known.set(list, after.of(list).keys().cloned().collect());
    }
    // A switch flipped in the meantime is not done yet.
    sqlx::query(
        "UPDATE server_player_state SET synced_revision = $2, whitelist_on = $3, known = $4, rejected = $5, checked_at = NOW(),
                whitelist_wanted = CASE WHEN revision = $2 THEN NULL ELSE whitelist_wanted END
         WHERE server_id = $1",
    )
    .bind(server_id)
    .bind(revision)
    .bind(after.whitelist_on)
    .bind(serde_json::to_value(&now_known).unwrap_or_default())
    .bind(serde_json::to_value(&rejected).unwrap_or_default())
    .execute(&state.db)
    .await?;
    Ok(())
}

/// What of the plan the game did not do.
fn missed(plan: &Plan, game: &Names) -> BTreeSet<String> {
    let add = plan.add.iter().map(|n| (n, true));
    let remove = plan.remove.iter().map(|n| (n, false));
    add.chain(remove)
        .map(|(n, wanted)| (n.to_lowercase(), wanted))
        .filter(|(key, wanted)| game.contains_key(key) != *wanted)
        .map(|(key, _)| key)
        .collect()
}

pub fn is_fresh(checked_at: Option<chrono::DateTime<Utc>>) -> bool {
    checked_at.is_some_and(|at| (Utc::now() - at).num_seconds() < FRESH_SECONDS)
}

/// Applies changes made while a server was off as soon as its game runs.
pub fn spawn_player_sync(state: AppState, shutdown: CancellationToken) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(10));
        loop {
            tokio::select! {
                () = shutdown.cancelled() => break,
                _ = interval.tick() => {
                    let open: Result<Vec<Uuid>, _> = sqlx::query_scalar(
                        "SELECT p.server_id FROM server_player_state p JOIN servers s ON s.id = p.server_id
                         WHERE p.revision <> p.synced_revision AND s.status = 'running'",
                    )
                    .fetch_all(&state.db)
                    .await;
                    match open {
                        Ok(ids) => ids.into_iter().for_each(|id| {
                            // One that is still at work does not need a second one waiting behind it.
                            if !state.player_sync_busy(id) {
                                spawn_sync(&state, id);
                            }
                        }),
                        Err(err) => warn!(error = %err, "failed to load changed player lists"),
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(list: &[&str]) -> Names {
        names(list.iter().map(ToString::to_string))
    }
    fn k(list: &[&str]) -> BTreeSet<String> {
        n(list).into_keys().collect()
    }
    fn v(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn the_first_look_takes_over_what_the_game_has() {
        let got = plan(&n(&["Alex", "Steve"]), &k(&[]), &n(&[]), &n(&["steve"]));
        assert_eq!(
            got,
            Plan {
                import: v(&["Alex"]),
                ..Plan::default()
            }
        );
    }

    #[test]
    fn changes_here_go_into_the_game() {
        let got = plan(
            &n(&["Alex", "Steve"]),
            &k(&["alex", "steve"]),
            &n(&["Steve", "Zoe"]),
            &n(&["zoe", "Max"]),
        );
        assert_eq!(
            got,
            Plan {
                add: v(&["Zoe", "Max"]),
                remove: v(&["Alex"]),
                ..Plan::default()
            }
        );
    }

    #[test]
    fn removed_in_the_game_is_forgotten_unless_a_group_wants_it() {
        let known = k(&["alex", "steve", "max"]);
        let got = plan(&n(&["Steve"]), &known, &n(&["Alex", "Steve"]), &n(&["Max"]));
        assert_eq!(
            got,
            Plan {
                add: v(&["Max"]),
                forget: v(&["Alex"]),
                ..Plan::default()
            }
        );
    }

    #[test]
    fn a_reset_world_gets_everybody_back() {
        let got = plan(
            &n(&[]),
            &k(&["alex", "steve"]),
            &n(&["Alex", "Steve"]),
            &n(&[]),
        );
        assert_eq!(
            got,
            Plan {
                add: v(&["Alex", "Steve"]),
                ..Plan::default()
            }
        );
    }

    #[test]
    fn names_cannot_carry_commands() {
        for good in ["Alex", "a_1", "Sixteen_Letters_", ".Bedrock_Player"] {
            assert!(valid_name(good), "{good}");
        }
        for bad in [
            "",
            ".",
            "@a",
            "Alex\nop Alex",
            "two words",
            "Seventeen_Letters",
            "Zoë",
        ] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn reads_the_files_of_the_game() {
        let list = r#"[{"uuid":"x","name":"Alex"},{"uuid":"y"},{"uuid":"z","name":"bad name"}]"#;
        assert_eq!(parse_names(list).ok(), Some(n(&["Alex"])));
        assert_eq!(parse_names("").ok(), Some(n(&[])));
        assert!(parse_names("[{").is_err());
        assert!(parse_whitelist_on("pvp=true\nwhite-list=true\n"));
        assert!(!parse_whitelist_on(
            "white-list=false\nenforce-whitelist=true"
        ));
    }

    #[test]
    fn notices_what_the_game_did_not_do() {
        let plan = Plan {
            add: v(&["Alex", "Typo"]),
            remove: v(&["Max", "Zoe"]),
            ..Plan::default()
        };
        assert_eq!(missed(&plan, &n(&["alex", "Zoe"])), k(&["typo", "zoe"]));
    }
}
