//! Settings of the game itself. The database keeps what somebody wants until the game has taken it
//! over at its next start; from then on the file on the volume is right.

use std::io::Cursor;

use chrono::{DateTime, Utc};
use halcyon_core::game_settings::{
    SETTINGS_FILE, SETTINGS_MARK, Values, field_of, has_game_settings, parse_properties,
    render_properties,
};
use halcyon_core::{GameTemplate, Server};
use halcyon_runtime::{GameFiles, GameIcon, GameSettingsFile, RuntimeError, WorkloadDriver};
use image::imageops::FilterType;
use image::{ImageFormat, ImageReader, Limits};
use sqlx::types::Json;
use sqlx::{PgExecutor, Row};
use tracing::warn;
use uuid::Uuid;

use crate::error::AppError;
use crate::state::AppState;

/// The logo of Halcyon in the only size Minecraft takes.
const DEFAULT_ICON: &[u8] = include_bytes!("../assets/server-icon.png");
const ICON_SIDE: u32 = 64;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Stored {
    pub revision: Option<Uuid>,
    pub wanted: Values,
    pub seen: Values,
    pub seen_at: Option<DateTime<Utc>>,
}

pub async fn load(db: impl PgExecutor<'_>, server: Uuid) -> Result<Stored, AppError> {
    let row = sqlx::query(
        "SELECT revision, wanted, seen, seen_at FROM server_game_settings WHERE server_id = $1",
    )
    .bind(server)
    .fetch_optional(db)
    .await?;
    let Some(row) = row else {
        return Ok(Stored::default());
    };
    Ok(Stored {
        revision: row.try_get("revision")?,
        wanted: row.try_get::<Json<Values>, _>("wanted")?.0,
        seen: row.try_get::<Json<Values>, _>("seen")?.0,
        seen_at: row.try_get("seen_at")?,
    })
}

/// Looks into the file of a running game. The second value tells whether that worked.
pub async fn refresh(
    state: &AppState,
    server: &Server,
    template: &GameTemplate,
) -> Result<(Stored, bool), AppError> {
    let driver = state.drivers.get(server.runtime)?;
    // The mark first: once it is there, the file has the settings too.
    let looked = async {
        let mark = or_empty(driver.read_file(server, template, SETTINGS_MARK).await)?;
        let file = or_empty(driver.read_file(server, template, SETTINGS_FILE).await)?;
        Ok::<_, RuntimeError>((mark, file))
    }
    .await;
    let Ok((mark, file)) = looked else {
        return Ok((load(&state.db, server.id).await?, false));
    };
    let mut seen = parse_properties(&file);
    // Other lines may hold passwords and are nobody's business here.
    seen.retain(|k, _| field_of(k).is_some());
    let taken_over = mark.trim().parse::<Uuid>().ok();
    sqlx::query(
        r"
        INSERT INTO server_game_settings AS s (server_id, seen, seen_at) VALUES ($1, $2, NOW())
        ON CONFLICT (server_id) DO UPDATE SET
            seen = EXCLUDED.seen,
            seen_at = EXCLUDED.seen_at,
            wanted = CASE WHEN s.revision = $3 THEN '{}' ELSE s.wanted END,
            revision = CASE WHEN s.revision = $3 THEN NULL ELSE s.revision END
        ",
    )
    .bind(server.id)
    .bind(Json(&seen))
    .bind(taken_over)
    .execute(&state.db)
    .await?;
    Ok((load(&state.db, server.id).await?, true))
}

fn or_empty(read: Result<String, RuntimeError>) -> Result<String, RuntimeError> {
    match read {
        Err(RuntimeError::NotFound(_)) => Ok(String::new()),
        other => other,
    }
}

/// Adds checked values to what the next start takes over. `live`: `seen` is what the file has now,
/// so values that are there already need nothing.
pub async fn want(
    state: &AppState,
    server: Uuid,
    values: Values,
    live: bool,
) -> Result<Stored, AppError> {
    let mut tx = state.db.begin().await?;
    sqlx::query(
        "INSERT INTO server_game_settings (server_id) VALUES ($1) ON CONFLICT (server_id) DO NOTHING",
    )
    .bind(server)
    .execute(&mut *tx)
    .await?;
    sqlx::query("SELECT 1 FROM server_game_settings WHERE server_id = $1 FOR UPDATE")
        .bind(server)
        .execute(&mut *tx)
        .await?;
    let mut stored = load(&mut *tx, server).await?;
    let before = stored.wanted.clone();
    stored.wanted.extend(values);
    if live {
        let seen = &stored.seen;
        stored.wanted.retain(|k, v| seen.get(k) != Some(v));
    }
    // The checksum belongs to the old pack; players would refuse the new one.
    stored.wanted.remove("resource-pack-sha1");
    if stored.wanted.contains_key("resource-pack") {
        stored
            .wanted
            .insert("resource-pack-sha1".to_string(), String::new());
    }
    if stored.wanted != before {
        stored.revision = (!stored.wanted.is_empty()).then(Uuid::new_v4);
        sqlx::query(
            "UPDATE server_game_settings SET wanted = $2, revision = $3 WHERE server_id = $1",
        )
        .bind(server)
        .bind(Json(&stored.wanted))
        .bind(stored.revision)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(stored)
}

const MOTD: &str = "motd";

/// A new server shows its own name in the server list of the game.
pub async fn name_new_server(state: &AppState, server: &Server, template: &GameTemplate) {
    if has_game_settings(template) {
        want_name(state, server, false).await;
    }
}

/// The description follows a new name as long as it was the old one; others stay.
pub async fn follow_rename(
    state: &AppState,
    driver: &dyn WorkloadDriver,
    server: &Server,
    template: &GameTemplate,
    old_name: &str,
) {
    if server.name == old_name || !has_game_settings(template) {
        return;
    }
    let (stored, live) = match refresh(state, server, template).await {
        Ok(looked) => looked,
        Err(err) => {
            warn!(server = %server.name, error = %err, "could not read the game settings");
            return;
        }
    };
    let motd = stored.wanted.get(MOTD).or_else(|| stored.seen.get(MOTD));
    if motd.is_some_and(|m| m == old_name) {
        want_name(state, server, live).await;
        prepare(state, driver, server, template).await;
    }
}

/// Only a nicety, so a problem is logged and nothing else fails.
async fn want_name(state: &AppState, server: &Server, live: bool) {
    let Some(name) = field_of(MOTD).and_then(|f| f.check(&server.name).ok()) else {
        warn!(server = %server.name, "the name does not work as a description in the game");
        return;
    };
    let values = Values::from([(MOTD.to_string(), name)]);
    if let Err(err) = want(state, server.id, values, live).await {
        warn!(server = %server.name, error = %err, "could not set the description in the game");
    }
}

/// Puts settings and picture ready for the next start. A problem here must not keep a game from
/// starting, so it is only logged.
pub async fn prepare(
    state: &AppState,
    driver: &dyn WorkloadDriver,
    server: &Server,
    template: &GameTemplate,
) {
    if !has_game_settings(template) {
        return;
    }
    let files = match game_files(state, server.id).await {
        Ok(files) => files,
        Err(err) => {
            warn!(server = %server.name, error = %err, "could not read the game settings");
            return;
        }
    };
    if let Err(err) = driver.put_game_files(server, &files).await {
        warn!(server = %server.name, error = %err, "could not put the game settings ready");
    }
}

async fn game_files(state: &AppState, server: Uuid) -> Result<GameFiles, AppError> {
    let stored = load(&state.db, server).await?;
    let own: Option<(Uuid, Vec<u8>)> =
        sqlx::query_as("SELECT revision, image FROM server_icons WHERE server_id = $1")
            .bind(server)
            .fetch_optional(&state.db)
            .await?;
    let own = own.and_then(|(revision, webp)| match icon_png(&webp) {
        Ok(png) => Some(GameIcon {
            revision: Some(revision),
            png,
        }),
        Err(err) => {
            warn!(%server, error = %err, "the server picture could not be read");
            None
        }
    });
    Ok(GameFiles {
        settings: stored.revision.map(|revision| GameSettingsFile {
            revision,
            content: render_properties(&stored.wanted),
        }),
        icon: Some(own.unwrap_or_else(|| GameIcon {
            revision: None,
            png: DEFAULT_ICON.to_vec(),
        })),
    })
}

fn icon_png(webp: &[u8]) -> Result<Vec<u8>, image::ImageError> {
    let mut reader = ImageReader::with_format(Cursor::new(webp), ImageFormat::WebP);
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let mut png = Cursor::new(Vec::new());
    reader
        .decode()?
        .resize_to_fill(ICON_SIDE, ICON_SIDE, FilterType::Lanczos3)
        .into_rgba8()
        .write_to(&mut png, ImageFormat::Png)?;
    Ok(png.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_get_the_size_minecraft_takes() {
        let mut webp = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(300, 200, image::Rgba([200, 40, 20, 255]))
            .write_to(&mut webp, ImageFormat::WebP)
            .unwrap();
        for png in [icon_png(webp.get_ref()).unwrap(), DEFAULT_ICON.to_vec()] {
            let img = image::load_from_memory_with_format(&png, ImageFormat::Png).unwrap();
            assert_eq!((img.width(), img.height()), (64, 64));
        }
        assert!(icon_png(b"RIFFxxxxWEBPVP8 nonsense").is_err());
    }
}
