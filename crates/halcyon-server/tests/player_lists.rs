//! Player lists against a real database and a pretended game. Needs an empty Postgres:
//! `HALCYON_TEST_DATABASE_URL=postgres://… cargo test --test player_lists -- --ignored`
#![allow(clippy::unwrap_used)]

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use halcyon_core::{
    ClusterNode, Config, FileEntry, GameTemplate, PowerAction, RuntimeKind, Server, ServerStats,
    build_rbac_service,
};
use halcyon_runtime::{
    DriverRegistry, LogByteStream, LogStart, RuntimeError, ServerRuntimeState, WorkloadDriver,
};
use halcyon_server::{AppState, players, router};
use kronos_rbac::MemoryRbacStore;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt as _;
use uuid::Uuid;

#[derive(Default)]
struct World {
    on: bool,
    running: bool,
    allowed: Vec<String>,
    banned: Vec<String>,
    commands: Vec<String>,
}

/// Understands the commands Halcyon sends and knows every player but `Typo`.
struct PretendedGame(Arc<Mutex<World>>);

#[async_trait]
impl WorkloadDriver for PretendedGame {
    fn kind(&self) -> RuntimeKind {
        RuntimeKind::K8sPod
    }
    async fn ensure_server(&self, _: &Server, _: &GameTemplate) -> Result<(), RuntimeError> {
        Ok(())
    }
    async fn delete_server(&self, _: &Server) -> Result<(), RuntimeError> {
        Ok(())
    }
    async fn power_action(
        &self,
        _: &Server,
        _: &GameTemplate,
        _: PowerAction,
    ) -> Result<(), RuntimeError> {
        Ok(())
    }
    async fn get_status(&self, _: &Server) -> Result<ServerRuntimeState, RuntimeError> {
        Err(RuntimeError::NotFound(String::new()))
    }
    async fn get_stats(&self, _: &Server) -> Result<ServerStats, RuntimeError> {
        Ok(ServerStats {
            game_ip: self
                .0
                .lock()
                .unwrap()
                .running
                .then(|| "127.0.0.1".to_string()),
            started_at: Some(chrono::Utc::now() - chrono::Duration::hours(1)),
            ..Default::default()
        })
    }
    async fn list_nodes(&self) -> Result<Vec<ClusterNode>, RuntimeError> {
        Ok(Vec::new())
    }
    async fn stream_logs(&self, _: &Server, _: LogStart) -> Result<LogByteStream, RuntimeError> {
        Err(RuntimeError::NotFound(String::new()))
    }
    async fn send_stdin(&self, _: &Server, command: &str) -> Result<(), RuntimeError> {
        let mut w = self.0.lock().unwrap();
        for line in command.lines() {
            w.commands.push(line.to_string());
            let words: Vec<&str> = line.split(' ').collect();
            match words[..] {
                ["whitelist", "on"] => w.on = true,
                ["whitelist", "off"] => w.on = false,
                ["whitelist" | "ban", .., "Typo"] => {}
                ["whitelist", "add", n] => w.allowed.push(n.to_string()),
                ["whitelist", "remove", n] => w.allowed.retain(|x| !x.eq_ignore_ascii_case(n)),
                ["ban", n] => w.banned.push(n.to_string()),
                ["pardon", n] => w.banned.retain(|x| !x.eq_ignore_ascii_case(n)),
                _ => panic!("unexpected command {line}"),
            }
        }
        Ok(())
    }
    async fn list_files(
        &self,
        _: &Server,
        _: &GameTemplate,
        _: &str,
    ) -> Result<Vec<FileEntry>, RuntimeError> {
        Ok(Vec::new())
    }
    async fn read_file(
        &self,
        _: &Server,
        _: &GameTemplate,
        path: &str,
    ) -> Result<String, RuntimeError> {
        let w = self.0.lock().unwrap();
        let list = |names: &[String]| {
            json!(
                names
                    .iter()
                    .map(|n| json!({ "name": n }))
                    .collect::<Vec<_>>()
            )
            .to_string()
        };
        match path {
            "whitelist.json" => Ok(list(&w.allowed)),
            "banned-players.json" => Ok(list(&w.banned)),
            "server.properties" => Ok(format!("white-list={}\n", w.on)),
            _ => Err(RuntimeError::NotFound(path.to_string())),
        }
    }
    async fn write_file(
        &self,
        _: &Server,
        _: &GameTemplate,
        _: &str,
        _: &str,
    ) -> Result<(), RuntimeError> {
        panic!("the files belong to the game")
    }
    async fn delete_file(&self, _: &Server, _: &GameTemplate, _: &str) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn render_manifests_yaml(&self, _: &Server, _: &GameTemplate) -> Result<String, RuntimeError> {
        Ok(String::new())
    }
}

struct Setup {
    app: Router,
    db: PgPool,
    world: Arc<Mutex<World>>,
    state: AppState,
}

impl Setup {
    async fn new() -> Self {
        let url = std::env::var("HALCYON_TEST_DATABASE_URL").unwrap();
        let db = PgPool::connect(&url).await.unwrap();
        sqlx::migrate!("../../migrations").run(&db).await.unwrap();
        let mut cfg = Config::default();
        cfg.auth.forward_auth.enabled = true;
        cfg.auth.forward_auth.trusted_proxies = vec!["10.0.0.0/8".parse().unwrap()];
        let rbac = build_rbac_service(Arc::new(MemoryRbacStore::new()), &cfg);
        rbac.ensure_defaults().await.unwrap();
        let world = Arc::new(Mutex::new(World {
            on: true,
            running: true,
            allowed: vec!["Alex".into(), "Steve".into()],
            ..World::default()
        }));
        let mut drivers = DriverRegistry::new();
        drivers.register(Arc::new(PretendedGame(world.clone())));
        let auth = kronos_auth::Auth::builder(cfg.auth.clone(), &cfg.server)
            .permission_resolver(Arc::new(rbac.clone()))
            .build()
            .unwrap();
        let http = kronos_http::Server::new(cfg.effective_server_config());
        let state = AppState::new(db.clone(), Arc::new(cfg), drivers, rbac);
        let app = http.app(auth.install(router(state.clone())));
        Self {
            app,
            db,
            world,
            state,
        }
    }

    async fn call(
        &self,
        who: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let group = if who == "admin" {
            "grp-halcyon-admin"
        } else {
            "grp-halcyon-access"
        };
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"))
            .header("x-authentik-uid", who)
            .header("x-authentik-username", who)
            .header("x-authentik-groups", group)
            .header(header::CONTENT_TYPE, "application/json")
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([10, 0, 0, 5], 4000))));
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 1 << 20).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    async fn ok(&self, who: &str, method: Method, path: &str, body: Option<Value>) -> Value {
        let (status, value) = self.call(who, method, path, body).await;
        assert!(status.is_success(), "{path}: {status} {value}");
        value
    }

    /// Looks at the lists once nothing is left to do, with a fresh look at the game.
    async fn settled(&self, server: Uuid) -> Value {
        sqlx::query("UPDATE server_player_state SET checked_at = NULL WHERE server_id = $1")
            .bind(server)
            .execute(&self.db)
            .await
            .unwrap();
        players::sync(&self.state, server).await.unwrap();
        self.ok(
            "owner",
            Method::GET,
            &format!("/servers/{server}/players"),
            None,
        )
        .await
    }

    fn allowed(&self) -> Vec<String> {
        let mut names = self.world.lock().unwrap().allowed.clone();
        names.sort();
        names
    }
}

#[tokio::test]
#[ignore = "needs HALCYON_TEST_DATABASE_URL"]
async fn lists_groups_and_the_game_stay_together() {
    let s = Setup::new().await;
    s.ok("owner", Method::GET, "/access", None).await;
    s.ok("friend", Method::GET, "/access", None).await;
    let template: GameTemplate = serde_yaml_ng::from_str(include_str!(
        "../../../examples/templates/minecraft-paper.yaml"
    ))
    .unwrap();
    let template_id: Uuid = sqlx::query_scalar(
        "INSERT INTO templates (slug, name, category, source, yaml_spec, parsed_spec) VALUES ($1, 'Paper', 'minecraft', 'native', '', $2) RETURNING id",
    )
    .bind(format!("paper-{}", Uuid::new_v4()))
    .bind(serde_json::to_value(&template).unwrap())
    .fetch_one(&s.db)
    .await
    .unwrap();
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO servers (name, slug, template_id, runtime, owner_type, owner_user_id, k8s_namespace, storage_class, storage_size_gi, status)
         SELECT 'Test', $1, $2, 'k8s-pod', 'user', id, 'games', 'game', 1, 'running' FROM users WHERE username = 'owner' RETURNING id",
    )
    .bind(format!("test-{}", Uuid::new_v4()))
    .bind(template_id)
    .fetch_one(&s.db)
    .await
    .unwrap();
    let base = format!("/servers/{id}/players");

    // The first look takes over and sends nothing.
    let v = s.settled(id).await;
    assert_eq!(v["whitelist"]["players"], json!(["Alex", "Steve"]));
    assert_eq!(v["whitelistOn"], true);
    assert_eq!(s.world.lock().unwrap().commands, Vec::<String>::new());

    // A group on the whitelist, a name the game does not know, a ban.
    let group = s
        .ok(
            "owner",
            Method::POST,
            "/player-groups",
            Some(json!({ "name": "Friends", "players": ["Zoe", "alex", "ZOE"] })),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.ok(
        "owner",
        Method::PUT,
        &format!("{base}/whitelist/groups/{group}"),
        None,
    )
    .await;
    s.ok(
        "owner",
        Method::POST,
        &format!("{base}/whitelist"),
        Some(json!({ "players": ["Typo"] })),
    )
    .await;
    s.ok(
        "owner",
        Method::POST,
        &format!("{base}/blacklist"),
        Some(json!({ "players": ["Griefer"] })),
    )
    .await;
    let v = s.settled(id).await;
    assert_eq!(v["pending"], false);
    assert_eq!(v["whitelist"]["notAdded"], json!(["Typo"]));
    assert_eq!(s.allowed(), ["Alex", "Steve", "ZOE"]);
    assert_eq!(s.world.lock().unwrap().banned, ["Griefer"]);

    // The unknown name is not tried forever.
    let sent = s.world.lock().unwrap().commands.len();
    s.settled(id).await;
    assert_eq!(s.world.lock().unwrap().commands.len(), sent);

    // Changes made in the game arrive here.
    {
        let mut w = s.world.lock().unwrap();
        w.allowed.push("Ingame".into());
        w.allowed.retain(|n| n != "Steve");
        w.banned.clear();
    }
    let v = s.settled(id).await;
    assert_eq!(v["whitelist"]["players"], json!(["Alex", "Ingame", "Typo"]));
    assert_eq!(v["blacklist"]["players"], json!([]));

    // Off: changes wait, then all of them arrive at once.
    s.world.lock().unwrap().running = false;
    s.ok(
        "owner",
        Method::PATCH,
        &base,
        Some(json!({ "whitelistOn": false })),
    )
    .await;
    s.ok(
        "owner",
        Method::DELETE,
        &format!("{base}/whitelist/Ingame"),
        None,
    )
    .await;
    let players = Some(json!({ "name": "Friends", "players": ["Max"] }));
    s.ok(
        "owner",
        Method::PUT,
        &format!("/player-groups/{group}"),
        players,
    )
    .await;
    let v = s.settled(id).await;
    assert_eq!(
        (&v["pending"], &v["whitelistOn"]),
        (&json!(true), &json!(false))
    );
    assert!(s.world.lock().unwrap().on);
    s.world.lock().unwrap().running = true;
    let v = s.settled(id).await;
    assert_eq!(
        (&v["pending"], &v["whitelistOn"]),
        (&json!(false), &json!(false))
    );
    assert_eq!(s.allowed(), ["Alex", "Max"]);
    assert!(!s.world.lock().unwrap().on);

    // Others can neither see nor use the group, nor touch the server.
    let friend = |m, p: String, b| {
        let s = &s;
        async move { s.call("friend", m, &p, b).await.0 }
    };
    assert_eq!(
        s.ok("friend", Method::GET, "/player-groups", None).await,
        json!([])
    );
    assert_eq!(
        friend(Method::DELETE, format!("/player-groups/{group}"), None).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        friend(Method::GET, base.clone(), None).await,
        StatusCode::FORBIDDEN
    );
    let evil = Some(json!({ "players": ["x"] }));
    assert_eq!(
        friend(Method::POST, format!("{base}/whitelist"), evil).await,
        StatusCode::FORBIDDEN
    );
    let evil = Some(json!({ "players": ["Alex\nop Alex"] }));
    assert_eq!(
        s.call("owner", Method::POST, &format!("{base}/whitelist"), evil)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );

    // Who loses the server keeps the group, but it no longer changes the server.
    sqlx::query("UPDATE servers SET owner_user_id = (SELECT id FROM users WHERE username = 'friend') WHERE id = $1")
        .bind(id)
        .execute(&s.db)
        .await
        .unwrap();
    s.ok(
        "owner",
        Method::DELETE,
        &format!("/player-groups/{group}"),
        None,
    )
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let v = s.ok("friend", Method::GET, &base, None).await;
    assert_eq!(v["whitelist"]["groups"], json!([]));
    assert_eq!(v["whitelist"]["players"], json!(["Alex", "Max", "Typo"]));
    assert_eq!(s.allowed(), ["Alex", "Max"]);
}
